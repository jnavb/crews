// Banners for incoming messages: macOS notifications, freedesktop ones on Linux, toasts on
// Windows. Everything in them comes from the websocket push and what is already loaded, so they
// cost no request to Teams. On macOS only a bundled app (the installed Crews.app) can post them: a
// dev build run with cargo has no bundle id, and asking macOS for the notification center without
// one aborts the process, so those builds only bounce the Dock icon. That also keeps the dev
// instances of other worktrees quiet.

use std::collections::HashMap;
use std::future::Future;

use iced::futures::Stream;

use crate::api::{Chat, Message, Profile, Team};
use crate::pages::page_chat::get_chat_title;
use crate::parsing::message_plain_text;

const CONVERSATION_PREFIX: &str = "https://notifications.skype.net/v1/users/ME/conversations/";
const BODY_MAX_CHARS: usize = 300;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub id: String,        // Unique per message, so a message posted twice shows once
    pub thread_id: String, // Groups a chat's banners in Notification Center, and is what a click opens
    pub title: String,
    pub subtitle: Option<String>,
    pub body: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Permission {
    Unbundled, // A dev build, which macOS doesn't let post
    Unknown,   // Not asked yet
    Allowed,
    Denied,
}

// What the banner for an incoming message says, None when it shouldn't show one: a muted chat or
// channel, a channel post that doesn't @mention me, the conversation I'm looking at, or a thread
// that isn't loaded (yet).
pub struct Context<'a> {
    pub me_id: &'a str,
    pub chats: &'a [Chat],
    pub teams: &'a [Team],
    pub users: &'a HashMap<String, Profile>,
    pub looking_at: Option<&'a str>, // The open conversation, while the window has focus
    pub show_preview: bool,
}

pub fn thread_id(message: &Message) -> Option<&str> {
    message.conversation_link.as_deref()?.strip_prefix(CONVERSATION_PREFIX)?.split(';').next()
}

pub fn notice_for(message: &Message, context: &Context) -> Option<Notice> {
    let thread_id = thread_id(message)?;
    if context.looking_at == Some(thread_id) {
        return None;
    }
    let my_mri = format!("8:orgid:{}", context.me_id);
    let mentions_me = message
        .properties
        .as_ref()
        .and_then(|properties| properties.mentions.as_ref())
        .is_some_and(|mentions| mentions.iter().any(|mention| mention.mri == my_mri));

    let subtitle = if let Some(chat) = context.chats.iter().find(|chat| chat.id == thread_id) {
        let muted = chat
            .members
            .iter()
            .any(|member| member.mri == my_mri && member.is_muted == Some(true));
        if muted {
            return None;
        }
        (!chat.is_one_on_one.unwrap_or(false))
            .then(|| get_chat_title(chat, &context.me_id.to_string(), context.users))
    } else {
        let (team, channel) = context.teams.iter().find_map(|team| {
            team.channels.iter().find(|channel| channel.id == thread_id).map(|channel| (team, channel))
        })?;
        // Every post in every channel would be noise
        if channel.is_muted.unwrap_or(false) || !mentions_me {
            return None;
        }
        Some(format!("{} › {}", team.display_name, channel.display_name))
    };

    let sender_id = message.from.as_deref().and_then(|from| from.rsplit("8:orgid:").next());
    let title = message
        .im_display_name
        .clone()
        .filter(|name| !name.is_empty())
        .or_else(|| context.users.get(sender_id?)?.display_name.clone())
        .unwrap_or_else(|| "New message".to_string());

    let text = message_plain_text(message);
    let has_files = message
        .properties
        .as_ref()
        .and_then(|properties| properties.files.as_ref())
        .is_some_and(|files| !files.is_empty());
    let body = if !context.show_preview {
        if mentions_me { "Mentioned you" } else { "Sent a message" }.to_string()
    } else if text.trim().is_empty() {
        if has_files { "Sent a file" } else { "Sent a message" }.to_string()
    } else {
        shorten(text.trim(), BODY_MAX_CHARS)
    };

    Some(Notice {
        id: format!("{}/{}", thread_id, message.id.as_deref().unwrap_or_default()),
        thread_id: thread_id.to_string(),
        title,
        subtitle,
        body,
    })
}

fn shorten(text: &str, max_chars: usize) -> String {
    match text.char_indices().nth(max_chars) {
        Some((end, _)) => format!("{}…", text[..end].trim_end()),
        None => text.to_string(),
    }
}

// Asks macOS the first time, then only says what was decided. Settings can change it any time,
// so this runs again when the Settings panel opens.
pub fn request_permission() -> impl Future<Output = Permission> + Send {
    let answer = platform::is_bundled().then(platform::request_permission);
    async move {
        match answer {
            None => Permission::Unbundled,
            Some(answer) => match answer.await {
                Ok(true) => Permission::Allowed,
                _ => Permission::Denied,
            },
        }
    }
}

pub fn post(notice: &Notice) {
    if platform::is_bundled() {
        platform::post(notice);
    }
}

// The thread id of each banner clicked
pub fn clicks() -> impl Stream<Item = String> {
    iced::stream::channel(10, async |sender| {
        *platform::CLICKS.lock().unwrap() = Some(sender);
        std::future::pending::<()>().await;
    })
}

pub fn open_system_settings() {
    let _ = std::process::Command::new("open")
        .arg("x-apple.systempreferences:com.apple.Notifications-Settings.extension")
        .spawn();
}

#[cfg(target_os = "macos")]
mod platform {
    use std::sync::{Mutex, Once};

    use block2::{DynBlock, RcBlock};
    use iced::futures::channel::{mpsc, oneshot};
    use objc2::rc::Retained;
    use objc2::runtime::{Bool, NSObject, NSObjectProtocol, ProtocolObject};
    use objc2::{AllocAnyThread, define_class, msg_send};
    use objc2_foundation::{NSBundle, NSError, NSString};
    use objc2_user_notifications::{
        UNAuthorizationOptions, UNMutableNotificationContent, UNNotification,
        UNNotificationPresentationOptions, UNNotificationRequest, UNNotificationResponse,
        UNNotificationSound, UNUserNotificationCenter, UNUserNotificationCenterDelegate,
    };

    use super::Notice;

    pub static CLICKS: Mutex<Option<mpsc::Sender<String>>> = Mutex::new(None);

    define_class!(
        #[unsafe(super(NSObject))]
        #[name = "CrewsNotificationDelegate"]
        struct Delegate;

        unsafe impl NSObjectProtocol for Delegate {}

        unsafe impl UNUserNotificationCenterDelegate for Delegate {
            // macOS hides the banners of the app in front unless it asks for them, and a message in
            // another chat is worth one
            #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
            fn will_present(
                &self,
                _center: &UNUserNotificationCenter,
                _notification: &UNNotification,
                completion_handler: &DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
            ) {
                completion_handler.call((UNNotificationPresentationOptions::Banner
                    | UNNotificationPresentationOptions::List
                    | UNNotificationPresentationOptions::Sound,));
            }

            #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
            fn did_receive(
                &self,
                _center: &UNUserNotificationCenter,
                response: &UNNotificationResponse,
                completion_handler: &DynBlock<dyn Fn()>,
            ) {
                let thread_id = response.notification().request().content().threadIdentifier().to_string();
                if let Some(sender) = CLICKS.lock().unwrap().as_mut() {
                    let _ = sender.try_send(thread_id);
                }
                completion_handler.call(());
            }
        }
    );

    pub fn is_bundled() -> bool {
        NSBundle::mainBundle().bundleIdentifier().is_some()
    }

    fn center() -> Retained<UNUserNotificationCenter> {
        static DELEGATE: Once = Once::new();
        let center = UNUserNotificationCenter::currentNotificationCenter();
        DELEGATE.call_once(|| {
            let delegate: Retained<Delegate> = unsafe { msg_send![Delegate::alloc(), init] };
            center.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
            // The center only holds it weakly, and it's needed as long as the app runs
            std::mem::forget(delegate);
        });
        center
    }

    pub fn request_permission() -> oneshot::Receiver<bool> {
        let (sender, receiver) = oneshot::channel();
        let sender = Mutex::new(Some(sender));
        let answered = RcBlock::new(move |granted: Bool, _error: *mut NSError| {
            if let Some(sender) = sender.lock().unwrap().take() {
                let _ = sender.send(granted.as_bool());
            }
        });
        center().requestAuthorizationWithOptions_completionHandler(
            UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound,
            &answered,
        );
        receiver
    }

    pub fn post(notice: &Notice) {
        let content = UNMutableNotificationContent::new();
        content.setTitle(&NSString::from_str(&notice.title));
        if let Some(subtitle) = &notice.subtitle {
            content.setSubtitle(&NSString::from_str(subtitle));
        }
        content.setBody(&NSString::from_str(&notice.body));
        content.setThreadIdentifier(&NSString::from_str(&notice.thread_id));
        content.setSound(Some(&UNNotificationSound::defaultSound()));
        let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
            &NSString::from_str(&notice.id),
            &content,
            None,
        );
        center().addNotificationRequest_withCompletionHandler(&request, None);
    }
}

// Linux (and the BSDs) through the freedesktop notification server, Windows as toasts. Neither
// asks an app for permission or needs it bundled, so a cargo build posts them too.
#[cfg(not(target_os = "macos"))]
mod platform {
    use std::sync::Mutex;
    #[cfg(not(windows))]
    use std::sync::atomic::{AtomicUsize, Ordering};

    use iced::futures::channel::{mpsc, oneshot};
    use notify_rust::Notification;

    use super::Notice;

    pub static CLICKS: Mutex<Option<mpsc::Sender<String>>> = Mutex::new(None);

    pub fn is_bundled() -> bool {
        true
    }

    pub fn request_permission() -> oneshot::Receiver<bool> {
        let (sender, receiver) = oneshot::channel();
        let _ = sender.send(true);
        receiver
    }

    pub fn post(notice: &Notice) {
        let notice = notice.clone();
        // Showing one talks to the notification server, and on Linux waiting for its click blocks
        std::thread::spawn(move || show(&notice));
    }

    // The chat or channel goes on the first line: the servers have no subtitle
    fn text(notice: &Notice) -> String {
        match &notice.subtitle {
            Some(subtitle) => format!("{}\n{}", subtitle, notice.body),
            None => notice.body.clone(),
        }
    }

    // Banners still waiting for a click. Each one holds a thread and a D-Bus connection until it's
    // clicked or dismissed, and servers that keep them in a list can hold them for hours, so past
    // this many new ones are shown without waiting: they just don't open the chat when clicked.
    #[cfg(not(windows))]
    const MAX_WAITING: usize = 20;
    #[cfg(not(windows))]
    static WAITING: AtomicUsize = AtomicUsize::new(0);

    #[cfg(not(windows))]
    fn show(notice: &Notice) {
        use notify_rust::Hint;

        let wait = WAITING.fetch_add(1, Ordering::Relaxed) < MAX_WAITING;
        let mut notification = Notification::new();
        notification
            .appname("Crews")
            .summary(&notice.title)
            // Most servers read the body as markup, and a message can hold < and &
            .body(&escape_markup(&text(notice)))
            .icon("crews")
            .hint(Hint::DesktopEntry("crews".to_string()))
            .hint(Hint::Category("im.received".to_string()));
        if wait {
            // The "default" action is what clicking the banner itself does
            notification.action("default", "Open");
        }
        match notification.show() {
            Ok(handle) if wait => handle.wait_for_action(|action| {
                if action == "default"
                    && let Some(sender) = CLICKS.lock().unwrap().as_mut()
                {
                    let _ = sender.try_send(notice.thread_id.clone());
                }
            }),
            Ok(_) => {}
            Err(e) => eprintln!("Failed to show a notification: {}", e),
        }
        WAITING.fetch_sub(1, Ordering::Relaxed);
    }

    // Windows toasts don't report clicks through notify-rust, and need no escaping
    #[cfg(windows)]
    fn show(notice: &Notice) {
        if let Err(e) = Notification::new().summary(&notice.title).body(&text(notice)).show() {
            eprintln!("Failed to show a notification: {}", e);
        }
    }

    #[cfg(not(windows))]
    pub(super) fn escape_markup(text: &str) -> String {
        text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(all(not(target_os = "macos"), not(windows)))]
    fn linux_banners_escape_markup() {
        assert_eq!(platform::escape_markup("a <b> & c"), "a &lt;b&gt; &amp; c");
    }
    use serde_json::json;

    const ME: &str = "me";

    fn message(thread: &str, mentions: &[&str], content: &str) -> Message {
        let mentions: Vec<_> = mentions
            .iter()
            .enumerate()
            .map(|(itemid, mri)| json!({"itemid": itemid.to_string(), "mri": mri, "mentionType": "person"}))
            .collect();
        serde_json::from_value(json!({
            "id": "1700",
            "from": "https://emea.ng.msg.teams.microsoft.com/v1/users/ME/contacts/8:orgid:ana",
            "imdisplayname": "Ana",
            "messagetype": "RichText/Html",
            "content": content,
            "conversationLink": format!("{CONVERSATION_PREFIX}{thread}"),
            "properties": {"mentions": mentions},
        }))
        .unwrap()
    }

    fn chat(id: &str, one_on_one: bool, my_mute: bool) -> Chat {
        serde_json::from_value(json!({
            "id": id,
            "title": if one_on_one { None } else { Some("Release crew") },
            "isOneOnOne": one_on_one,
            "members": [
                {"mri": "8:orgid:me", "isMuted": my_mute},
                {"mri": "8:orgid:ana"},
            ],
        }))
        .unwrap()
    }

    fn team(channel_muted: bool) -> Team {
        serde_json::from_value(json!({
            "id": "team",
            "displayName": "Contoso",
            "pictureETag": null,
            "teamSiteInformation": {"groupId": "group"},
            "channels": [{"id": "19:general@thread.tacv2", "displayName": "General", "isMuted": channel_muted}],
        }))
        .unwrap()
    }

    fn notice(message: &Message, chats: &[Chat], teams: &[Team], looking_at: Option<&str>, show_preview: bool) -> Option<Notice> {
        let users = HashMap::new();
        notice_for(message, &Context { me_id: ME, chats, teams, users: &users, looking_at, show_preview })
    }

    #[test]
    fn a_one_on_one_message_shows_the_sender_and_the_text() {
        let chats = [chat("19:a", true, false)];
        let shown = notice(&message("19:a", &[], "<p>Ready to <b>ship</b>?</p>"), &chats, &[], None, true).unwrap();
        assert_eq!(shown.title, "Ana");
        assert_eq!(shown.subtitle, None);
        assert_eq!(shown.body, "Ready to ship ?");
        assert_eq!(shown.thread_id, "19:a");
    }

    #[test]
    fn a_group_chat_names_the_chat() {
        let chats = [chat("19:g", false, false)];
        let shown = notice(&message("19:g", &[], "<p>hi</p>"), &chats, &[], None, true).unwrap();
        assert_eq!(shown.subtitle.as_deref(), Some("Release crew"));
    }

    #[test]
    fn stays_quiet_for_the_chat_on_screen_and_muted_chats() {
        let chats = [chat("19:a", true, false), chat("19:m", false, true)];
        assert_eq!(notice(&message("19:a", &[], "<p>hi</p>"), &chats, &[], Some("19:a"), true), None);
        assert_eq!(notice(&message("19:m", &[], "<p>hi</p>"), &chats, &[], None, true), None);
    }

    #[test]
    fn channels_only_notify_mentions_and_never_when_muted() {
        let thread = "19:general@thread.tacv2;messageid=1699";
        let mentioned = message(thread, &["8:orgid:me"], "<p>@Marta look</p>");
        assert_eq!(notice(&message(thread, &[], "<p>news</p>"), &[], &[team(false)], None, true), None);
        let shown = notice(&mentioned, &[], &[team(false)], None, true).unwrap();
        assert_eq!(shown.subtitle.as_deref(), Some("Contoso › General"));
        assert_eq!(shown.thread_id, "19:general@thread.tacv2");
        assert_eq!(notice(&mentioned, &[], &[team(true)], None, true), None);
    }

    #[test]
    fn unknown_threads_wait_for_the_chat_list() {
        assert_eq!(notice(&message("19:new", &[], "<p>hi</p>"), &[], &[], None, true), None);
    }

    #[test]
    fn hiding_previews_leaves_the_text_out() {
        let chats = [chat("19:a", true, false)];
        let shown = notice(&message("19:a", &[], "<p>secret</p>"), &chats, &[], None, false).unwrap();
        assert_eq!(shown.body, "Sent a message");
    }

    #[test]
    fn long_text_is_cut() {
        assert_eq!(shorten("abcdef", 3), "abc…");
        assert_eq!(shorten("abc", 3), "abc");
    }
}
