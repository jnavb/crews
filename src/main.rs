// Release builds on Windows run without a console window
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
mod aliases;
// The demo build answers from a made-up organization instead of Microsoft's services
#[cfg_attr(feature = "demo", path = "demo/api.rs")]
mod api;
mod api_types;
mod attachments;
mod calendar;
mod completion;
mod device_presence;
mod draft;
mod message_edit;
mod my_status;
mod emoji_usage;
use draft::{Draft, DraftReply, DraftText, Outgoing, SpanKind};
mod cards;
mod channel_history;
mod chat_window;
use channel_history::OlderFailed;
mod chat_list;
mod components;
#[cfg(feature = "demo")]
mod demo;
mod message_hover;
mod message_kind;
mod notifications;
mod org_boundary;
mod outside_names;
mod parsing;
mod posting;
mod presence_http;
mod read_receipts;
mod region;
mod rename;
mod search;
mod settings;
mod shortcuts;
mod token_store;
use base64::Engine;
use base64::prelude::BASE64_URL_SAFE_NO_PAD;
use chrono::Utc;
use iced::task::Handle;
use iced::widget::Id;
use iced::widget::operation::{focus, scroll_to, snap_to};
use indexmap::IndexMap;
mod auth;
mod login_helper;
mod pages;
mod style;
mod types;
mod utils;
mod websockets;
mod widgets;
use api::{
    AccessToken, Chat, Conversations, DriveFolder, File, Profile, Team, TeamConversations,
    authorize_image, authorize_merged_profile_picture, authorize_profile_picture,
    authorize_team_picture, channel_files_folder, consumption_horizon, conversations,
    create_org_view_link, calendar_view, fetch_federated, learn_region, read_positions, me, media_service_url, send_message,
    sharepoint_download_file, substrate_search, team_conversations, teams_me, upload_drive_file, upload_image, users,
};
use attachments::{DraftAttachments, DraftFile, FileDestination, Pasted};
use auth::{AuthError, authenticated_task, get_or_gen_skype_token, get_or_gen_token};
use login_helper::SignInFailure;
use components::search_palette::c_search_palette;
use search::SearchState;
use components::cached_image::{ams_image_identifier, mark_download_failed, next_retry, remove_local_previews, save_cached_image};
use iced::clipboard;
use iced::keyboard::{Key, Modifiers};
use iced::keyboard::key::Named;
use iced::widget::scrollable::{AbsoluteOffset, RelativeOffset, Viewport};
use iced::widget::text_editor::{self, Action, Edit, Motion};
use iced::{
    Color, Element, Event, Point, Size, Subscription, Task, Theme, event, keyboard, mouse, window,
};
use pages::app;
use pages::page_chat::{
    CHAT_LIST_MAX_WIDTH, CHAT_LIST_MIN_WIDTH, CHAT_LIST_WIDTH, c_chat_list_panel, chat,
};
use pages::page_login::login;
use pages::page_team::{c_channel_body, channel_in_chats, team};
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};
use regex::Regex;
use reqwest::Method;
use rfd::AsyncFileDialog;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::env::home_dir;
use std::path::PathBuf;
use std::sync::{Arc, LazyLock, RwLock};
use std::time::{Duration, Instant};
use std::{collections::HashMap, fs};
use settings::{Appearance, Settings};
use tokio::time::sleep;
use widgets::viewport;
use types::*;
use std::future::Future;
use utils::{get_cache, get_epoch_ms, save_to_cache};
use webbrowser;
use websockets::{
    ConnectionInfo, Presence, Presences, WebsocketMessage, WebsocketResponse,
    websockets_subscription,
};

use crate::message_hover::MessageHover;
use crate::api::{
    ChatMember, Conversation, Emotion, EmotionUser, add_member, delete_message, edit_message,
    message_property, start_thread,
};
use message_edit::{EditSession, Editable};
use crate::components::add_users::c_add_users;
use crate::components::context_menu::{ContextMenu, Target, c_context_menu};
use crate::components::expanded_image::c_expanded_image;
use crate::chat_list::chat_list;
use crate::components::quick_switcher::{AliasEdit, c_quick_switcher, is_inserted_e, switcher_items};
use crate::components::settings::c_settings;
use crate::components::shortcuts_help::c_shortcuts_help;
use crate::components::sidebar::c_sidebar;
use crate::components::top_bar::c_top_bar;
use crate::components::meeting_banner::c_meeting_banner;
use crate::calendar::{DismissedMeetings, DISMISSED_CACHE_FILE};
use crate::components::start_chat::{
    StartChatResult, StartChatTarget, c_start_chat, start_chat_results,
};
use crate::pages::page_activity::activity;
use crate::message_kind::MessageKind;
use crate::shortcuts::Shortcut;
use crate::websockets::{WebsocketData, websocket_builder};
use crate::widgets::context_menu::context_menu_area;
use crate::widgets::centered_overlay::{centered_overlay, top_centered_overlay};
use crate::widgets::selectable_text;

const WINDOW_WIDTH: f32 = 1240.0;
const WINDOW_HEIGHT: f32 = 780.0;
const ZOOM_CACHE_FILE: &str = "zoom.json";
const CHAT_LIST_WIDTH_CACHE_FILE: &str = "chat_list_width.json";

#[derive(Serialize, Deserialize, PartialEq, Debug, Clone)]
pub enum ChatBody {
    Messages,
    Members,
}

#[derive(Serialize, Deserialize, PartialEq, Debug, Clone)]
enum Page {
    Login,
    Team(Option<String>, Option<String>), // current team id, current channel id
    Chat(Option<String>, ChatBody),       // current chat id, chat body
    ChannelInChats(String, String),       // team id, channel id, shown next to the chats
    Activity,
}

// A place to go from the keyboard: the quick switcher, Option+arrows and back/forward
#[derive(Debug, Clone)]
pub enum NavTarget {
    Chat(String),
    Channel(String, String),        // team id, channel id
    ChannelInChats(String, String), // team id, channel id
    Person(String),          // user id, opens or starts the one-on-one chat
    Activity,
}

const MAX_HISTORY: usize = 50;
static NUMBERED_ITEM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\d+\. .+").unwrap());
static EMPTY_NUMBERED_ITEM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\d+\. $").unwrap());
// Hovering a chat or channel fetches it, skip that while the last fetch is this recent
const PREFETCH_FRESH: Duration = Duration::from_secs(15);
// At most this often for messages from unknown chats, which outsiders could send in bulk
const CHAT_LIST_REFRESH_GAP: Duration = Duration::from_secs(30);

#[derive(Debug)]
struct Counter {
    // Authorization info
    access_tokens: Arc<RwLock<HashMap<String, AccessToken>>>,
    is_authorized: bool,
    session_expired: bool,
    signing_in: bool, // The sign-in window is open
    sign_in_error: Option<String>,
    // The refresh token that expired, so the login page doesn't take it back from the cache
    rejected_refresh_token: Option<AccessToken>,
    tenant: String,

    // App info
    page: Page,
    theme: style::Theme,
    emoji_map: IndexMap<String, Emoji>,
    window_width: f32,
    window_height: f32,
    zoom: f32,
    chat_list_width: f32,
    scrollbar_scroll: u64,
    chat_scroll: Option<chat_window::Place>, // Where the open chat was last scrolled to
    chat_pages: usize, // How many pages of the open chat's messages are laid out, see chat_window
    scrollbar_percentage_scroll: f32,
    new_messages_below: Option<(String, usize)>, // Arrived in this conversation while I was scrolled up
    should_send_typing: bool,
    users_typing_timeouts: HashMap<String, HashMap<String, Handle>>, // Where string is the chat id and the other string is the user id
    last_opened_chat: Option<String>,
    kept_in_chat_list: Option<String>, // Stays with the unread chats while it is open
    settling_navigation: Option<Handle>, // Loads where a held navigation key stopped
    last_team_channels: HashMap<String, String>, // Team id to the channel last opened in it
    present_messages: HashSet<String>,
    editing: HashMap<String, EditSession>, // Keyed like message_drafts: the message of mine its box holds
    prefetched_at: HashMap<String, Instant>, // String is the chat or channel id
    older_pages: channel_history::OlderPages,

    // UI state
    reply_options: HashMap<String, bool>, // String is the conversation id
    message_hover: MessageHover,
    chat_list_options: HashMap<String, bool>, // String is the chat id
    channel_list_options: HashMap<String, bool>, // String is the channel id
    team_conversations: HashMap<String, TeamConversations>, // String is the team id
    chat_conversations: HashMap<String, Vec<api::Message>>, // String is the thread id
    activity_expanded_conversations: HashMap<String, (bool, Vec<api::Message>)>, // String is the thread id, bool is toggled
    search_teams_input_value: String,
    search_chats_input_value: String,
    search_users_input_value: String,
    search_emojis_input_value: String,
    message_drafts: HashMap<String, Draft>, // String is the chat or channel id, so a draft stays with its conversation
    draft_attachments: HashMap<String, DraftAttachments>, // Keyed like message_drafts
    empty_draft: Draft,
    empty_attachments: DraftAttachments,
    send_errors: HashMap<String, String>, // Why the last message in a conversation couldn't be sent, keyed like message_drafts
    subject_input_value: Option<String>,
    expanded_image: Option<(String, String)>,
    add_users_checked: HashMap<String, bool>, // Where string is the user id
    show_message_area_emoji_picker: bool,
    show_formatting: bool, // The formatting buttons above the message box, toggled with Aa
    completion: Option<(usize, String, Vec<completion::Item>)>, // The list shown, where its @ or : is in the draft, and what was typed for it
    completion_selected: usize,
    completion_dismissed: Option<usize>, // Where the @ or : was that Escape closed the list for
    completion_seen: Option<(String, String, usize)>, // Conversation, draft and cursor the list last followed
    completion_generation: u64, // Bumped per change, so only the last pause in typing fills the list
    show_message_emoji_picker: bool,
    show_plus_emoji_picker: bool,
    emoji_picker_message_id: Option<String>,
    is_in_emoji_picker: bool,
    is_in_centered_overlay: bool,
    show_more_options: bool,
    context_menu: Option<ContextMenu>,
    // The right click on its way to the menu: where, and the link under it
    right_click: Option<(Point, Option<String>)>,
    show_profile: bool,
    show_status_menu: bool, // The status choices, inside the profile menu
    just_opened_overlay: bool,
    more_menu_message_id: Option<String>,
    is_in_more_options: bool,
    is_in_profile: bool,
    show_add_users: bool,
    renaming: Option<rename::Renaming>,
    show_start_chat: bool,
    show_quick_switcher: bool,
    quick_switcher_query: String,
    quick_switcher_selected: usize,
    quick_switcher_alias_edit: Option<AliasEdit>,
    is_in_alias_input: bool,
    search: Option<SearchState>, // The Cmd+F palette, when open
    search_cache: search::SearchCache,
    search_highlight: Option<String>, // The message a search result opened, tinted until the next navigation
    search_scroll_pending: bool, // Not scrolled to it yet, its messages may still be loading
    aliases: aliases::Aliases,
    command_held: bool,
    show_shortcuts_help: bool,
    show_settings: bool,
    settings: Settings,
    group_domain_input: String,
    group_domain_status: Option<String>, // Looking one up, or why it couldn't be added
    notification_permission: notifications::Permission,
    window_focused: bool,
    read_on_focus: Option<String>, // The open conversation, which got a message while the window was away
    unnotified: Vec<api::Message>, // Messages from threads not loaded yet, until the chat list is
    system_dark: bool, // macOS is in dark mode, checked only while the appearance follows it
    show_shortcut_numbers: bool,
    revealing_shortcut_numbers: Option<Handle>, // Shows them once Cmd has been held a moment
    back_history: Vec<Page>,
    forward_history: Vec<Page>,
    moved_in_history: bool, // By the message being handled, which then isn't a new move
    start_chat_selected: usize,

    // Teams requested data
    me: Profile,
    users: HashMap<String, Profile>,
    user_presences: HashMap<String, Presence>, // Where string is the user id
    teams: Vec<Team>,
    chats: Vec<Chat>,
    // Everything the feed returned, and the part of it from known chats and channels
    all_activities: Vec<api::Message>,
    activities: Vec<api::Message>,
    websockets_connection_info: Option<ConnectionInfo>,
    activity_reports: device_presence::Reports,
    read_up_to: HashMap<String, read_receipts::ReadUpTo>, // String is the chat id
    outside_names_asked: HashSet<String>, // MRIs, see outside_names
    presence_subscriptions: HashSet<String>, // MRIs asked for on the current websocket connection
    calendar_events: Vec<api::CalendarEvent>,
    calendar_requested_at: chrono::DateTime<Utc>,
    chats_refreshed_at: Option<Instant>,
    dismissed_meetings: DismissedMeetings,
}

#[derive(Debug, Clone)]
pub enum Message {
    // Authorization
    SignIn,
    SignInFinished(Result<(), SignInFailure>),
    CheckLoginCache,
    Authorized(AccessToken),
    AuthExpired,

    // App events
    EventOccurred(Event),

    // UI interactions
    MessageAreaEdit(text_editor::Action),
    MessageAreaEnter,
    MessageAreaArrow(isize),
    CompletionMove(isize),
    CompletionAccept(Option<usize>), // The item clicked, None for the selected one
    CompletionDismiss,
    ToggleFormatting,
    Undo,
    Redo,
    RefreshCompletion(u64), // The generation it was asked for
    MessageAreaAction(MessageAreaAction),
    LinkClicked(String),
    OpenTeam(String, String),
    OpenChannelInChats(String, String),
    OpenChat(String),
    ReadChat(String),
    OpenCurrentChat,
    ToggleReplyOptions(String),
    ShowChatMessageOptions(String),
    StopShowChatMessageOptions(String),
    EnterMessageBar(String), // Its part over the message above
    ExpandImage(String, String),
    StopExpandImage,
    SearchTeamsContentChanged(String),
    SearchChatsContentChanged(String),
    SearchUsersContentChanged(String),
    SearchEmojisContentChanged(String),
    SubjectInputContentChanged(String),
    AllowPostIsTyping(()),
    ToggleNewChatMenu,
    Reply(DraftReply),
    RemoveDraftReply,
    OpenPersonChat(String), // The user id of a person mentioned or of a message's author
    CopyText(String),
    Delete(String, Option<String>), // Conversation id, message id
    EditMessage(String), // A message of mine in the open conversation, by id
    CancelEdit,
    // Conversation id, the message as it was before, the edited text to take up again, error
    MessageChangeFailed(String, Option<api::Message>, Option<DraftText>, String),
    Restore(String, Option<String>),
    EmojiPickerScrollTo(f32),
    CopySelected(Vec<(f32, String)>),

    // Right click menu. A click sends where it was, then what is under it, innermost first
    RightClicked(Point),
    LinkRightClicked(String),
    MessageRightClicked(Box<api::Message>, bool), // Whether it can be replied to
    MessageAreaRightClicked,
    OpenContextMenu(Target, Vec<(f32, String)>), // With what is selected in the messages
    ContextMenuPicked(Box<Message>),
    CloseContextMenu,
    AddSubject,
    RemoveSubject,
    ToggleShowMoreOptions(String),
    ToggleShowProfile,
    ToggleStatusMenu,
    SetStatus(my_status::Choice),
    ActivityReported(Result<(), String>),
    StatusSet(my_status::Choice, Result<(), String>),
    ToggleSettings,
    SetAppearance(Appearance),
    PickTheme(style::ThemeName),
    SetAccent(Option<style::Accent>),
    SetNotifications(bool),
    SetNotificationPreviews(bool),
    GroupDomainInput(String),
    AddGroupDomain,
    GotGroupDomain(String, Result<String, String>), // The domain, and its tenant
    RemoveGroupDomain(String),
    NotificationPermission(notifications::Permission),
    NotificationClicked(String), // The thread id
    OpenNotificationSettings,
    CheckSystemAppearance,
    SystemAppearance(bool),
    WindowFocused,
    SetStartChatSelected(usize),
    StartChatOpen(StartChatTarget),
    OpenActivity,
    ToggleExpandActivity(String, u64, String),
    GotExpandedActivity(String, Vec<api::Message>), //callback
    PrefetchChat(String),
    StopShowChatListOptions(String),
    ResizeChatList(f32),
    SaveChatListWidth,
    PrefetchCurrentChat,
    GotChatConversations(String, Conversations), //callback
    GotChatConversationsFirst(String, Conversations), //callback
    PrefetchTeam(String, String),
    StopShowChannelListOptions(String),
    GotConversations(String, TeamConversations), //callback
    OnScroll(Viewport),
    OnChannelScroll(Viewport),
    JumpToLatest,
    LoadOlderChannel(String, String), // team id, channel id
    LoadOlderOpenChannel, // Clicked, for when the threads are too few to scroll
    GotOlderChannel(String, Result<TeamConversations, OlderFailed>), //callback
    PostMessage,
    StartChat(Vec<String>),
    CreatedGroupChat(String, String, DraftText, DraftAttachments), //callback
    MessageSendFailed(String, String, DraftText, DraftAttachments, String), // conversation id, client message id, message, attachments, error
    DismissSendError,
    AddToGroupChat(String, Vec<String>),
    AddedToGroupChat(String, Vec<String>),
    FetchTeamImage(String, String, String, String),
    FetchUserImage(String, String, String),
    FetchMergedProfilePicture(String, Vec<(String, String)>),
    AuthorizeImage(String, String),
    DownloadImage(String, String),
    DownloadFile(File),
    DownloadedFile(Option<String>),
    ToggleShowChatMembers,
    ToggleShowChatAdd,
    StartRename,
    RenameChanged(String),
    RenameHover(bool),
    SaveRename,
    // The chat, the name it had, and how it went
    Renamed(String, Option<String>, Result<(), String>),
    ToggleUserCheckbox(bool, String),
    ToggleMessageAreaEmojiPicker,
    ToggleMessageEmojiPicker(String),
    TogglePlusEmojiPicker(String),
    EnterEmojiPicker,
    ExitEmojiPicker,
    EnterMoreOptions,
    ExitMoreOptions,
    EnterProfile,
    ExitProfile,
    EnterCenteredOverlay,
    ExitCenteredOverlay,
    DragWindow,
    ZoomWindow,
    EmojiPickerSend(String, String),
    EmojiPickerReaction(String, String, String, String),
    EmotionClicked(String, Emotion),
    UploadFile,
    Paste,
    Pasted(String, Pasted), // conversation id
    FileDropped(PathBuf),
    AddDraftAttachments(String, DraftAttachments), // conversation id
    RemoveDraftImage(usize),
    RemoveDraftFile(usize),
    Shortcut(Shortcut),
    SettleNavigation(NavTarget),
    RevealShortcutNumbers,
    QuickSwitcherQueryChanged(String),
    QuickSwitcherHover(usize),
    QuickSwitcherOpen(usize),
    QuickSwitcherSubmit,
    QuickSwitcherAliasChanged(String),
    QuickSwitcherAliasSubmit,
    QuickSwitcherAliasHover(bool),
    SearchInput(String),
    SearchSettled(u64), // Generation of the query typing stopped at
    SearchResults(u64, String, usize, Result<api::SearchPage, search::SearchFailure>), // Generation, KQL, offset
    SearchHover(usize),
    SearchOpen(usize),
    SearchSubmit,
    SearchScrolled(Viewport),
    SearchHitShown,

    // Teams requests
    GotActivities(Vec<api::Message>),
    GotUsers(HashMap<String, Profile>, Profile),
    GotOutsideNames(Vec<String>, Option<Vec<Profile>>), // The MRIs asked for, None when that failed
    GotUserDetails(Vec<Team>, Vec<Chat>),
    GotCalendarEvents(Option<Vec<api::CalendarEvent>>),

    // Meeting reminders
    CalendarTick,
    DismissMeetingReminder(String),
    JoinMeeting(String, String), // reminder key, join url

    // Websockets
    WSConnected(ConnectionInfo),
    GotWSMessage(WebsocketMessage),
    ReadUpdate, // Somebody read a chat
    GotReadPositions(String, read_receipts::ReadUpTo), // String is the chat id
    GotWSPresences(Presences),
    TypingTimeoutFinished(String, String),

    // Screenshots of the demo build
    #[cfg(feature = "demo")]
    Demo(demo::shoot::Event),

    // Other
    DoNothing(()),
    Join,          // For testing
    Hello(String), // For testing
}

// Moves the read marker of a chat or channel to now, so Teams shows it as read everywhere
fn mark_read_task(
    tokens: Arc<RwLock<HashMap<String, AccessToken>>>,
    tenant: &str,
    thread_id: String,
) -> Task<Message> {
    authed_task(
        tokens,
        "https://ic3.teams.office.com/.default",
        tenant,
        move |token| async move {
            let time = get_epoch_ms();
            let body = format!("{{\"consumptionhorizon\":\"{};{};{}\"}}", time, time, time);
            // A failed read receipt shouldn't take anything down
            if let Err(e) = consumption_horizon(&token, &thread_id, body).await {
                eprintln!("Failed to mark conversation as read: {}", e);
            }
        },
        Message::DoNothing,
    )
}

// Scrolls to the newest message. Chats and channels are both anchored at the bottom, and only the
// one on screen exists.
pub fn snap_to_latest() -> Task<Message> {
    Task::batch([
        snap_to(Id::new("conversation_column"), RelativeOffset::START),
        snap_to(Id::new("channel_column"), RelativeOffset::START),
    ])
}

fn authed_task<T, F, Fut>(
    tokens: Arc<RwLock<HashMap<String, AccessToken>>>,
    scope: &str,
    tenant: &str,
    action: F,
    on_success: impl FnOnce(T) -> Message + Send + 'static,
) -> Task<Message>
where
    F: FnOnce(AccessToken) -> Fut + Send + 'static,
    Fut: Future<Output = T> + Send,
    T: Send + 'static,
{
    authenticated_task(tokens, scope, tenant, action, move |result| match result {
        Ok(val) => on_success(val),
        Err(AuthError::TokenExpired(_)) => Message::AuthExpired,
        Err(AuthError::Other(_)) => Message::DoNothing(()),
    })
}

// Read only: fetches the meetings of the next day for the reminder banner
fn calendar_task(tokens: Arc<RwLock<HashMap<String, AccessToken>>>, tenant: &str) -> Task<Message> {
    authed_task(
        tokens,
        "https://graph.microsoft.com/.default",
        tenant,
        |token| async move {
            let now = Utc::now();
            let start = calendar::graph_time_param(now);
            let end = calendar::graph_time_param(now + calendar::CALENDAR_LOOKAHEAD);
            // A failed refresh keeps the meetings from the last one
            match calendar_view(&token, &start, &end).await {
                Ok(view) => Some(view.value),
                Err(e) => {
                    eprintln!("Failed to fetch calendar: {}", e);
                    None
                }
            }
        },
        Message::GotCalendarEvents,
    )
}

fn user_details_task(
    access_tokens: Arc<RwLock<HashMap<String, AccessToken>>>,
    tenant: &str,
) -> Task<Message> {
    authed_task(
        access_tokens,
        "https://chatsvcagg.teams.microsoft.com/.default",
        tenant,
        |token| async move {
            match teams_me(&token).await {
                Ok(user_details) => {
                    save_to_cache("teams.json", &user_details.teams);
                    save_to_cache("chats.json", &user_details.chats);
                    Some((user_details.teams, user_details.chats))
                }
                Err(e) => {
                    eprintln!("Failed to fetch the chats and teams: {}", e);
                    None
                }
            }
        },
        |result| match result {
            Some((teams, chats)) => Message::GotUserDetails(teams, chats),
            None => Message::DoNothing(()),
        },
    )
}

fn init_tasks(
    access_tokens: std::sync::Arc<RwLock<HashMap<String, AccessToken>>>,
    tenant: String,
    first_chat: Option<String>,
) -> Task<Message> {
    let mut tasks = vec![
        calendar_task(Arc::clone(&access_tokens), &tenant),
        authed_task(
            Arc::clone(&access_tokens),
            "https://ic3.teams.office.com/.default",
            &tenant,
            |token| async move {
                conversations(&token, "48:notifications", &None)
                    .await
                    .unwrap()
                    .messages
            },
            Message::GotActivities,
        ),
        user_details_task(Arc::clone(&access_tokens), &tenant),
        authed_task(
            Arc::clone(&access_tokens),
            "https://graph.microsoft.com/.default",
            &tenant,
            |token| async move {
                let mut profile_map = HashMap::new();
                let mut next_link_params = Some("$top=555".to_string());
                while let Some(params) = next_link_params.take() {
                    let users_value = users(&token, &params).await.unwrap();
                    for profile in users_value.value {
                        profile_map.insert(profile.id.clone(), profile);
                    }
                    next_link_params = users_value
                        .next_link
                        .map(|url| url.replace("https://graph.microsoft.com/v1.0/users?", ""));
                }
                let profile = me(&token).await.unwrap();
                save_to_cache("users.json", &profile_map.to_owned());
                save_to_cache("me.json", &profile.to_owned());
                (profile_map, profile)
            },
            |result| Message::GotUsers(result.0, result.1),
        ),
    ];

    if let Some(thread_id) = first_chat {
        let thread_id_clone = thread_id.clone();
        tasks.push(authed_task(
            Arc::clone(&access_tokens),
            "https://ic3.teams.office.com/.default",
            &tenant,
            move |token| async move {
                conversations(&token, &thread_id, &None).await.unwrap()
            },
            move |result| Message::GotChatConversationsFirst(thread_id_clone, result),
        ));
    }

    if region::is_known() {
        return Task::batch(tasks);
    }
    // The first run (or one whose skype token is still cached from before Crews kept the region)
    // asks which region the tenant is in, so the requests go to its services. Without an answer
    // they go to emea's.
    authed_task(
        access_tokens,
        "https://api.spaces.skype.com/Authorization.ReadWrite",
        &tenant,
        |token| async move {
            if let Err(e) = learn_region(&token).await {
                eprintln!("Failed to learn the tenant's region: {}", e);
            }
        },
        Message::DoNothing,
    )
    .chain(Task::batch(tasks))
}

// Why an edit or delete didn't go through
fn change_error_text(error: &str, editing: bool) -> String {
    let what = if editing { "save the edit" } else { "delete the message" };
    if error.contains("Status code: 429") {
        format!("Couldn't {what}: Teams is limiting requests, try again in a moment")
    } else if error.contains("Status code: 403") {
        format!("Couldn't {what}: Teams doesn't allow it here")
    } else {
        format!("Couldn't {what}")
    }
}

// What the composer says when a send fails: the step that failed, without the raw response
fn send_error_text(error: &str) -> String {
    if error.contains("AclCheckFailed") && error.contains("NewPost") {
        return "Couldn't send: this channel only allows replies, not new posts".to_string();
    }
    match error.split_once(": Status code:") {
        Some((step, _)) if step.starts_with("Failed to ") => {
            format!("Couldn't send: failed to {}", &step["Failed to ".len()..])
        }
        _ => "Couldn't send the message".to_string(),
    }
}

// Uploads the files not uploaded yet, one after the other like Teams, and links them where Teams
// would. Each upload is kept on its file, so if a later step fails a retry doesn't upload it again.
async fn upload_draft_files(
    token: &AccessToken,
    destination: &FileDestination,
    files: &mut [DraftFile],
) -> Result<Vec<serde_json::Value>, String> {
    let mut folder = None;
    let mut entries = Vec::new();
    for file in files.iter_mut() {
        let uploaded = match &file.uploaded {
            Some(uploaded) => uploaded.clone(),
            None => {
                if folder.is_none() {
                    folder = Some(match destination {
                        FileDestination::Channel { group_id, channel_id } => {
                            channel_files_folder(token, group_id, channel_id)
                                .await
                                .map_err(|e| format!("Failed to find the channel's files: {}", e))?
                        }
                        FileDestination::Chat | FileDestination::SelfChat => DriveFolder::MyChatFiles,
                    });
                }
                let folder = folder.as_ref().unwrap();
                let uploaded = upload_drive_file(token, folder, &file.file_name, &file.path)
                    .await
                    .map_err(|e| format!("Failed to upload {}: {}", file.file_name, e))?;
                file.uploaded = Some(uploaded.clone());
                uploaded
            }
        };

        // Without the link the chat's members couldn't open it. Asking twice returns the same link.
        let link = if *destination == FileDestination::Chat {
            Some(
                create_org_view_link(token, &uploaded.parent_reference.drive_id, &uploaded.id)
                    .await
                    .map_err(|e| format!("Failed to share {}: {}", uploaded.name, e))?,
            )
        } else {
            None
        };
        let in_channel = matches!(destination, FileDestination::Channel { .. });
        entries.push(attachments::file_entry(&uploaded, link.as_ref(), in_channel));
    }
    Ok(entries)
}

fn post_message_task(
    message_area_text: DraftText,
    acess_tokens_arc: Arc<RwLock<HashMap<String, AccessToken>>>,
    tenant: String,
    conversation_id: String,
    me_id: String,
    me_display_name: Option<String>,
    subject: Option<String>,
    draft: DraftAttachments,
    destination: FileDestination,
    present_messages: &mut HashSet<String>,
    chat_conversations: &mut HashMap<String, Vec<api::Message>>,
    team_conversations: &mut HashMap<String, TeamConversations>,
    chats: &mut Vec<Chat>,
) -> Task<Message> {
    // Update conversations
    let Outgoing { html: text_html, mentions } = if message_area_text.text.trim().is_empty() {
        Outgoing { html: String::new(), mentions: "[]".to_string() }
    } else {
        message_area_text.to_html()
    };

    let mut rng = StdRng::from_os_rng();
    let message_client_id: u64 = rng.random(); // generate the message_id randomly
    let message_client_id = message_client_id.to_string();

    let timestamp = Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let DraftAttachments { images, files, reply } = draft;
    let quoted_messages = reply.as_ref().map(DraftReply::quoted_messages);
    // The quote goes first, as Teams web sends it
    let text_html = match &reply {
        Some(reply) => format!("{}{}", reply.to_html(), text_html),
        None => text_html,
    };

    // Until the upload is done the images show from local copies; Teams echoes the real urls back
    let mut preview_html = text_html.clone();
    for (index, image) in images.iter().enumerate() {
        let src = attachments::local_preview_url(&message_client_id, index);
        save_cached_image(ams_image_identifier(&src), "jpeg", image.bytes.clone());
        preview_html.push_str(&attachments::image_html(&src, &format!("preview-{}", index), image));
    }

    let prefetched_message = api::Message {
        id: Some("-1".to_string()),
        client_message_id: Some(message_client_id.clone()),
        conversation_link: Some(format!("blah/{}", conversation_id)),
        from: Some(format!("8:orgid:{}", me_id)),
        compose_time: Some(timestamp.clone()),
        original_arrival_time: Some(timestamp.clone()),
        content: Some(preview_html),
        message_type: Some("RichText/Html".to_string()),
        container_id: None,
        im_display_name: me_display_name.clone(),
        properties: Some(api::MessageProperties {
            // Clickable once Teams echoes the message back with its mentions
            mentions: None,
            edittime: 0,
            deletetime: 0,
            systemdelete: false,
            emotions: None,
            is_read: Some(true),
            activity: None,
            subject: subject.clone(),
            title: None,
            cards: None,
            files: (!files.is_empty()).then(|| files.iter().map(attachments::sending_file).collect()),
        }),
    };

    if let Some(conversation) = chat_conversations.get_mut(&conversation_id) {
        conversation.insert(0, prefetched_message.clone());
    }

    if let Some(conversation) = team_conversations.get_mut(&conversation_id) {
        conversation.reply_chains.insert(
            0,
            Conversation {
                messages: vec![prefetched_message.clone()],
                container_id: prefetched_message.id.clone().unwrap(),
                id: prefetched_message.id.clone().unwrap(),
                latest_delivery_time: prefetched_message
                    .original_arrival_time
                    .unwrap_or("n/a".to_string()),
            },
        );
    }

    if let Some(pos) = chats.iter_mut().position(|chat| chat.id == conversation_id) {
        let chat = chats.remove(pos);
        chats.insert(0, chat);
    }

    present_messages.insert(message_client_id.clone());

    let failed_conversation_id = conversation_id.clone();
    let failed_client_message_id = message_client_id.clone();
    let failed_images = images.clone();
    let failed_reply = reply.clone();
    let upload_tokens = acess_tokens_arc.clone();
    let upload_tenant = tenant.clone();

    authed_task(
        acess_tokens_arc,
        "https://ic3.teams.office.com/.default",
        &tenant,
        move |token| async move {
            let mut files = files;
            let mut html = text_html;
            let mut object_ids = Vec::new();
            if !images.is_empty() {
                let spaces_token = get_or_gen_token(
                    upload_tokens.clone(),
                    "https://api.spaces.skype.com/Authorization.ReadWrite",
                    &upload_tenant,
                )
                .await
                .map_err(|e| (format!("{:?}", e), files.clone()))?;
                let media_url = media_service_url(&spaces_token)
                    .await
                    .map_err(|e| (e.to_string(), files.clone()))?;
                // A channel reply's id carries ";messageid=…", the members can read through the channel
                let readers = conversation_id.split(';').next().unwrap_or(&conversation_id);

                for image in &images {
                    let object_id =
                        upload_image(&token, &media_url, readers, &image.file_name, image.bytes.clone())
                            .await
                            .map_err(|e| (format!("Failed to upload {}: {}", image.file_name, e), files.clone()))?;
                    let src = format!("{}/v1/objects/{}/views/imgo", media_url, object_id);
                    // So the echoed message shows it without downloading it back
                    save_cached_image(ams_image_identifier(&src), "jpeg", image.bytes.clone());
                    html.push_str(&attachments::image_html(&src, &object_id, image));
                    object_ids.push(object_id);
                }
            }

            let mut file_entries = Vec::new();
            if !files.is_empty() {
                let graph_token = get_or_gen_token(
                    upload_tokens,
                    "https://graph.microsoft.com/.default",
                    &upload_tenant,
                )
                .await
                .map_err(|e| (format!("{:?}", e), files.clone()))?;
                file_entries = upload_draft_files(&graph_token, &destination, &mut files)
                    .await
                    .map_err(|e| (e, files.clone()))?;
            }
            let files_json = serde_json::to_string(&file_entries).unwrap();

            let message = TeamsMessage {
                id: "-1",
                msg_type: "Message",
                conversationid: &conversation_id,
                conversation_link: &format!("blah/{}", conversation_id),
                from: &format!("8:orgid:{}", me_id),
                composetime: &timestamp,
                originalarrivaltime: &timestamp,
                content: &html,
                messagetype: "RichText/Html",
                contenttype: "Text",
                imdisplayname: me_display_name.as_deref(),
                clientmessageid: &message_client_id.to_string(),
                call_id: "",
                state: 0,
                version: "0",
                amsreferences: object_ids.iter().map(String::as_str).collect(),
                properties: Properties {
                    importance: "",
                    subject: subject.as_deref(),
                    title: "",
                    cards: "[]",
                    links: "[]",
                    mentions: &mentions,
                    onbehalfof: None,
                    files: &files_json,
                    qtd_msgs: quoted_messages.as_deref(),
                    policy_violation: None,
                    format_variant: "TEAMS",
                    edittime: None,
                },
                post_type: "Standard",
                cross_post_channels: vec![],
            };

            let body = serde_json::to_string_pretty(&message).unwrap();

            send_message(&token, &conversation_id, body)
                .await
                .map(|_| ())
                .map_err(|e| (e.to_string(), files))
        },
        move |result| match result {
            Ok(()) => Message::DoNothing(()),
            Err((e, files)) => {
                eprintln!("Failed to send message: {}", e);
                Message::MessageSendFailed(
                    failed_conversation_id,
                    failed_client_message_id,
                    message_area_text,
                    DraftAttachments {
                        images: failed_images,
                        files,
                        reply: failed_reply,
                    },
                    e,
                )
            }
        },
    )
}

// The selected pieces of the messages, each with its height on the page, as one text
fn selected_text(selection: Vec<(f32, String)>) -> String {
    let line_height_min = 18.0;
    let mut last_y = 0.0;

    let mut selection_string = String::new();

    for (y, word) in selection {
        if last_y != 0.0 {
            let height_diff = y - last_y;
            let newlines = (height_diff / line_height_min).floor() as i32;
            for _ in 0..newlines {
                selection_string += "\n"
            }
        }

        last_y = y;

        selection_string += &word
    }

    selection_string
}

// Only forward the uncaptured events update() handles: every message re-runs view(),
// so passing mouse moves through would rebuild the whole UI on each pixel
fn app_event(event: Event, status: event::Status, _window: window::Id) -> Option<Message> {
    // A focused text input captures any Cmd+letter, the alias one has to reach the switcher anyway,
    // and Cmd+K has to close the switcher from its own input
    if let Event::Keyboard(keyboard::Event::KeyPressed { ref key, physical_key, modifiers, .. }) = event
        && matches!(
            shortcuts::global_shortcut(key, physical_key, modifiers),
            Some(Shortcut::EditAlias | Shortcut::QuickSwitcher)
        )
    {
        return Some(Message::EventOccurred(event));
    }
    if status == event::Status::Captured {
        return None;
    }
    match event {
        Event::Window(window::Event::Resized(_))
        | Event::Mouse(
            mouse::Event::ButtonReleased(_)
            | mouse::Event::ButtonPressed(mouse::Button::Back | mouse::Button::Forward),
        )
        | Event::Keyboard(keyboard::Event::KeyPressed { .. })
        | Event::Keyboard(keyboard::Event::KeyReleased { .. })
        | Event::Keyboard(keyboard::Event::ModifiersChanged(_))
        | Event::Window(window::Event::Unfocused) => Some(Message::EventOccurred(event)),
        Event::Window(window::Event::FileDropped(path)) => Some(Message::FileDropped(path)),
        Event::Window(window::Event::Focused) => Some(Message::WindowFocused),
        _ => None,
    }
}

// The channel last opened in the team, or its General channel, which shares the team's id
pub fn team_channel(last_team_channels: &HashMap<String, String>, team: &Team) -> String {
    last_team_channels
        .get(&team.id)
        .filter(|channel_id| team.channels.iter().any(|channel| &channel.id == *channel_id))
        .cloned()
        .unwrap_or_else(|| team.id.clone())
}

// Switching between a chat's messages and its members isn't a move for back/forward
// The page a conversation target opens, None for the targets that aren't a conversation
fn target_page(target: &NavTarget) -> Option<Page> {
    match target {
        NavTarget::Chat(chat_id) => Some(Page::Chat(Some(chat_id.clone()), ChatBody::Messages)),
        NavTarget::Channel(team_id, channel_id) => {
            Some(Page::Team(Some(team_id.clone()), Some(channel_id.clone())))
        }
        NavTarget::ChannelInChats(team_id, channel_id) => {
            Some(Page::ChannelInChats(team_id.clone(), channel_id.clone()))
        }
        NavTarget::Person(_) | NavTarget::Activity => None,
    }
}

fn same_place(a: &Page, b: &Page) -> bool {
    match (a, b) {
        (Page::Chat(a, _), Page::Chat(b, _)) => a == b,
        _ => a == b,
    }
}

// The next index from current in the given direction that passes the filter, starting at an end
// when there is no current one
fn step_index(
    current: Option<usize>,
    len: usize,
    forward: bool,
    filter: impl Fn(usize) -> bool,
) -> Option<usize> {
    let indices: Vec<usize> = match (current, forward) {
        (Some(index), true) => (index + 1..len).collect(),
        (Some(index), false) => (0..index).rev().collect(),
        (None, true) => (0..len).collect(),
        (None, false) => (0..len).rev().collect(),
    };

    indices.into_iter().find(|index| filter(*index))
}

// Pasted rather than typed, so markdown in it doesn't turn into styles as it goes in
fn content_send(content: &mut Draft, message: &str) {
    content.perform(Action::Edit(Edit::Paste(Arc::new(message.to_string()))));
}

// Inserts a markdown link around the selection and selects the "url" placeholder to type over
fn content_link(content: &mut Draft, selection: Option<String>, open: &str) {
    content_send(content, open);
    if let Some(selection) = selection {
        content_send(content, &selection);
    }
    content_send(content, "](url)");

    content.perform(Action::Move(Motion::Left));
    for _ in "url".chars() {
        content.perform(Action::Select(Motion::Left));
    }
}

impl Counter {
    // The one-on-one chat with a person, or the draft of one started before
    fn one_on_one_with(&self, user_id: &str) -> Option<String> {
        self.chats
            .iter()
            .find(|chat| {
                chat.members.len() == 2
                    && chat
                        .members
                        .iter()
                        .any(|member| member.mri.replace("8:orgid:", "") == user_id)
            })
            .map(|chat| chat.id.clone())
    }

    fn current_conversation_id(&self) -> Option<String> {
        match &self.page {
            Page::Team(_, Some(channel_id)) | Page::ChannelInChats(_, channel_id) => {
                Some(channel_id.clone())
            }
            Page::Chat(Some(chat_id), _) => Some(chat_id.clone()),
            _ => None,
        }
    }

    // Why I can't write in the open chat or channel, which then has no message box
    fn posting_restriction(&self) -> Option<&'static str> {
        match &self.page {
            Page::Team(Some(team_id), Some(channel_id)) | Page::ChannelInChats(team_id, channel_id) => {
                let team = self.teams.iter().find(|team| &team.id == team_id)?;
                let channel = team.channels.iter().find(|channel| &channel.id == channel_id)?;
                posting::channel_restriction(team, channel)
            }
            Page::Chat(Some(chat_id), _) => {
                posting::chat_restriction(self.chats.iter().find(|chat| &chat.id == chat_id)?)
            }
            _ => None,
        }
    }

    // Near enough the newest message that a new one should scroll into view
    fn is_at_latest(&self) -> bool {
        self.scrollbar_scroll < 60
    }

    // How many messages arrived in the open conversation while I was scrolled up
    fn new_messages_below_count(&self) -> usize {
        match (&self.new_messages_below, self.current_conversation_id()) {
            (Some((conversation_id, count)), Some(open)) if *conversation_id == open => *count,
            _ => 0,
        }
    }

    // A new message in the open conversation follows it down when I'm at the bottom, and
    // otherwise counts towards the pill that takes me there
    fn follow_new_message(&mut self, conversation_id: &str) -> Task<Message> {
        if self.is_at_latest() {
            return snap_to_latest();
        }
        let count = self.new_messages_below_count();
        self.new_messages_below = Some((conversation_id.to_string(), count + 1));
        match (&self.page, self.chat_scroll) {
            (Page::Chat(..), Some(before)) => chat_window::hold_place(before),
            _ => Task::none(),
        }
    }

    // The open conversation has a message box to write, attach or reply in
    fn can_post(&self) -> bool {
        self.current_conversation_id().is_some() && self.posting_restriction().is_none()
    }

    fn current_start_chat_results(&self) -> Vec<StartChatResult> {
        start_chat_results(
            &self.chats,
            &self.teams,
            &self.users,
            &self.me,
            &self.search_users_input_value,
        )
    }

    // Keeps the keyboard selection in view
    fn snap_to_start_chat_selected(&self, count: usize) -> Task<Message> {
        let y = if count > 1 {
            self.start_chat_selected as f32 / (count - 1) as f32
        } else {
            0.0
        };
        snap_to(Id::new("members_column"), RelativeOffset { x: 0.0, y })
    }

    fn current_draft(&self) -> &Draft {
        self.current_conversation_id()
            .and_then(|conversation_id| self.message_drafts.get(&conversation_id))
            .unwrap_or(&self.empty_draft)
    }

    // The @ or : being typed in the draft, unless Escape closed its list
    fn live_query(&self) -> Option<completion::Query> {
        if !self.can_post() {
            return None;
        }
        let draft = self.current_draft();
        if draft.selection().is_some() {
            return None;
        }
        let query = completion::query(&draft.text(), draft.cursor_offset(), draft.spans())?;
        (self.completion_dismissed != Some(query.range.start)).then_some(query)
    }

    // The @ or : being completed and the list shown for it, which Enter or a click picks from
    fn current_completion(&self) -> Option<(completion::Query, Vec<completion::Item>)> {
        let query = self.live_query()?;
        let (start, _, items) = self.completion.as_ref()?;
        (*start == query.range.start).then(|| (query, items.clone()))
    }

    // Enter or Tab right after a keystroke, before the pause fills the list, would pick from the
    // list for what was typed before it, say Tijn for @Tim. They refresh it first.
    fn refresh_stale_completion(&mut self) {
        let Some(query) = self.live_query() else {
            return;
        };
        let current = self
            .completion
            .as_ref()
            .is_some_and(|(start, typed, _)| *start == query.range.start && *typed == query.text);
        if !current {
            self.refresh_completion();
        }
    }

    // The list follows the draft after every message, whatever changed it: it closes at once when
    // what's typed stops being an @ or :, and fills in once typing pauses for a moment, instead of
    // filtering the directory on every keystroke
    fn follow_completion(&mut self) -> Task<Message> {
        let seen = self.current_conversation_id().map(|conversation_id| {
            let draft = self.current_draft();
            (conversation_id, draft.text(), draft.cursor_offset())
        });
        if seen == self.completion_seen {
            return Task::none();
        }
        self.completion_seen = seen;

        // Escape keeps the list closed only for the @ or : it was pressed on
        let draft = self.current_draft();
        let typed_at = completion::query(&draft.text(), draft.cursor_offset(), draft.spans())
            .map(|query| query.range.start);
        if typed_at != self.completion_dismissed {
            self.completion_dismissed = None;
        }

        let Some(query) = self.live_query() else {
            self.completion = None;
            return Task::none();
        };
        if self.completion.as_ref().is_some_and(|(start, _, _)| *start != query.range.start) {
            self.completion = None;
        }
        self.completion_generation += 1;
        let generation = self.completion_generation;
        Task::perform(sleep(Duration::from_millis(150)), move |_| Message::RefreshCompletion(generation))
    }

    fn refresh_completion(&mut self) {
        self.completion = self.live_query().and_then(|query| {
            let items = match query.trigger {
                completion::Trigger::Emoji => {
                    completion::emoji_items(&query.text, &self.emoji_map, emoji_usage::score)
                }
                completion::Trigger::Mention => {
                    completion::mention_items(&query.text, self.mention_candidates())
                }
            };
            (!items.is_empty()).then_some((query.range.start, query.text, items))
        });
        self.completion_selected = 0;
    }

    // Who can be mentioned here: the other members of a group chat (a one-on-one has nobody to call
    // in), and in a channel the directory without outside guests, as the team's members aren't kept
    fn mention_candidates(&self) -> Vec<&Profile> {
        let is_other = |profile: &&Profile| profile.id != self.me.id;
        match &self.page {
            Page::Chat(Some(chat_id), _) => {
                let Some(chat) = self.chats.iter().find(|chat| &chat.id == chat_id) else {
                    return Vec::new();
                };
                if chat.members.len() <= 2 {
                    return Vec::new();
                }
                chat.members
                    .iter()
                    .filter_map(|member| self.users.get(member.mri.strip_prefix("8:orgid:")?))
                    .filter(is_other)
                    .collect()
            }
            Page::Team(_, Some(_)) | Page::ChannelInChats(_, _) => self
                .users
                .values()
                .filter(is_other)
                .filter(|profile| !org_boundary::is_outside_guest(profile) && !outside_names::is_outside(profile))
                .collect(),
            _ => Vec::new(),
        }
    }

    fn current_completion_list(&self) -> Option<completion::CompletionList> {
        let (_, items) = self.current_completion()?;
        let selected = self.completion_selected.min(items.len() - 1);
        Some(completion::CompletionList { items, selected })
    }

    fn current_send_error(&self) -> Option<&str> {
        self.current_conversation_id()
            .and_then(|conversation_id| self.send_errors.get(&conversation_id))
            .map(String::as_str)
    }

    fn current_edit(&self) -> Option<&EditSession> {
        self.editing.get(&self.current_conversation_id()?)
    }

    // An edit has no attachments of its own; those of the draft it set aside show again after it
    fn shown_draft_attachments(&self) -> &DraftAttachments {
        if self.current_edit().is_some() { &self.empty_attachments } else { self.current_draft_attachments() }
    }

    // The messages loaded for a chat, or for a channel its posts and their replies
    fn conversation_messages<'a>(&'a self, conversation_id: &str) -> Box<dyn Iterator<Item = &'a api::Message> + 'a> {
        if let Some(messages) = self.chat_conversations.get(conversation_id) {
            return Box::new(messages.iter());
        }
        match self.team_conversations.get(conversation_id) {
            Some(channel) => Box::new(channel.reply_chains.iter().flat_map(|chain| chain.messages.iter())),
            None => Box::new(std::iter::empty()),
        }
    }

    fn conversation_message_mut(&mut self, conversation_id: &str, message_id: &str) -> Option<&mut api::Message> {
        let is_it = |message: &&mut api::Message| message.id.as_deref() == Some(message_id);
        if let Some(messages) = self.chat_conversations.get_mut(conversation_id) {
            return messages.iter_mut().find(is_it);
        }
        self.team_conversations
            .get_mut(conversation_id)?
            .reply_chains
            .iter_mut()
            .flat_map(|chain| chain.messages.iter_mut())
            .find(is_it)
    }

    // Opens a message of mine in the message box, the newest one with None. Only what's loaded
    // is looked at, nothing is fetched. What the box held waits until the edit ends.
    fn start_edit(&mut self, message_id: Option<&str>) -> Option<Task<Message>> {
        let conversation_id = self.current_conversation_id()?;
        if !self.can_post() {
            return None;
        }
        let me_id = self.me.id.clone();
        let (message, editable) = match message_id {
            None => message_edit::newest_editable(self.conversation_messages(&conversation_id), &me_id)?,
            Some(id) => {
                let message = self.conversation_messages(&conversation_id).find(|message| message.id.as_deref() == Some(id))?;
                (message, Editable::of(message, &me_id)?)
            }
        };
        let message = message.clone();
        self.end_edit(&conversation_id);

        let mut draft = Draft::from(editable.draft.clone());
        draft.perform(Action::Move(Motion::DocumentEnd));
        let set_aside = self.message_drafts.insert(conversation_id.clone(), draft);
        let subject = self.subject_input_value.take();
        self.completion = None;
        self.send_errors.remove(&conversation_id);
        self.editing.insert(conversation_id, EditSession { message, editable, set_aside, subject });
        Some(focus(Id::new("message_area")))
    }

    // Gives the box back what it held before the edit
    fn end_edit(&mut self, conversation_id: &str) -> Option<EditSession> {
        let mut session = self.editing.remove(conversation_id)?;
        match session.set_aside.take() {
            Some(draft) => self.message_drafts.insert(conversation_id.to_string(), draft),
            None => self.message_drafts.remove(conversation_id),
        };
        self.subject_input_value = session.subject.take();
        self.completion = None;
        Some(session)
    }

    // One request at most: none when nothing changed, a delete when the text is gone, else the edit
    fn save_edit(&mut self) -> Task<Message> {
        let Some(conversation_id) = self.current_conversation_id() else {
            return Task::none();
        };
        let text = self.current_draft().to_text();
        let Some(session) = self.end_edit(&conversation_id) else {
            return Task::none();
        };
        if text == session.editable.draft {
            return Task::none();
        }
        let Some(message_id) = session.message.id.clone() else {
            return Task::none();
        };
        let original = session.message;
        let now = Utc::now();

        if text.text.trim().is_empty() {
            if let Some(properties) = self
                .conversation_message_mut(&conversation_id, &message_id)
                .and_then(|message| message.properties.as_mut())
            {
                properties.deletetime = now.timestamp_millis();
            }
            let failed_conversation_id = conversation_id.clone();
            return authed_task(
                self.access_tokens.clone(),
                "https://ic3.teams.office.com/.default",
                &self.tenant,
                move |token| async move {
                    delete_message(&token, &conversation_id, &message_id).await.map(|_| ()).map_err(|e| e.to_string())
                },
                move |result| match result {
                    Ok(()) => Message::DoNothing(()),
                    Err(e) => Message::MessageChangeFailed(failed_conversation_id, Some(original), None, e),
                },
            );
        }

        let Outgoing { html, mentions } = session.editable.content(&text);
        let edittime = now.timestamp_millis();
        let version = now.to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let properties = original.properties.as_ref();
        let files = properties
            .and_then(|properties| properties.files.as_ref())
            .and_then(|files| serde_json::to_string(files).ok())
            .unwrap_or_else(|| "[]".to_string());
        // As Teams web links it: the conversation, and for a channel the post it's in
        let conversation_link = original
            .conversation_link
            .as_deref()
            .and_then(|link| link.rsplit_once("/conversations/"))
            .map_or_else(|| format!("conversation/{}", conversation_id), |(_, link)| format!("conversation/{}", link));
        let body = serde_json::to_string(&TeamsMessage {
            id: &message_id,
            msg_type: "Message",
            conversationid: &conversation_id,
            conversation_link: &conversation_link,
            from: &format!("8:orgid:{}", self.me.id),
            composetime: original.compose_time.as_deref().unwrap_or_default(),
            originalarrivaltime: original.original_arrival_time.as_deref().unwrap_or_default(),
            content: &html,
            messagetype: "RichText/Html",
            contenttype: "Text",
            imdisplayname: original.im_display_name.as_deref(),
            clientmessageid: original.client_message_id.as_deref().unwrap_or_default(),
            call_id: "",
            state: 0,
            version: &version,
            amsreferences: session.editable.ams_references().iter().map(String::as_str).collect(),
            properties: Properties {
                importance: "",
                subject: properties.and_then(|properties| properties.subject.as_deref()),
                title: properties.and_then(|properties| properties.title.as_deref()).unwrap_or_default(),
                cards: "[]",
                links: "[]",
                mentions: &mentions,
                onbehalfof: None,
                files: &files,
                qtd_msgs: session.editable.quoted_messages(),
                policy_violation: None,
                format_variant: "TEAMS",
                edittime: Some(edittime),
            },
            post_type: "Standard",
            cross_post_channels: vec![],
        })
        .unwrap();

        // Shown edited right away; Teams echoes it back over the websocket
        if let Some(message) = self.conversation_message_mut(&conversation_id, &message_id) {
            message.content = Some(html);
            if let Some(properties) = message.properties.as_mut() {
                properties.edittime = edittime;
                properties.mentions = serde_json::from_value::<api::MessageProperties>(serde_json::json!({ "mentions": mentions }))
                    .ok()
                    .and_then(|parsed| parsed.mentions);
            }
        }

        let failed_conversation_id = conversation_id.clone();
        authed_task(
            self.access_tokens.clone(),
            "https://ic3.teams.office.com/.default",
            &self.tenant,
            move |token| async move {
                edit_message(&token, &conversation_id, &message_id, body).await.map_err(|e| e.to_string())
            },
            move |result| match result {
                Ok(()) => Message::DoNothing(()),
                Err(e) => Message::MessageChangeFailed(failed_conversation_id, Some(original), Some(text), e),
            },
        )
    }

    fn current_draft_attachments(&self) -> &DraftAttachments {
        self.current_conversation_id()
            .and_then(|conversation_id| self.draft_attachments.get(&conversation_id))
            .unwrap_or(&self.empty_attachments)
    }

    // Loads the images off the UI thread and adds them, and any other files, to the conversation's draft
    fn attach_files(&self, paths: Vec<PathBuf>) -> Task<Message> {
        if !self.can_post() {
            return Task::none();
        }
        let Some(conversation_id) = self.current_conversation_id() else {
            return Task::none();
        };

        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || attachments::load_attachments(&paths))
                    .await
                    .unwrap_or_default()
            },
            move |attachments| Message::AddDraftAttachments(conversation_id, attachments),
        )
    }

    // A channel's files go to its folder in the team's site, a chat's to my OneDrive
    fn file_destination(&self, conversation_id: &str) -> FileDestination {
        let team_id = match &self.page {
            Page::Team(Some(team_id), _) | Page::ChannelInChats(team_id, _) => team_id,
            _ => return FileDestination::for_chat(conversation_id),
        };
        let group_id = self
            .teams
            .iter()
            .find(|team| &team.id == team_id)
            .map(|team| team.team_site_information.group_id.clone())
            .unwrap_or_default();
        FileDestination::Channel {
            group_id,
            channel_id: conversation_id.split(';').next().unwrap_or(conversation_id).to_string(),
        }
    }

    fn current_draft_mut(&mut self) -> Option<&mut Draft> {
        let conversation_id = self.current_conversation_id()?;
        Some(
            self.message_drafts
                .entry(conversation_id)
                .or_insert_with(Draft::new),
        )
    }

    // Slack-style: typing with nothing focused goes to the message box. Only uncaptured key presses
    // reach here, so another input never has focus; overlays are excluded in case theirs lost it.
    fn types_into_message_area(&self) -> bool {
        self.can_post() && !self.is_covered()
    }

    // Something is open on top of the page
    fn is_covered(&self) -> bool {
        self.show_quick_switcher
            || self.search.is_some()
            || self.show_start_chat
            || self.show_add_users
            || self.show_shortcuts_help
            || self.show_settings
            || self.show_message_area_emoji_picker
            || self.show_message_emoji_picker
            || self.show_plus_emoji_picker
            || self.show_more_options
            || self.show_profile
            || self.expanded_image.is_some()
    }

    // Focuses the message box and adds the text at the end of the draft
    fn type_into_message_area(&mut self, text: String) -> Task<Message> {
        if let Some(message_area_content) = self.current_draft_mut() {
            message_area_content.perform(Action::Move(Motion::DocumentEnd));
        }

        Task::batch([
            focus(Id::new("message_area")),
            self.handle_message(Message::MessageAreaEdit(Action::Edit(Edit::Paste(
                Arc::new(text),
            )))),
        ])
    }

    // Grows with the draft, up to half the window
    fn meeting_banner(&self) -> Option<Element<'_, Message>> {
        let now = Utc::now();
        let due = calendar::due_reminders(&self.calendar_events, &self.dismissed_meetings, now);
        let (first, rest) = due.split_first()?;
        Some(c_meeting_banner(&self.theme, first, rest.len(), now))
    }

    fn dismiss_meeting(&mut self, key: String) {
        let now = Utc::now();
        let end = self
            .calendar_events
            .iter()
            .find(|event| calendar::reminder_key(event) == key)
            .and_then(|event| calendar::parse_graph_time(&event.end))
            .unwrap_or(now);
        self.dismissed_meetings.insert(key, end.timestamp());
        let on_disk = get_cache::<DismissedMeetings>(DISMISSED_CACHE_FILE).unwrap_or_default();
        calendar::merge_dismissed(&mut self.dismissed_meetings, on_disk, now);
        save_to_cache(DISMISSED_CACHE_FILE, &self.dismissed_meetings);
    }

    // The tallest the message text grows to; below it the box fits its wrapped text
    fn message_area_height(&self) -> f32 {
        0.6 * self.window_height
    }

    fn post_current_draft(&mut self) -> Task<Message> {
        let Some(conversation_id) = self.current_conversation_id() else {
            return Task::none();
        };
        if !self.can_post() {
            return Task::none();
        }

        let message_area_text = self.current_draft().to_text();

        if message_area_text.text.trim().is_empty() && self.current_draft_attachments().is_empty() {
            return Task::none();
        }

        self.message_drafts.remove(&conversation_id);
        self.send_errors.remove(&conversation_id);
        let attachments = self.draft_attachments.remove(&conversation_id).unwrap_or_default();
        let destination = self.file_destination(&conversation_id);

        let subject_text = if let Page::Team(_, _) | Page::ChannelInChats(_, _) = self.page {
            self.subject_input_value.clone()
        } else {
            None
        };
        self.subject_input_value = None;

        let acess_tokens_arc = self.access_tokens.clone();
        let tenant = self.tenant.clone();

        if !conversation_id.starts_with("draft:") {
            let post = post_message_task(
                message_area_text,
                acess_tokens_arc,
                tenant,
                conversation_id,
                self.me.id.clone(),
                self.me.display_name.clone(),
                subject_text,
                attachments,
                destination,
                &mut self.present_messages,
                &mut self.chat_conversations,
                &mut self.team_conversations,
                &mut self.chats,
            );
            // What I send shows at the bottom, so go there wherever I was reading
            self.new_messages_below = None;
            return Task::batch([post, snap_to_latest()]);
        }

        let Some(current_chat) = self.chats.iter().find(|chat| chat.id == conversation_id) else {
            return Task::none();
        };

        let members: Vec<ThreadMember> = current_chat
            .members
            .iter()
            .map(|member| ThreadMember {
                id: member.mri.clone(),
                role: "Admin".to_string(),
                share_history_time: None,
            })
            .collect();

        // You and the other person (one on one chat)
        let is_one_on_one = current_chat.members.len() == 2;

        let new_thread = Thread {
            members,
            properties: Some(ThreadProperties {
                thread_type: "chat".to_string(),
                fixed_roster: Some(is_one_on_one),
                unique_roster_thread: Some(is_one_on_one),
            }),
        };

        let body = serde_json::to_string(&new_thread).unwrap();

        authed_task(
            acess_tokens_arc,
            "https://ic3.teams.office.com/.default",
            &tenant,
            move |token| async move { start_thread(&token, body).await.map_err(|e| e.to_string()) },
            move |result| match result {
                Ok(thread_link) => {
                    Message::CreatedGroupChat(conversation_id, thread_link, message_area_text, attachments)
                }
                Err(e) => {
                    eprintln!("Failed to create chat: {}", e);
                    Message::MessageSendFailed(
                        conversation_id,
                        String::new(),
                        message_area_text,
                        attachments,
                        format!("Failed to create chat: {}", e),
                    )
                }
            },
        )
    }
}

impl Counter {
    // Tells Teams whether the user is at this Mac, when that changed or the last report is old
    fn report_activity(&mut self) -> Task<Message> {
        let Some(info) = &self.websockets_connection_info else {
            return Task::none();
        };
        let endpoint = info.endpoint.clone();
        let active = device_presence::is_active(self.window_focused);
        if !self.activity_reports.take_due(active, Instant::now()) {
            return Task::none();
        }
        authed_task(
            self.access_tokens.clone(),
            "https://presence.teams.microsoft.com/.default",
            &self.tenant,
            move |token| async move { device_presence::report(&token, &endpoint, active).await },
            Message::ActivityReported,
        )
    }

    // Asks for the presence of the user and everyone in their chats, leaving out those already asked
    // for. Runs when the websocket connects and again when the profile or the chats arrive, since
    // on a first sign-in the websocket can connect before either is known.
    fn subscribe_to_presences(&mut self) -> Task<Message> {
        let Some(ConnectionInfo { endpoint, surl }) = self.websockets_connection_info.clone() else {
            return Task::none();
        };
        let me = (!self.me.id.is_empty()).then(|| format!("8:orgid:{}", self.me.id));
        let members = self.chats.iter().flat_map(|chat| &chat.members).map(|member| member.mri.clone());
        let new: HashSet<String> = members
            .chain(me)
            .filter(|mri| !self.presence_subscriptions.contains(mri))
            .collect();
        if new.is_empty() {
            return Task::none();
        }

        let additions: Vec<_> = new
            .iter()
            .map(|mri| serde_json::json!({ "mri": mri, "source": "ups" }))
            .collect();
        let body = serde_json::json!({
            "trouterUri": format!("{surl}/unifiedPresenceService"),
            "shouldPurgePreviousSubscriptions": false,
            "subscriptionsToAdd": additions,
            "subscriptionsToRemove": [],
        })
        .to_string();
        self.presence_subscriptions.extend(new);

        authed_task(
            self.access_tokens.clone(),
            "https://presence.teams.microsoft.com/.default",
            &self.tenant,
            move |token| async move {
                // Without it there's no presence, but chats still work: no reason to crash
                if let Err(e) = websockets_subscription(&token, &endpoint, &surl, body).await {
                    eprintln!("Failed to subscribe to presence: {}", e);
                }
            },
            Message::DoNothing,
        )
    }

    fn fetch_read_positions(&self, chat_id: String) -> Task<Message> {
        if chat_id.starts_with("draft:") {
            return Task::none();
        }
        authed_task(
            self.access_tokens.clone(),
            "https://ic3.teams.office.com/.default",
            &self.tenant,
            move |token| async move {
                match read_positions(&token, &chat_id).await {
                    Ok(read) => Some((chat_id, read)),
                    Err(e) => {
                        eprintln!("Failed to fetch how far a chat was read: {}", e);
                        None
                    }
                }
            },
            |result| match result {
                Some((chat_id, read)) => Message::GotReadPositions(chat_id, read),
                None => Message::DoNothing(()),
            },
        )
    }

    // While my last message in the open chat isn't seen yet
    fn refresh_read_positions(&self) -> Task<Message> {
        if let Page::Chat(Some(chat_id), _) = &self.page
            && let Some(chat) = self.chats.iter().find(|chat| &chat.id == chat_id)
            && let Some(messages) = self.chat_conversations.get(chat_id)
            && read_receipts::is_waiting(
                chat,
                messages,
                self.read_up_to.get(chat_id).unwrap_or(&HashMap::new()),
                &format!("8:orgid:{}", self.me.id),
            )
        {
            return self.fetch_read_positions(chat_id.clone());
        }
        Task::none()
    }

    fn look_up_outside_names(&mut self) -> Task<Message> {
        // Until the directory loads, everyone would look like an outsider
        if self.users.values().all(outside_names::is_outside) {
            return Task::none();
        }
        let mris = outside_names::missing(&self.chats, &self.users, &self.outside_names_asked);
        if mris.is_empty() {
            return Task::none();
        }
        self.outside_names_asked.extend(mris.iter().cloned());

        authed_task(
            self.access_tokens.clone(),
            "https://api.spaces.skype.com/Authorization.ReadWrite",
            &self.tenant,
            move |token| async move {
                let mut profiles = Vec::new();
                for some in mris.chunks(50) {
                    match fetch_federated(&token, some).await {
                        Ok(found) => profiles.extend(found.into_iter().filter_map(outside_names::profile)),
                        Err(e) => {
                            eprintln!("Failed to look up names outside the organization: {}", e);
                            return (mris, None);
                        }
                    }
                }
                (mris, Some(profiles))
            },
            |(mris, profiles)| Message::GotOutsideNames(mris, profiles),
        )
    }

    fn new() -> (Self, Task<Message>) {
        let file_content =
            fs::read_to_string(utils::get_resource_dir().join("emojis.json")).unwrap();
        let emojis: IndexMap<String, Emoji> = serde_json::from_str(&file_content).unwrap();

        // With CREWS_KEYCHAIN=1, also moves a refresh token found in the cache into the keychain
        let access_tokens = Arc::new(RwLock::new(token_store::store().load_all()));
        let teams = get_cache::<Vec<Team>>("teams.json").unwrap_or(Vec::new());
        let mut chats = get_cache::<Vec<Chat>>("chats.json").unwrap_or(Vec::new());
        let mut user_profiles =
            get_cache::<HashMap<String, Profile>>("users.json").unwrap_or(HashMap::new());
        outside_names::add(
            &mut user_profiles,
            get_cache::<Vec<Profile>>(outside_names::CACHE_FILE).unwrap_or_default(),
        );
        chats.retain(|chat| !org_boundary::has_outside_guests(chat, &user_profiles));
        let profile = get_cache::<Profile>("me.json").unwrap_or(Profile::default());

        // If the user doesn't have a refresh token, prompt them to the login page.
        let has_refresh_token = access_tokens.read().unwrap().get("refresh_token").is_some();
        let tenant = "organizations".to_string();

        let first_chat = chats.get(0).map(|chat| chat.id.clone());
        let settings = Settings::load();
        org_boundary::set_group(&settings.group);
        let notify = settings.notifications;
        let system_dark = settings.appearance != Appearance::System || settings::system_is_dark();
        let zoom = get_cache::<f32>(ZOOM_CACHE_FILE)
            .filter(|zoom| shortcuts::ZOOM_LEVELS.contains(zoom))
            .unwrap_or(1.0);
        let chat_list_width = get_cache::<f32>(CHAT_LIST_WIDTH_CACHE_FILE)
            .map(|width| width.clamp(CHAT_LIST_MIN_WIDTH, CHAT_LIST_MAX_WIDTH))
            .unwrap_or(CHAT_LIST_WIDTH);

        remove_local_previews();

        let counter_self = Self {
            page: if has_refresh_token {
                Page::Chat(first_chat.clone(), ChatBody::Messages)
            } else {
                Page::Login
            },
            present_messages: HashSet::new(),
            editing: HashMap::new(),
            prefetched_at: HashMap::new(),
            theme: style::build_theme(settings.theme(system_dark), settings.accent),
            signing_in: false,
            sign_in_error: None,
            rejected_refresh_token: None,
            tenant: tenant.clone(),
            is_authorized: has_refresh_token,
            session_expired: false,
            message_drafts: HashMap::new(),
            draft_attachments: HashMap::new(),
            empty_attachments: DraftAttachments::default(),
            send_errors: HashMap::new(),
            empty_draft: Draft::new(),
            reply_options: HashMap::new(),
            scrollbar_scroll: 0,
            chat_scroll: None,
            chat_pages: 1,
            scrollbar_percentage_scroll: 1.0,
            new_messages_below: None,
            older_pages: channel_history::OlderPages::default(),
            message_hover: MessageHover::default(),
            chat_list_options: HashMap::new(),
            channel_list_options: HashMap::new(),
            users_typing_timeouts: HashMap::new(),
            settling_navigation: None,
            last_team_channels: HashMap::new(),
            websockets_connection_info: None,
            activity_reports: device_presence::Reports::default(),
            read_up_to: HashMap::new(),
            outside_names_asked: HashSet::new(),
            presence_subscriptions: HashSet::new(),
            user_presences: HashMap::new(),
            add_users_checked: HashMap::new(),
            expanded_image: None,
            should_send_typing: true,
            emoji_map: emojis,
            search_teams_input_value: "".to_string(),
            search_chats_input_value: "".to_string(),
            search_users_input_value: "".to_string(),
            search_emojis_input_value: "".to_string(),
            subject_input_value: None,
            window_width: WINDOW_WIDTH / zoom,
            window_height: WINDOW_HEIGHT / zoom,
            zoom,
            chat_list_width,
            access_tokens: access_tokens.clone(),
            users: user_profiles,
            me: profile,
            teams: teams.clone(),
            chats: chats.clone(),
            activity_expanded_conversations: HashMap::new(),
            team_conversations: HashMap::new(),
            chat_conversations: HashMap::new(),
            all_activities: Vec::new(),
            activities: Vec::new(),
            show_more_options: false,
            context_menu: None,
            right_click: None,
            show_profile: false,
            show_status_menu: false,
            just_opened_overlay: false,
            more_menu_message_id: None,
            is_in_more_options: false,
            is_in_profile: false,
            show_message_area_emoji_picker: false,
            show_formatting: false,
            completion: None,
            completion_selected: 0,
            completion_dismissed: None,
            completion_seen: None,
            completion_generation: 0,
            show_message_emoji_picker: false,
            show_plus_emoji_picker: false,
            emoji_picker_message_id: None,
            is_in_emoji_picker: false,
            is_in_centered_overlay: false,
            show_add_users: false,
            renaming: None,
            show_start_chat: false,
            show_quick_switcher: false,
            quick_switcher_query: String::new(),
            quick_switcher_selected: 0,
            quick_switcher_alias_edit: None,
            search: None,
            search_cache: search::SearchCache::default(),
            search_highlight: None,
            search_scroll_pending: false,
            is_in_alias_input: false,
            aliases: aliases::load(),
            command_held: false,
            show_shortcuts_help: false,
            show_settings: false,
            settings,
            group_domain_input: String::new(),
            group_domain_status: None,
            notification_permission: notifications::Permission::Unknown,
            window_focused: true,
            read_on_focus: None,
            unnotified: Vec::new(),
            system_dark,
            show_shortcut_numbers: false,
            revealing_shortcut_numbers: None,
            back_history: vec![],
            forward_history: vec![],
            moved_in_history: false,
            start_chat_selected: 0,
            last_opened_chat: first_chat.clone(),
            kept_in_chat_list: None,
            calendar_events: Vec::new(),
            calendar_requested_at: Utc::now(),
            chats_refreshed_at: None,
            dismissed_meetings: get_cache::<DismissedMeetings>(DISMISSED_CACHE_FILE)
                .unwrap_or_default(),
        };
        (
            counter_self,
            Task::batch([
                if has_refresh_token {
                    init_tasks(access_tokens, tenant, first_chat)
                } else {
                    Task::none()
                },
                if notify {
                    Task::perform(notifications::request_permission(), Message::NotificationPermission)
                } else {
                    Task::none()
                },
                // The demo has no websocket to bring presences
                #[cfg(feature = "demo")]
                Task::batch([Task::done(Message::GotWSPresences(demo::presences())), demo::shoot::start()]),
            ]),
        )
    }

    fn view(&self) -> Element<Message> {
        let menu = self.context_menu.as_ref().map(|menu| {
            let draft = self.current_draft();
            let has_text = !draft.text().trim().is_empty();
            (menu.at, c_context_menu(&self.theme, menu, has_text, draft.selection().is_some()))
        });
        context_menu_area(self.window_content(), menu, Message::RightClicked, Message::CloseContextMenu)
    }

    fn window_content(&self) -> Element<Message> {
        let message_area_height = self.message_area_height();
        //println!("view called");
        //

        match &self.page {
            Page::Login => iced::widget::column![
                c_top_bar(&self.theme, None, self.zoom),
                login(&self.theme, self.session_expired, self.signing_in, &self.sign_in_error)
            ]
            .into(),
            _ => app(
                c_top_bar(
                    &self.theme,
                    Some((self.can_move_in_history(true), self.can_move_in_history(false))),
                    self.zoom,
                ),
                self.meeting_banner(),
                c_sidebar(
                    &self.theme,
                    &self.teams,
                    &self.page,
                    &self.me,
                    &self.user_presences,
                    &self.show_profile,
                    self.show_status_menu,
                    &(self.window_width, self.window_height),
                    &self.last_team_channels,
                    self.show_shortcut_numbers,
                ),
                match &self.page {
                    Page::Team(current_team_id, current_channel_id) => {
                        let current_team_id = current_team_id.as_ref().unwrap();

                        let mut current_team = self
                            .teams
                            .iter()
                            .find(|team| &team.id == current_team_id)
                            .unwrap()
                            .clone();

                        let current_channel_id = current_channel_id.as_ref().unwrap();

                        let current_channel = current_team
                            .channels
                            .iter()
                            .find(|channel| &channel.id == current_channel_id)
                            .unwrap()
                            .clone();

                        let reply_options = &self.reply_options;

                        let conversation = self.team_conversations.get(current_channel_id);

                        team(
                            &self.theme,
                            &mut current_team,
                            &current_channel,
                            &conversation,
                            self.older_pages.is_loading(current_channel_id),
                            &reply_options,
                            &self.channel_list_options,
                            &self.search_emojis_input_value,
                            &self.emoji_map,
                            &self.users,
                            &self.user_presences,
                            &self.me,
                            &self.message_hover,
                            &self.show_more_options,
                            &self.more_menu_message_id,
                            &self.show_message_emoji_picker,
                            &self.subject_input_value,
                            self.current_draft(),
                            self.shown_draft_attachments(),
                            self.current_send_error(),
                            self.current_edit().is_some(),
                            self.current_completion_list(),
                            self.show_formatting,
                            self.posting_restriction(),
                            &message_area_height,
                            &self.show_message_area_emoji_picker,
                            &self.show_plus_emoji_picker,
                            &self.emoji_picker_message_id,
                            &self.search_highlight,
                            self.new_messages_below_count(),
                            &(self.window_width, self.window_height),
                        )
                    }
                    Page::Chat(current_chat_id, chat_body) => {
                        let current_chat = if let Some(current_chat_id) = &current_chat_id {
                            Some(
                                self.chats
                                    .iter()
                                    .find(|chat| &chat.id == current_chat_id)
                                    .unwrap(),
                            )
                        } else {
                            None
                        };

                        let conversation = if let Some(current_chat_id) = &current_chat_id {
                            self.chat_conversations.get(current_chat_id)
                        } else {
                            None
                        };

                        chat(
                            &self.theme,
                            current_chat,
                            &self.users_typing_timeouts,
                            &self.chats,
                            &self.teams,
                            self.kept_in_chat_list.as_deref(),
                            &conversation,
                            &self.message_hover,
                            &self.chat_list_options,
                            &self.channel_list_options,
                            &self.search_emojis_input_value,
                            &self.emoji_map,
                            &self.users,
                            &self.user_presences,
                            &self.me,
                            self.search_chats_input_value.clone(),
                            self.current_draft(),
                            self.shown_draft_attachments(),
                            self.current_send_error(),
                            self.current_edit().is_some(),
                            self.current_completion_list(),
                            self.show_formatting,
                            &message_area_height,
                            &chat_body,
                            &self.show_more_options,
                            &self.more_menu_message_id,
                            &self.show_message_area_emoji_picker,
                            &self.show_message_emoji_picker,
                            &self.show_plus_emoji_picker,
                            &self.emoji_picker_message_id,
                            &self.search_highlight,
                            self.new_messages_below_count(),
                            self.chat_pages,
                            current_chat_id.as_ref().and_then(|chat_id| self.read_up_to.get(chat_id)),
                            &(self.window_width, self.window_height),
                            self.chat_list_width,
                            self.renaming.as_ref(),
                        )
                    }
                    Page::ChannelInChats(team_id, channel_id) => {
                        let current_team =
                            self.teams.iter().find(|team| &team.id == team_id).unwrap();
                        let current_channel = current_team
                            .channels
                            .iter()
                            .find(|channel| &channel.id == channel_id)
                            .unwrap();

                        let chat_list_panel = c_chat_list_panel(
                            &self.theme,
                            chat_list(&self.chats, &self.teams, self.kept_in_chat_list.as_deref()),
                            Some(channel_id.as_str()),
                            &self.users_typing_timeouts,
                            &self.chat_list_options,
                            &self.channel_list_options,
                            &self.users,
                            &self.user_presences,
                            &self.me,
                            &self.search_chats_input_value,
                            self.chat_list_width,
                        );

                        let channel_body = c_channel_body(
                            &self.theme,
                            current_channel,
                            &self.team_conversations.get(channel_id),
                            self.older_pages.is_loading(channel_id),
                            &self.reply_options,
                            &self.search_emojis_input_value,
                            &self.emoji_map,
                            &self.users,
                            &self.user_presences,
                            &self.me,
                            &self.message_hover,
                            &self.show_more_options,
                            &self.more_menu_message_id,
                            &self.show_message_emoji_picker,
                            &self.subject_input_value,
                            self.current_draft(),
                            self.shown_draft_attachments(),
                            self.current_send_error(),
                            self.current_edit().is_some(),
                            self.current_completion_list(),
                            self.show_formatting,
                            self.posting_restriction(),
                            &message_area_height,
                            &self.show_message_area_emoji_picker,
                            &self.show_plus_emoji_picker,
                            &self.emoji_picker_message_id,
                            &self.search_highlight,
                            self.new_messages_below_count(),
                            &(self.window_width, self.window_height),
                        );

                        channel_in_chats(
                            &self.theme,
                            chat_list_panel,
                            current_team,
                            current_channel,
                            channel_body,
                        )
                    }
                    Page::Activity => activity(
                        &self.theme,
                        &self.activities,
                        &self.activity_expanded_conversations,
                        &self.search_emojis_input_value,
                        &self.emoji_map,
                        &self.users,
                        &self.user_presences,
                        &self.me,
                        &self.message_hover,
                        &self.show_more_options,
                        &self.more_menu_message_id,
                        &self.show_message_emoji_picker,
                        &self.show_plus_emoji_picker,
                        &self.emoji_picker_message_id,
                        &(self.window_width, self.window_height),
                    ),
                    Page::Login => {
                        // Can't happen
                        panic!()
                    }
                },
                if self.show_settings {
                    Some(centered_overlay(
                        c_settings(
                            &self.theme,
                            &self.settings,
                            &self.group_domain_input,
                            self.group_domain_status.as_deref(),
                            self.notification_permission,
                            self.zoom,
                        ),
                        (self.window_width, self.window_height),
                        0.7,
                    ))
                } else if self.show_shortcuts_help {
                    Some(centered_overlay(
                        c_shortcuts_help(&self.theme),
                        (self.window_width, self.window_height),
                        0.7,
                    ))
                } else if let Some(search) = &self.search {
                    Some(top_centered_overlay(
                        c_search_palette(
                            &self.theme,
                            search,
                            self.search_suggestions(),
                            &self.chats,
                            &self.teams,
                            &self.me,
                            &self.users,
                        ),
                        (self.window_width, self.window_height),
                        4.0,
                        0.3,
                    ))
                } else if self.show_quick_switcher {
                    // Opens over the top bar's search, like it expanded into the switcher
                    Some(top_centered_overlay(
                        c_quick_switcher(
                            &self.theme,
                            &self.quick_switcher_query,
                            self.quick_switcher_items(),
                            self.quick_switcher_selected,
                            self.quick_switcher_alias_edit.as_ref(),
                            self.quick_switcher_alias_edit.as_ref().is_some_and(|edit| {
                                aliases::is_taken(&self.aliases, &edit.key, &edit.value)
                            }),
                        ),
                        (self.window_width, self.window_height),
                        4.0,
                        0.3,
                    ))
                } else if let Some(expanded_image) = &self.expanded_image {
                    Some(centered_overlay(
                        c_expanded_image(&expanded_image.0, &expanded_image.1, (self.window_width, self.window_height)),
                        (self.window_width, self.window_height),
                        0.94,
                    ))
                } else if self.show_add_users {
                    match &self.page {
                        Page::Chat(chat_id, _) => {
                            let current_chat = chat_id
                                .as_ref()
                                .map(|current_chat_id| {
                                    self.chats
                                        .iter()
                                        .find(|chat| &chat.id == current_chat_id)
                                        .unwrap()
                                })
                                .unwrap();

                            Some(centered_overlay(
                                c_add_users(
                                    &self.theme,
                                    &current_chat,
                                    &self.users,
                                    &self.me,
                                    &self.add_users_checked,
                                    &self.search_users_input_value,
                                ),
                                (self.window_width, self.window_height),
                                0.7,
                            ))
                        }
                        _ => None,
                    }
                } else if self.show_start_chat {
                    Some(centered_overlay(
                        c_start_chat(
                            &self.theme,
                            self.current_start_chat_results(),
                            &self.search_users_input_value,
                            self.start_chat_selected,
                        ),
                        (self.window_width, self.window_height),
                        0.7,
                    ))
                } else {
                    None
                },
            ),
        }
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        // Bounce the dock icon for incoming messages. Has no effect while the window is focused.
        let attention = match &message {
            Message::GotWSMessage(ws_message)
                if self.is_incoming_message(&ws_message.resource)
                    && self.knows_message_thread(&ws_message.resource) =>
            {
                window::latest().and_then(|id| {
                    window::request_user_attention(id, Some(window::UserAttention::Informational))
                })
            }
            _ => Task::none(),
        };
        if let Message::GotWSMessage(ws_message) = &message
            && self.is_incoming_message(&ws_message.resource)
        {
            self.notify(&ws_message.resource);
        }

        let previous_page = self.page.clone();
        let task = self.handle_message(message);
        let completion = self.follow_completion();

        // Only the open conversation stays with the unread ones
        if self.kept_in_chat_list.is_some()
            && self.current_conversation_id() != self.kept_in_chat_list
        {
            self.kept_in_chat_list = None;
        }

        let moved_in_history = std::mem::take(&mut self.moved_in_history);
        if !moved_in_history && !same_place(&previous_page, &self.page) && previous_page != Page::Login
        {
            self.back_history.push(previous_page);
            if self.back_history.len() > MAX_HISTORY {
                self.back_history.remove(0);
            }
            self.forward_history.clear();
        }

        Task::batch([attention, task, completion])
    }

    // repeat is a key held down, which only moves through places, toggling on it would flicker
    fn run_shortcut(&mut self, shortcut: Shortcut, repeat: bool) -> Task<Message> {
        match shortcut {
            Shortcut::Back => return self.move_in_history(true, repeat),
            Shortcut::Forward => return self.move_in_history(false, repeat),
            Shortcut::PreviousConversation => return self.step_conversation(false, false, repeat),
            Shortcut::NextConversation => return self.step_conversation(true, false, repeat),
            Shortcut::PreviousUnread => return self.step_conversation(false, true, repeat),
            Shortcut::NextUnread => return self.step_conversation(true, true, repeat),
            // Zoom steps on while held, like in a browser
            Shortcut::ZoomIn | Shortcut::ZoomOut => {}
            _ if repeat => return Task::none(),
            _ => {}
        }

        match shortcut {
            Shortcut::QuickSwitcher => {
                self.show_quick_switcher = !self.show_quick_switcher;
                self.show_shortcuts_help = false;
                self.show_settings = false;
                self.search = None;
                self.quick_switcher_query.clear();
                self.quick_switcher_selected = 0;
                self.quick_switcher_alias_edit = None;

                if self.show_quick_switcher {
                    // Picks up aliases set in another instance
                    self.aliases = aliases::load();
                    Task::batch([
                        focus(Id::new("quick_switcher_input")),
                        snap_to(Id::new("quick_switcher_list"), RelativeOffset::START),
                    ])
                } else {
                    Task::none()
                }
            }
            Shortcut::NewChat => {
                // The start chat overlay only shows on a chat
                let open_chat = match &self.page {
                    Page::Chat(Some(_), _) => Task::none(),
                    _ => match self
                        .last_opened_chat
                        .clone()
                        .or_else(|| self.chats.first().map(|chat| chat.id.clone()))
                    {
                        Some(chat_id) => self.navigate(NavTarget::Chat(chat_id)),
                        None => return Task::none(),
                    },
                };

                let toggle = self.handle_message(Message::ToggleNewChatMenu);
                // Only an overlay opened by a click has to ignore that click's release
                self.just_opened_overlay = false;

                Task::batch([open_chat, toggle])
            }
            Shortcut::Activity => self.navigate(NavTarget::Activity),
            Shortcut::ToggleMembers => match &self.page {
                Page::Chat(Some(_), _) => self.handle_message(Message::ToggleShowChatMembers),
                _ => Task::none(),
            },
            Shortcut::Search | Shortcut::SearchEverywhere => {
                self.show_quick_switcher = false;
                self.show_shortcuts_help = false;
                self.show_settings = false;
                if self.search.take().is_some() {
                    return Task::none();
                }

                let scope = self
                    .current_conversation_id()
                    .filter(|_| shortcut == Shortcut::Search)
                    .and_then(|id| search::scope_chip(&id, &self.chats, &self.teams, &self.me, &self.users));
                self.search = Some(SearchState::new(scope));
                // Picks up aliases set in another instance, the in: suggestions match them
                self.aliases = aliases::load();
                Task::batch([focus(Id::new("search_input")), self.search_changed()])
            }
            Shortcut::ShortcutsHelp => {
                self.show_shortcuts_help = !self.show_shortcuts_help;
                self.show_settings = false;
                self.show_quick_switcher = false;
                self.search = None;
                Task::none()
            }
            Shortcut::Settings => {
                let toggle = self.handle_message(Message::ToggleSettings);
                // Only an overlay opened by a click has to ignore that click's release
                self.just_opened_overlay = false;
                toggle
            }
            Shortcut::EditAlias => self.toggle_alias_edit(),
            Shortcut::ZoomIn => self.step_zoom(true),
            Shortcut::ZoomOut => self.step_zoom(false),
            Shortcut::Chats => Task::batch([
                self.handle_message(Message::PrefetchCurrentChat),
                self.handle_message(Message::OpenCurrentChat),
            ]),
            Shortcut::Team(index) => match self.teams.get(index) {
                Some(team) => {
                    let channel_id = team_channel(&self.last_team_channels, team);
                    self.navigate(NavTarget::Channel(team.id.clone(), channel_id))
                }
                None => Task::none(),
            },
            Shortcut::Back
            | Shortcut::Forward
            | Shortcut::PreviousConversation
            | Shortcut::NextConversation
            | Shortcut::PreviousUnread
            | Shortcut::NextUnread => Task::none(),
        }
    }

    // A held key only shows each place it passes, without fetching it or marking it read, and
    // loads the one it stops on once no key repeat has come for a moment. That keeps a held
    // Option+Down from sending two requests per key repeat and marking every skipped chat read.
    fn navigate_by_key(&mut self, target: NavTarget, repeat: bool) -> Task<Message> {
        if let Some(handle) = self.settling_navigation.take() {
            handle.abort();
        }

        let Some(page) = target_page(&target).filter(|_| repeat) else {
            return self.navigate(target);
        };
        if let Page::Chat(Some(chat_id), _) = &page {
            self.last_opened_chat = Some(chat_id.clone());
        }
        self.page = page;

        let (task, handle) = Task::perform(
            async {
                sleep(Duration::from_millis(300)).await;
            },
            move |_| Message::SettleNavigation(target.clone()),
        )
        .abortable();
        self.settling_navigation = Some(handle);
        task
    }

    // Numbers Chats and the teams in the sidebar while Cmd is held on its own, after a moment so they
    // don't flash on every Cmd shortcut
    fn track_shortcut_numbers(&mut self, modifiers: Modifiers) -> Task<Message> {
        if modifiers != Modifiers::COMMAND {
            self.hide_shortcut_numbers();
            return Task::none();
        }
        if self.show_shortcut_numbers || self.revealing_shortcut_numbers.is_some() {
            return Task::none();
        }

        let (task, handle) = Task::perform(
            async {
                sleep(Duration::from_millis(400)).await;
            },
            |_| Message::RevealShortcutNumbers,
        )
        .abortable();
        self.revealing_shortcut_numbers = Some(handle);
        task
    }

    fn hide_shortcut_numbers(&mut self) {
        if let Some(handle) = self.revealing_shortcut_numbers.take() {
            handle.abort();
        }
        self.show_shortcut_numbers = false;
    }

    fn settings_changed(&mut self) -> Task<Message> {
        self.settings.save();
        self.apply_theme();
        self.check_system_appearance()
    }

    // Chats and teams outside the organization were dropped when they loaded, so load them again
    fn group_changed(&mut self) -> Task<Message> {
        org_boundary::set_group(&self.settings.group);
        Task::batch([
            self.settings_changed(),
            user_details_task(self.access_tokens.clone(), &self.tenant),
        ])
    }

    fn apply_theme(&mut self) {
        self.theme = style::build_theme(self.settings.theme(self.system_dark), self.settings.accent);
    }

    fn check_system_appearance(&self) -> Task<Message> {
        if self.settings.appearance != Appearance::System {
            return Task::none();
        }
        Task::perform(
            async { tokio::task::spawn_blocking(settings::system_is_dark).await.unwrap_or(true) },
            Message::SystemAppearance,
        )
    }

    fn step_zoom(&mut self, zoom_in: bool) -> Task<Message> {
        let next = if zoom_in {
            shortcuts::ZOOM_LEVELS.iter().find(|level| **level > self.zoom)
        } else {
            shortcuts::ZOOM_LEVELS.iter().rev().find(|level| **level < self.zoom)
        };

        match next {
            Some(zoom) => self.set_zoom(*zoom),
            None => Task::none(),
        }
    }

    fn set_zoom(&mut self, zoom: f32) -> Task<Message> {
        // The window keeps its size but iced sends no Resized, so convert it to the new units
        self.window_width *= self.zoom / zoom;
        self.window_height *= self.zoom / zoom;
        self.zoom = zoom;
        save_to_cache(ZOOM_CACHE_FILE, &self.zoom);
        Task::none()
    }

    // Moving the mouse down a list hovers every row, only fetch each one once in a while.
    // Short enough that opening a chat still shows what the websocket didn't deliver.
    fn should_prefetch(&mut self, id: &str) -> bool {
        let now = Instant::now();
        if self
            .prefetched_at
            .get(id)
            .is_some_and(|at| now.duration_since(*at) < PREFETCH_FRESH)
        {
            return false;
        }
        self.prefetched_at
            .retain(|_, at| now.duration_since(*at) < PREFETCH_FRESH);
        self.prefetched_at.insert(id.to_string(), now);
        true
    }

    // The 20 most recently active threads of a channel, merged into what is loaded
    fn fetch_first_page(&self, team_id: String, channel_id: String) -> Task<Message> {
        let channel_id_clone = channel_id.clone();
        authed_task(
            self.access_tokens.clone(),
            "https://chatsvcagg.teams.microsoft.com/.default",
            &self.tenant,
            move |token| async move {
                team_conversations(&token, &team_id, &channel_id, None)
                    .await
                    .map_err(|e| eprintln!("Failed to prefetch channel: {}", e))
                    .ok()
            },
            move |result| match result {
                Some(result) => Message::GotConversations(channel_id_clone, result),
                None => Message::DoNothing(()),
            },
        )
    }

    // Does what hovering and then clicking the place in its list does
    fn navigate(&mut self, target: NavTarget) -> Task<Message> {
        self.search_highlight = None;
        self.search_scroll_pending = false;
        match target {
            NavTarget::Chat(chat_id) => {
                let prefetch = self.handle_message(Message::PrefetchChat(chat_id.clone()));
                self.chat_list_options.remove(&chat_id);

                Task::batch([prefetch, self.handle_message(Message::OpenChat(chat_id))])
            }
            NavTarget::Channel(team_id, channel_id) => {
                let prefetch = self.handle_message(Message::PrefetchTeam(
                    team_id.clone(),
                    channel_id.clone(),
                ));
                self.channel_list_options.remove(&channel_id);

                Task::batch([
                    prefetch,
                    self.handle_message(Message::OpenTeam(team_id, channel_id)),
                ])
            }
            NavTarget::ChannelInChats(team_id, channel_id) => {
                let prefetch = self.handle_message(Message::PrefetchTeam(
                    team_id.clone(),
                    channel_id.clone(),
                ));
                self.chat_list_options.remove(&channel_id);

                Task::batch([
                    prefetch,
                    self.handle_message(Message::OpenChannelInChats(team_id, channel_id)),
                ])
            }
            NavTarget::Person(user_id) => self.handle_message(Message::StartChat(vec![user_id])),
            NavTarget::Activity => self.handle_message(Message::OpenActivity),
        }
    }

    // Moves through the channels of the open team, or the Chats list otherwise. The unread variant
    // always goes through the Chats list, which has the unread channels of every team.
    fn step_conversation(&mut self, forward: bool, unread_only: bool, repeat: bool) -> Task<Message> {
        if let Page::Team(Some(team_id), channel_id) = &self.page
            && !unread_only
        {
            let Some(team) = self.teams.iter().find(|team| &team.id == team_id) else {
                return Task::none();
            };

            let current = channel_id
                .as_ref()
                .and_then(|id| team.channels.iter().position(|channel| &channel.id == id));

            return match step_index(current, team.channels.len(), forward, |_| true) {
                Some(index) => {
                    let target = NavTarget::Channel(team.id.clone(), team.channels[index].id.clone());
                    self.navigate_by_key(target, repeat)
                }
                None => Task::none(),
            };
        }

        let current_id = match &self.page {
            Page::Chat(Some(id), _) | Page::ChannelInChats(_, id) => Some(id.as_str()),
            _ => None,
        };

        let list = chat_list(&self.chats, &self.teams, self.kept_in_chat_list.as_deref());
        let entries: Vec<_> = list.entries().collect();
        let current = current_id.and_then(|id| entries.iter().position(|entry| entry.id() == id));

        match step_index(current, entries.len(), forward, |index| {
            !unread_only || entries[index].is_unread()
        }) {
            Some(index) => {
                let target = entries[index].target();
                self.navigate_by_key(target, repeat)
            }
            None => Task::none(),
        }
    }

    fn move_in_history(&mut self, back: bool, repeat: bool) -> Task<Message> {
        loop {
            let page = if back {
                self.back_history.pop()
            } else {
                self.forward_history.pop()
            };
            let Some(page) = page else {
                return Task::none();
            };

            // Skip places that are gone, like a draft chat that has since been created
            let Some(target) = self.page_target(&page) else {
                continue;
            };
            if same_place(&page, &self.page) {
                continue;
            }

            let current = self.page.clone();
            if back {
                self.forward_history.push(current);
            } else {
                self.back_history.push(current);
            }

            self.moved_in_history = true;
            return self.navigate_by_key(target, repeat);
        }
    }

    // Whether back or forward leads anywhere, by the same rules as move_in_history
    fn can_move_in_history(&self, back: bool) -> bool {
        let history = if back { &self.back_history } else { &self.forward_history };
        history.iter().rev().any(|page| !same_place(page, &self.page) && self.page_target(page).is_some())
    }

    fn page_target(&self, page: &Page) -> Option<NavTarget> {
        match page {
            Page::Chat(Some(chat_id), _) if self.chats.iter().any(|chat| &chat.id == chat_id) => {
                Some(NavTarget::Chat(chat_id.clone()))
            }
            Page::Team(Some(team_id), Some(channel_id))
                if self.teams.iter().any(|team| {
                    &team.id == team_id
                        && team.channels.iter().any(|channel| &channel.id == channel_id)
                }) =>
            {
                Some(NavTarget::Channel(team_id.clone(), channel_id.clone()))
            }
            Page::ChannelInChats(team_id, channel_id)
                if self.teams.iter().any(|team| {
                    &team.id == team_id
                        && team.channels.iter().any(|channel| &channel.id == channel_id)
                }) =>
            {
                Some(NavTarget::ChannelInChats(team_id.clone(), channel_id.clone()))
            }
            Page::Activity => Some(NavTarget::Activity),
            _ => None,
        }
    }

    fn quick_switcher_items(&self) -> Vec<components::quick_switcher::SwitcherItem> {
        switcher_items(
            &self.quick_switcher_query,
            &chat_list(&self.chats, &self.teams, self.kept_in_chat_list.as_deref()),
            self.current_conversation_id().as_deref(),
            &self.teams,
            &self.users,
            &self.me,
            &self.aliases,
        )
    }

    // Cmd+E in the quick switcher, again cancels it
    fn toggle_alias_edit(&mut self) -> Task<Message> {
        if !self.show_quick_switcher {
            return Task::none();
        }
        self.is_in_alias_input = false;
        if self.quick_switcher_alias_edit.take().is_some() {
            return focus(Id::new("quick_switcher_input"));
        }

        let Some(item) = self.quick_switcher_items().into_iter().nth(self.quick_switcher_selected)
        else {
            return Task::none();
        };
        self.quick_switcher_alias_edit = Some(AliasEdit {
            key: item.alias_key,
            value: item.alias.unwrap_or_default(),
        });
        focus(Id::new("quick_switcher_alias_input"))
    }

    fn emoji_picker_open(&self) -> bool {
        self.show_message_area_emoji_picker || self.show_message_emoji_picker || self.show_plus_emoji_picker
    }

    // A picker opens with an empty search that has focus, so typing filters right away
    fn focus_emoji_search(&mut self) -> Task<Message> {
        self.search_emojis_input_value = String::new();
        emoji_usage::reload();
        focus(Id::new("search_emojis_input"))
    }

    // The draft's picker took focus from it, so it gets it back
    fn close_emoji_picker(&mut self) -> Task<Message> {
        let from_draft = self.show_message_area_emoji_picker;
        self.show_message_area_emoji_picker = false;
        self.show_message_emoji_picker = false;
        self.show_plus_emoji_picker = false;
        self.is_in_emoji_picker = false;
        self.emoji_picker_message_id = None;
        if from_draft { focus(Id::new("message_area")) } else { Task::none() }
    }

    // Escape leaves the alias being edited before it closes the switcher
    fn cancel_alias_edit(&mut self) -> bool {
        self.is_in_alias_input = false;
        if self.show_quick_switcher && self.quick_switcher_alias_edit.take().is_some() {
            return true;
        }
        false
    }

    // Keeps the selection in view, roughly: the rows are all the same height
    fn scroll_quick_switcher(&self) -> Task<Message> {
        let count = self.quick_switcher_items().len();
        let y = if count > 1 {
            self.quick_switcher_selected as f32 / (count - 1) as f32
        } else {
            0.0
        };

        snap_to(Id::new("quick_switcher_list"), RelativeOffset { x: 0.0, y })
    }

    // The chats, channels or people to pick while "in:" or "from:" is typed. A name nothing
    // matches is left as typed text.
    fn search_suggestions(&self) -> Option<(search::ChipKind, Vec<search::Suggestion>)> {
        let state = self.search.as_ref()?;
        let (kind, _, partial) = search::pending_chip(&state.text)?;
        let suggestions = search::suggestions(
            kind,
            partial,
            &chat_list(&self.chats, &self.teams, self.kept_in_chat_list.as_deref()),
            &self.teams,
            &self.users,
            &self.me,
            &self.aliases,
        );
        (!suggestions.is_empty() || partial.trim().is_empty()).then_some((kind, suggestions))
    }

    fn search_list_len(&self) -> usize {
        match self.search_suggestions() {
            Some((_, suggestions)) => suggestions.len(),
            None => self.search.as_ref().map_or(0, |state| state.hits.len()),
        }
    }

    // Where an opened conversation starts: at the search hit it was opened for, else the newest
    fn snap_to_open(&self) -> Task<Message> {
        if self.search_scroll_pending {
            search::scroll_to_hit()
        } else {
            snap_to_latest()
        }
    }

    // After the text or the chips change: answers from the cache at once, otherwise asks once
    // typing stops
    fn search_changed(&mut self) -> Task<Message> {
        let suggesting = self.search_suggestions().is_some();
        let Some(state) = &mut self.search else {
            return Task::none();
        };
        state.generation += 1;
        state.selected = 0;
        if let Some(handle) = state.debounce.take() {
            handle.abort();
        }
        let snap = snap_to(Id::new("search_list"), RelativeOffset::START);
        if suggesting {
            return snap;
        }

        let Some(kql) = state.query(suggesting) else {
            if let Some(handle) = state.request.take() {
                handle.abort();
            }
            state.clear_hits();
            return snap;
        };
        if let Some(page) = self.search_cache.cached(&kql, 0) {
            if let Some(handle) = state.request.take() {
                handle.abort();
            }
            state.show_page(kql, 0, page);
            return snap;
        }

        // Waits out a pause Teams asked for, instead of asking and being told again
        let wait = search::DEBOUNCE.max(self.search_cache.wait().unwrap_or_default());
        let generation = state.generation;
        let (debounce, handle) =
            Task::perform(sleep(wait), move |_| Message::SearchSettled(generation)).abortable();
        state.debounce = Some(handle.abort_on_drop()); // Closing the palette drops it
        Task::batch([snap, debounce])
    }

    // One page of hits, the request before it is dropped
    fn search_request(&mut self, kql: String, offset: usize) -> Task<Message> {
        let tokens = self.access_tokens.clone();
        let Some(state) = &mut self.search else {
            return Task::none();
        };
        if let Some(handle) = state.request.take() {
            handle.abort();
        }
        state.loading = true;
        let generation = state.generation;
        let query = kql.clone();

        let (task, handle) = authenticated_task(
            tokens,
            api::SEARCH_SCOPE,
            &self.tenant,
            move |token| async move {
                substrate_search(&token, &query, offset, search::PAGE_SIZE)
                    .await
                    .map_err(|e| match e.downcast_ref::<api::Throttled>() {
                        Some(throttled) => search::SearchFailure::Throttled(throttled.0),
                        None => search::SearchFailure::Other(e.to_string()),
                    })
            },
            move |result| match result {
                Ok(page) => Message::SearchResults(generation, kql, offset, page),
                Err(AuthError::TokenExpired(_)) => Message::AuthExpired,
                Err(AuthError::Other(e)) => {
                    Message::SearchResults(generation, kql, offset, Err(search::SearchFailure::Other(e)))
                }
            },
        )
        .abortable();
        state.request = Some(handle.abort_on_drop());
        task
    }

    // The next page, once the list is scrolled or arrowed near its end
    fn search_more(&mut self) -> Task<Message> {
        let Some(state) = &mut self.search else {
            return Task::none();
        };
        if state.loading || !state.more || self.search_cache.wait().is_some() {
            return Task::none();
        }
        let Some(kql) = state.kql.clone() else {
            return Task::none();
        };
        let offset = state.hits.len();
        if let Some(page) = self.search_cache.cached(&kql, offset) {
            state.show_page(kql, offset, page);
            return Task::none();
        }
        self.search_request(kql, offset)
    }

    fn scroll_search(&mut self) -> Task<Message> {
        let count = self.search_list_len();
        let Some(state) = &mut self.search else {
            return Task::none();
        };
        state.keyboard_scrolled = true;
        let selected = state.selected;
        let y = if count > 1 {
            selected as f32 / (count - 1) as f32
        } else {
            0.0
        };
        let more = if selected + 3 >= count && self.search_suggestions().is_none() {
            self.search_more()
        } else {
            Task::none()
        };
        Task::batch([snap_to(Id::new("search_list"), RelativeOffset { x: 0.0, y }), more])
    }

    fn knows_thread(&self, thread_id: &str) -> bool {
        self.chats.iter().any(|chat| chat.id == thread_id)
            || self
                .teams
                .iter()
                .flat_map(|team| &team.channels)
                .any(|channel| channel.id == thread_id)
    }

    fn knows_message_thread(&self, message: &api::Message) -> bool {
        message
            .conversation_link
            .as_deref()
            .and_then(|link| {
                link.strip_prefix("https://notifications.skype.net/v1/users/ME/conversations/")
            })
            .and_then(|thread| thread.split(';').next())
            .is_some_and(|thread_id| self.knows_thread(thread_id))
    }

    // Guests only show as such in the directory, which loads apart from the chats
    fn drop_chats_with_outside_guests(&mut self) {
        let users = &self.users;
        self.chats.retain(|chat| !org_boundary::has_outside_guests(chat, users));
        self.activities = self.known_activities();
    }

    fn includes_outside_guest(&self, user_ids: &[String]) -> bool {
        user_ids
            .iter()
            .filter_map(|id| self.users.get(id))
            .any(org_boundary::is_outside_guest)
    }

    fn known_activities(&self) -> Vec<api::Message> {
        self.all_activities
            .iter()
            .filter(|message| {
                message
                    .properties
                    .as_ref()
                    .and_then(|properties| properties.activity.as_ref())
                    .is_some_and(|activity| self.knows_thread(&activity.source_thread_id))
            })
            .cloned()
            .collect()
    }

    // Shows a banner for an incoming message, or keeps it until the chat list knows its thread
    fn notify(&mut self, message: &api::Message) {
        if !self.settings.notifications
            || self.notification_permission != notifications::Permission::Allowed
        {
            return;
        }
        // A chat started while the app runs, which the chat list is fetched again for. Kept only
        // while that fetch starts or is under way, so a banner never shows late.
        if !self.knows_message_thread(message) {
            let fetching = self.chats_refreshed_at.is_none_or(|refreshed_at| {
                refreshed_at.elapsed() >= CHAT_LIST_REFRESH_GAP
                    || refreshed_at.elapsed() < Duration::from_secs(10)
            });
            if fetching && self.unnotified.len() < 20 {
                self.unnotified.push(message.clone());
            }
            return;
        }
        let open = self.current_conversation_id();
        let context = notifications::Context {
            me_id: &self.me.id,
            chats: &self.chats,
            teams: &self.teams,
            users: &self.users,
            looking_at: open.as_deref().filter(|_| self.window_focused),
            show_preview: self.settings.notification_previews,
        };
        if let Some(notice) = notifications::notice_for(message, &context) {
            notifications::post(&notice);
        }
    }

    fn is_incoming_message(&self, message: &api::Message) -> bool {
        let is_chat_message = MessageKind::of(message).is_user_message();
        let is_from_me = message.from.as_deref() == Some(&format!("8:orgid:{}", self.me.id));
        // Edits, deletes and reactions arrive as updates of the original message.
        let is_update = message.properties.as_ref().is_some_and(|properties| {
            properties.edittime != 0
                || properties.deletetime != 0
                || properties
                    .emotions
                    .as_ref()
                    .is_some_and(|emotions| !emotions.is_empty())
        });

        is_chat_message && !is_from_me && !is_update
    }

    fn handle_message(&mut self, message: Message) -> Task<Message> {
        match message {
            // Authorization
            Message::SignIn => {
                self.signing_in = true;
                self.sign_in_error = None;
                Task::perform(login_helper::sign_in(), Message::SignInFinished)
            }
            Message::SignInFinished(result) => {
                self.signing_in = false;
                match result {
                    Ok(()) => return self.update(Message::CheckLoginCache),
                    Err(SignInFailure::Cancelled) => {}
                    Err(SignInFailure::Failed(error)) => self.sign_in_error = Some(error),
                }
                Task::none()
            }
            // Picks up a refresh token saved by the sign-in window, another instance or crews-login
            Message::CheckLoginCache => {
                if self.page != Page::Login {
                    return Task::none();
                }
                let cached = token_store::store()
                    .load_refresh_token()
                    .filter(|token| Some(token) != self.rejected_refresh_token.as_ref());
                match cached {
                    Some(refresh_token) => self.update(Message::Authorized(refresh_token)),
                    None => Task::none(),
                }
            }
            Message::Authorized(refresh_token) => {
                if self.page != Page::Login {
                    return Task::none();
                }
                self.page = Page::Chat(None, ChatBody::Messages);
                self.sign_in_error = None;
                self.rejected_refresh_token = None;

                self.access_tokens
                    .write()
                    .unwrap()
                    .insert("refresh_token".to_string(), refresh_token);
                self.is_authorized = true;
                self.session_expired = false;
                self.calendar_requested_at = Utc::now();
                init_tasks(self.access_tokens.clone(), self.tenant.clone(), None)
            }
            Message::AuthExpired => {
                if self.page == Page::Login {
                    return Task::none();
                }
                eprintln!("Authentication expired. Redirecting to login.");
                // The cache stays: auth already dropped the failed token from it, and another
                // instance may have stored a fresh one there meanwhile
                let mut tokens = self.access_tokens.write().unwrap();
                self.rejected_refresh_token = tokens.remove("refresh_token");
                tokens.clear();
                drop(tokens);
                self.is_authorized = false;
                self.session_expired = true;
                self.page = Page::Login;
                self.update(Message::CheckLoginCache)
            }

            // App actions
            Message::EventOccurred(event) => {
                // A Cmd shortcut pressed before the shortcut numbers showed keeps them hidden
                if let Event::Keyboard(keyboard::Event::KeyPressed { .. }) = event
                    && let Some(handle) = self.revealing_shortcut_numbers.take()
                {
                    handle.abort();
                }

                match event {
                    Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => {
                        self.command_held = modifiers.command();
                        return self.track_shortcut_numbers(modifiers);
                    }
                    // Cmd may be let go while the window is away, without a ModifiersChanged
                    Event::Window(window::Event::Unfocused) => {
                        self.window_focused = false;
                        self.command_held = false;
                        self.hide_shortcut_numbers();
                    }
                    Event::Window(window::Event::Resized(size)) => {
                        self.window_width = size.width;
                        self.window_height = size.height;
                    }
                    // The mouse's side buttons, like in a browser
                    Event::Mouse(mouse::Event::ButtonPressed(
                        button @ (mouse::Button::Back | mouse::Button::Forward),
                    )) => {
                        let back = button == mouse::Button::Back;
                        if back && self.expanded_image.is_some() {
                            self.expanded_image = None;
                        } else if self.page != Page::Login && !self.is_covered() {
                            return self.move_in_history(back, false);
                        }
                    }
                    Event::Mouse(mouse::Event::ButtonReleased(_button)) => {
                        // Before the switcher closes on a click outside it
                        let save_alias =
                            if self.quick_switcher_alias_edit.is_some() && !self.is_in_alias_input {
                                self.handle_message(Message::QuickSwitcherAliasSubmit)
                            } else {
                                Task::none()
                            };

                        // On its own, as this click may also open something
                        if let Some(renaming) = &mut self.renaming {
                            if renaming.just_opened {
                                renaming.just_opened = false;
                            } else if !renaming.is_hovered {
                                self.renaming = None;
                            }
                        }

                        if self.just_opened_overlay {
                            self.just_opened_overlay = false;
                        } else {
                            if self.show_profile && !self.is_in_profile {
                                self.show_profile = false;
                            }

                            if self.show_more_options && !self.is_in_more_options {
                                self.show_more_options = false;
                                self.more_menu_message_id = None;
                            }

                            if self.show_message_area_emoji_picker && !self.is_in_emoji_picker {
                                self.show_message_area_emoji_picker = false;
                            }

                            if self.show_message_emoji_picker && !self.is_in_emoji_picker {
                                self.show_message_emoji_picker = false;
                                self.emoji_picker_message_id = None;
                            }

                            if self.show_plus_emoji_picker && !self.is_in_emoji_picker {
                                self.show_plus_emoji_picker = false;
                                self.emoji_picker_message_id = None;
                            }

                            if let Some(_) = self.expanded_image
                                && !self.is_in_centered_overlay
                            {
                                self.expanded_image = None;
                            }

                            if self.show_add_users && !self.is_in_centered_overlay {
                                self.show_add_users = false;
                            }

                            if self.show_start_chat && !self.is_in_centered_overlay {
                                self.show_start_chat = false;
                            }

                            if self.show_quick_switcher && !self.is_in_centered_overlay {
                                self.show_quick_switcher = false;
                            }

                            if self.search.is_some() && !self.is_in_centered_overlay {
                                self.search = None;
                            }

                            if self.show_shortcuts_help && !self.is_in_centered_overlay {
                                self.show_shortcuts_help = false;
                            }

                            if self.show_settings && !self.is_in_centered_overlay {
                                self.show_settings = false;
                            }
                        }
                        return save_alias;
                    }
                    Event::Keyboard(keyboard::Event::KeyPressed {
                        key,
                        physical_key,
                        modifiers,
                        repeat,
                        ..
                    }) if self.page != Page::Login
                        && shortcuts::global_shortcut(&key, physical_key, modifiers).is_some() =>
                    {
                        if let Some(shortcut) = shortcuts::global_shortcut(&key, physical_key, modifiers)
                        {
                            return self.run_shortcut(shortcut, repeat);
                        }
                    }
                    Event::Keyboard(keyboard::Event::KeyPressed {
                        text: Some(text),
                        modifiers,
                        ..
                    }) if !modifiers.command()
                        && !modifiers.control()
                        && !text.chars().any(char::is_control)
                        && self.types_into_message_area() =>
                    {
                        return self.type_into_message_area(text.to_string());
                    }
                    Event::Keyboard(keyboard::Event::KeyPressed {
                        key: Key::Character(char),
                        modifiers,
                        ..
                    }) if char == "v"
                        && modifiers.command()
                        && !modifiers.shift()
                        && self.types_into_message_area() =>
                    {
                        // Pastes at the end of the draft, like typing with nothing focused does
                        if let Some(message_area_content) = self.current_draft_mut() {
                            message_area_content.perform(Action::Move(Motion::DocumentEnd));
                        }
                        return Task::batch([
                            focus(Id::new("message_area")),
                            Task::done(Message::Paste),
                        ]);
                    }
                    // Up with nothing focused edits my last message, as it does in the empty box
                    Event::Keyboard(keyboard::Event::KeyPressed {
                        key: Key::Named(Named::ArrowUp),
                        modifiers,
                        ..
                    }) if modifiers.is_empty()
                        && self.types_into_message_area()
                        && self.current_edit().is_none()
                        && self.current_draft().to_text().text.trim().is_empty()
                        && self.current_draft_attachments().is_empty() =>
                    {
                        return self.start_edit(None).unwrap_or_else(Task::none);
                    }
                    Event::Keyboard(keyboard::Event::KeyPressed {
                        key,
                        modified_key: _,
                        physical_key: _,
                        location: _,
                        modifiers,
                        text: _,
                        repeat: _,
                    }) => match key {
                        // The input submits on Enter itself, this covers it having lost focus
                        Key::Named(Named::Enter) if self.search.is_some() => {
                            return self.handle_message(Message::SearchSubmit);
                        }
                        Key::Named(Named::Tab) if self.search_suggestions().is_some() => {
                            return self.handle_message(Message::SearchSubmit);
                        }
                        Key::Named(Named::ArrowDown) if self.search.is_some() => {
                            let last = self.search_list_len().saturating_sub(1);
                            if let Some(state) = &mut self.search {
                                state.selected = (state.selected + 1).min(last);
                            }
                            return self.scroll_search();
                        }
                        Key::Named(Named::ArrowUp) if self.search.is_some() => {
                            if let Some(state) = &mut self.search {
                                state.selected = state.selected.saturating_sub(1);
                            }
                            return self.scroll_search();
                        }
                        Key::Named(Named::Enter) if self.show_quick_switcher => {
                            return self.handle_message(if self.quick_switcher_alias_edit.is_some() {
                                Message::QuickSwitcherAliasSubmit
                            } else {
                                Message::QuickSwitcherSubmit
                            });
                        }
                        Key::Named(Named::ArrowDown | Named::ArrowUp)
                            if self.quick_switcher_alias_edit.is_some() => {}
                        Key::Named(Named::ArrowDown) if self.show_quick_switcher => {
                            let last = self.quick_switcher_items().len().saturating_sub(1);
                            self.quick_switcher_selected = (self.quick_switcher_selected + 1).min(last);
                            return self.scroll_quick_switcher();
                        }
                        Key::Named(Named::ArrowUp) if self.show_quick_switcher => {
                            self.quick_switcher_selected = self.quick_switcher_selected.saturating_sub(1);
                            return self.scroll_quick_switcher();
                        }
                        Key::Named(Named::Enter) => {
                            if self.show_start_chat
                                && let Some(result) = self
                                    .current_start_chat_results()
                                    .into_iter()
                                    .nth(self.start_chat_selected)
                            {
                                return self.update(Message::StartChatOpen(result.target));
                            }
                        }
                        Key::Named(Named::Escape) => {
                            if self.renaming.is_some() {
                                self.renaming = None;
                            } else if self.show_settings {
                                self.show_settings = false;
                            } else if self.show_shortcuts_help {
                                self.show_shortcuts_help = false;
                            } else if self.cancel_alias_edit() {
                                return focus(Id::new("quick_switcher_input"));
                            } else if self.search.is_some() {
                                self.search = None;
                            } else if self.show_quick_switcher {
                                self.show_quick_switcher = false;
                            } else if self.emoji_picker_open() {
                                // Closed on the release, the only Escape that arrives while its search has focus
                            } else if self.show_more_options {
                                self.show_more_options = false;
                                self.is_in_more_options = false;
                                self.more_menu_message_id = None;
                            } else if let Some(_) = self.expanded_image {
                                self.expanded_image = None;
                            } else if self.show_add_users {
                                self.show_add_users = false;
                            } else if self.show_start_chat {
                                self.show_start_chat = false;
                            }
                        }
                        Key::Named(Named::ArrowDown) if self.show_start_chat => {
                            let count = self.current_start_chat_results().len();
                            if count > 0 {
                                self.start_chat_selected = (self.start_chat_selected + 1) % count; // Wrap around
                                return self.snap_to_start_chat_selected(count);
                            }
                        }
                        Key::Named(Named::ArrowUp) if self.show_start_chat => {
                            let count = self.current_start_chat_results().len();
                            if count > 0 {
                                self.start_chat_selected = (self.start_chat_selected + count - 1) % count;
                                return self.snap_to_start_chat_selected(count);
                            }
                        }

                        Key::Character(char) => {
                            if (char == "c" || char == "x") && modifiers.command() {
                                return selectable_text::selected(|selected_text| {
                                    Message::CopySelected(selected_text)
                                });
                            }
                        }
                        _ => {}
                    },
                    Event::Keyboard(keyboard::Event::KeyReleased {
                        key,
                        modified_key: _,
                        physical_key: _,
                        location: _,
                        modifiers: _,
                    }) => match key {
                        // For some reason when pressing escape while focusing an input doesn't cause a KeyPressed event.
                        Key::Named(Named::Escape) => {
                            if self.renaming.take().is_some() {
                                return focus(Id::new("message_area"));
                            } else if self.cancel_alias_edit() {
                                return focus(Id::new("quick_switcher_input"));
                            } else if self.search.is_some() {
                                self.search = None;
                            } else if self.show_quick_switcher {
                                self.show_quick_switcher = false;
                            } else if self.emoji_picker_open() {
                                return self.close_emoji_picker();
                            } else if self.show_add_users {
                                self.show_add_users = false;
                            } else if self.show_start_chat {
                                self.show_start_chat = false;
                            }
                        }
                        _ => {}
                    },
                    _ => {}
                }

                Task::none()
            }

            // UI interactions
            Message::MessageAreaEnter => {
                self.refresh_stale_completion();
                if self.current_completion().is_some() {
                    self.handle_message(Message::CompletionAccept(None))
                } else if self.current_edit().is_some() {
                    self.save_edit()
                } else {
                    self.post_current_draft()
                }
            }
            Message::MessageAreaArrow(step) => {
                if self.current_completion().is_some() {
                    return self.handle_message(Message::CompletionMove(step));
                }
                // Up in an empty box edits my last message
                if step < 0
                    && self.current_edit().is_none()
                    && self.current_draft().to_text().text.trim().is_empty()
                    && self.current_draft_attachments().is_empty()
                    && let Some(task) = self.start_edit(None)
                {
                    return task;
                }
                if let Some(draft) = self.current_draft_mut() {
                    draft.perform(Action::Move(if step < 0 { Motion::Up } else { Motion::Down }));
                }
                Task::none()
            }
            Message::CompletionMove(step) => {
                if let Some((_, items)) = self.current_completion() {
                    let selected = self.completion_selected.min(items.len() - 1) as isize;
                    self.completion_selected = (selected + step).rem_euclid(items.len() as isize) as usize;
                }
                Task::none()
            }
            Message::CompletionAccept(index) => {
                // A click picks what's on screen; Enter and Tab pick for what's typed
                if index.is_none() {
                    self.refresh_stale_completion();
                }
                let Some((query, items)) = self.current_completion() else {
                    return Task::none();
                };
                let index = index.unwrap_or(self.completion_selected).min(items.len() - 1);
                let accept = items[index].accept.clone();
                if let Some(glyph) = &items[index].glyph {
                    emoji_usage::record(glyph);
                }
                self.completion_selected = 0;
                let Some(draft) = self.current_draft_mut() else {
                    return Task::none();
                };
                draft.select(query.range);
                match accept {
                    completion::Accept::Text(text) => {
                        draft.perform(Action::Edit(Edit::Paste(Arc::new(text))));
                    }
                    completion::Accept::Mention { name, mri } => draft.insert_mention(&name, &mri),
                }
                focus(Id::new("message_area"))
            }
            Message::CompletionDismiss => {
                if let Some((query, _)) = self.current_completion() {
                    self.completion_dismissed = Some(query.range.start);
                    self.completion = None;
                }
                Task::none()
            }
            Message::Undo | Message::Redo => {
                if let Some(draft) = self.current_draft_mut() {
                    if matches!(message, Message::Undo) {
                        draft.undo();
                    } else {
                        draft.redo();
                    }
                }
                Task::none()
            }
            Message::ToggleFormatting => {
                self.show_formatting = !self.show_formatting;
                if !self.show_formatting {
                    self.show_message_area_emoji_picker = false;
                }
                focus(Id::new("message_area"))
            }
            Message::RefreshCompletion(generation) => {
                if generation == self.completion_generation {
                    self.refresh_completion();
                }
                Task::none()
            }
            Message::MessageAreaEdit(action) => {
                let is_edit = action.is_edit();

                let Some(message_area_content) = self.current_draft_mut() else {
                    return Task::none();
                };

                match action {
                    // Plain Enter sends (see message_area_key_binding), so this is Shift+Enter: continue lists
                    // A code block keeps its lines as typed
                    Action::Edit(Edit::Enter) if message_area_content.in_code_block() => {
                        message_area_content.perform(action);
                    }
                    Action::Edit(Edit::Enter) => {
                        let message_area_text = message_area_content.text();
                        let cursor_line_index = message_area_content.cursor().position.line;

                        if let Some(current_line) = message_area_text.lines().nth(cursor_line_index) {
                            if current_line.starts_with("- ") && current_line != "- " {
                                message_area_content.perform(action);
                                content_send(message_area_content, "- ");
                            } else if current_line == "- " {
                                // Low-key a hotfix but it works
                                message_area_content.perform(Action::SelectLine);
                                message_area_content.perform(Action::Edit(Edit::Backspace));
                            } else if NUMBERED_ITEM.is_match(current_line) {
                                message_area_content.perform(action);
                                if let Some((number, _)) = current_line.split_once('.') {
                                    if let Ok(number) = number.parse::<u64>() {
                                        content_send(
                                            message_area_content,
                                            &format!("{}. ", number + 1),
                                        );
                                    }
                                }
                            } else if EMPTY_NUMBERED_ITEM.is_match(current_line) {
                                message_area_content.perform(Action::SelectLine);
                                message_area_content.perform(Action::Edit(Edit::Backspace));
                            } else {
                                message_area_content.perform(action);
                            }
                        } else {
                            message_area_content.perform(action);
                        }
                    }
                    _ => message_area_content.perform(action),
                }

                // Only typing counts, not cursor moves or selections
                if !is_edit || !self.should_send_typing {
                    return Task::none();
                }

                let Page::Chat(Some(conversation_id), _) = &self.page else {
                    return Task::none();
                };
                let conversation_id = conversation_id.clone();

                if conversation_id.starts_with("draft:") {
                    return Task::none();
                }

                self.should_send_typing = false;

                let acess_tokens_arc = self.access_tokens.clone();
                let tenant = self.tenant.clone();

                Task::batch(vec![
                    authed_task(
                        acess_tokens_arc,
                        "https://ic3.teams.office.com/.default",
                        &tenant,
                        move |token| async move {
                            let body = "{\"content\":\"\",\"contenttype\":\"Application/Message\",\"messagetype\":\"Control/Typing\"}";
                            // A missed typing indicator doesn't matter
                            let _ = send_message(&token, &conversation_id, body.to_string()).await;
                        },
                        Message::DoNothing,
                    ),
                    Task::perform(
                        async {
                            sleep(Duration::from_secs(4)).await;
                        },
                        Message::AllowPostIsTyping,
                    ),
                ])
            }
            Message::MessageAreaAction(action) => {
                let Some(content) = self.current_draft_mut() else {
                    return Task::none();
                };

                let selection = content.selection();

                match action {
                    MessageAreaAction::Bold => content.toggle(SpanKind::Bold),
                    MessageAreaAction::Italic => content.toggle(SpanKind::Italic),
                    MessageAreaAction::Underline => content.toggle(SpanKind::Underline),
                    MessageAreaAction::Striketrough => content.toggle(SpanKind::Strikethrough),
                    MessageAreaAction::Code => content.toggle(SpanKind::InlineCode),
                    MessageAreaAction::CodeBlock => {
                        // Started with nothing selected, a block takes a line of its own
                        let line = content.cursor().position.line;
                        if selection.is_none()
                            && !content.in_code_block()
                            && content.text().split('\n').nth(line).is_some_and(|line| !line.is_empty())
                        {
                            content.perform(Action::Move(Motion::End));
                            content_send(content, "\n");
                        }
                        content.toggle(SpanKind::CodeBlock);
                    }
                    MessageAreaAction::Blockquote => {
                        // An empty editor still holds a newline
                        if !content.text().trim().is_empty() {
                            content_send(content, "\n\n");
                        }

                        content_send(content, "> ");
                    }
                    MessageAreaAction::Link => content_link(content, selection, "["),
                    MessageAreaAction::Image => content_link(content, selection, "!["),
                    MessageAreaAction::List => {
                        if let Some(selection) = selection {
                            let mut lines = selection.lines().peekable();

                            while let Some(line) = lines.next() {
                                content_send(content, &format!("- {}", line));
                                if lines.peek().is_some() {
                                    content_send(content, "\n");
                                }
                            }
                        } else {
                            content_send(content, "- ");
                        }
                    }
                    MessageAreaAction::Cut | MessageAreaAction::Copy => {
                        let Some(selection) = selection else {
                            return focus(Id::new("message_area"));
                        };
                        if matches!(action, MessageAreaAction::Cut) {
                            content.perform(Action::Edit(Edit::Delete));
                        }
                        return Task::batch([clipboard::write(selection), focus(Id::new("message_area"))]);
                    }
                    MessageAreaAction::Paste => {
                        return Task::batch([self.handle_message(Message::Paste), focus(Id::new("message_area"))]);
                    }
                    MessageAreaAction::SelectAll => content.perform(Action::SelectAll),
                    // Opens the @ list at the cursor, after a space if a word is right before it
                    MessageAreaAction::Mention => {
                        let text = content.text();
                        let cursor = content.cursor_offset();
                        let after_word = text[..cursor].chars().next_back().is_some_and(|char| !char.is_whitespace());
                        content_send(content, if after_word { " @" } else { "@" });
                    }
                    MessageAreaAction::OrderedList => {
                        if let Some(selection) = selection {
                            let mut lines = selection.lines().enumerate().peekable();

                            while let Some((index, line)) = lines.next() {
                                content_send(content, &format!("{}. {}", index + 1, line));

                                if lines.peek().is_some() {
                                    content_send(content, "\n");
                                }
                            }
                        } else {
                            content_send(content, "1. ");
                        }
                    }
                }

                // A toolbar click takes the focus, typing goes on in the message box
                focus(Id::new("message_area"))
            }
            Message::EditMessage(message_id) => {
                if self.show_more_options && self.is_in_more_options {
                    self.show_more_options = false;
                    self.is_in_more_options = false;
                    self.more_menu_message_id = None;
                }
                self.start_edit(Some(&message_id)).unwrap_or_else(Task::none)
            }
            Message::CancelEdit => {
                if let Some(conversation_id) = self.current_conversation_id() {
                    self.end_edit(&conversation_id);
                }
                Task::none()
            }
            Message::MessageChangeFailed(conversation_id, original, edited, error) => {
                eprintln!("Failed to change a message: {}", error);
                self.send_errors.insert(conversation_id.clone(), change_error_text(&error, edited.is_some()));
                let Some(original) = original else {
                    return Task::none();
                };
                let message_id = original.id.clone().unwrap_or_default();
                if let Some(message) = self.conversation_message_mut(&conversation_id, &message_id) {
                    *message = original;
                }
                // The edit goes back in the box to try again, unless the box is busy with something else
                let open = self.current_conversation_id().as_deref() == Some(conversation_id.as_str());
                if let Some(edited) = edited
                    && open
                    && self.current_edit().is_none()
                    && self.current_draft().to_text().text.trim().is_empty()
                    && let Some(task) = self.start_edit(Some(&message_id))
                {
                    self.send_errors.insert(conversation_id.clone(), change_error_text(&error, true));
                    if let Some(draft) = self.current_draft_mut() {
                        *draft = Draft::from(edited);
                        draft.perform(Action::Move(Motion::DocumentEnd));
                    }
                    return task;
                }
                Task::none()
            }
            Message::DismissSendError => {
                if let Some(conversation_id) = self.current_conversation_id() {
                    self.send_errors.remove(&conversation_id);
                }
                Task::none()
            }
            Message::MessageSendFailed(conversation_id, client_message_id, text, attachments, error) => {
                self.send_errors.insert(conversation_id.clone(), send_error_text(&error));
                // Refused by the channel's or chat's settings, which changed since they were fetched:
                // fetch them again so the message box goes away
                let refetch = if error.contains("AclCheckFailed") {
                    user_details_task(self.access_tokens.clone(), &self.tenant)
                } else {
                    Task::none()
                };
                // Take back the copy shown while sending, and return the text and attachments to the
                // draft so they aren't lost. Files already uploaded keep their entry and aren't uploaded again.
                if !attachments.is_empty() {
                    self.draft_attachments
                        .entry(conversation_id.clone())
                        .or_default()
                        .prepend(attachments);
                }

                if let Some(conversation) = self.chat_conversations.get_mut(&conversation_id) {
                    conversation.retain(|message| {
                        message.client_message_id.as_deref() != Some(client_message_id.as_str())
                    });
                }

                if let Some(conversation) = self.team_conversations.get_mut(&conversation_id) {
                    conversation.reply_chains.retain(|chain| {
                        !chain.messages.iter().any(|message| {
                            message.client_message_id.as_deref() == Some(client_message_id.as_str())
                        })
                    });
                }

                self.present_messages.remove(&client_message_id);

                let draft = self
                    .message_drafts
                    .entry(conversation_id)
                    .or_insert_with(Draft::new);
                *draft = Draft::from(text.followed_by(draft.to_text()));
                // Typing goes on after the restored text, not in front of it
                draft.perform(Action::Move(Motion::DocumentEnd));

                refetch
            }
            Message::AllowPostIsTyping(()) => {
                self.should_send_typing = true;
                Task::none()
            }
            Message::LinkClicked(url) => {
                if !utils::is_openable_link(&url) {
                    eprintln!("Refusing to open link : {}", url);
                    return Task::none();
                }
                if let Some(app_url) = utils::teams_app_link(&url) {
                    // Fall back to the browser when the Teams app isn't installed
                    if utils::open_with_os(&app_url).is_ok() {
                        return Task::none();
                    }
                }
                if !webbrowser::open(url.as_str()).is_ok() {
                    eprintln!("Failed to open link : {}", url);
                }

                Task::none()
            }
            Message::OpenTeam(team_id, channel_id) => {
                let access_tokens_arc = self.access_tokens.clone();
                let tenant = self.tenant.clone();

                if let Some(channel) = self
                    .teams
                    .iter_mut()
                    .find(|team| team.id == team_id)
                    .and_then(|team| team.channels.iter_mut().find(|channel| channel.id == channel_id))
                {
                    channel.is_message_read = Some(true);
                }

                self.last_team_channels.insert(team_id.clone(), channel_id.clone());
                self.page = Page::Team(Some(team_id), Some(channel_id.clone()));

                Task::batch(vec![
                    self.snap_to_open(),
                    mark_read_task(access_tokens_arc, &tenant, channel_id),
                ])
            }
            Message::OpenChannelInChats(team_id, channel_id) => {
                let access_tokens_arc = self.access_tokens.clone();
                let tenant = self.tenant.clone();

                if let Some(channel) = self
                    .teams
                    .iter_mut()
                    .find(|team| team.id == team_id)
                    .and_then(|team| team.channels.iter_mut().find(|channel| channel.id == channel_id))
                {
                    channel.is_message_read = Some(true);
                }

                // Read channels aren't in the list, so this one stays while it is open
                self.kept_in_chat_list = Some(channel_id.clone());
                self.page = Page::ChannelInChats(team_id, channel_id.clone());

                Task::batch(vec![
                    self.snap_to_open(),
                    mark_read_task(access_tokens_arc, &tenant, channel_id),
                ])
            }
            Message::OpenChat(thread_id) => {
                let access_tokens_arc = self.access_tokens.clone();
                let tenant = self.tenant.clone();

                if self
                    .chats
                    .iter()
                    .any(|chat| chat.id == thread_id && chat.is_read == Some(false))
                {
                    self.kept_in_chat_list = Some(thread_id.clone());
                }

                self.page = Page::Chat(Some(thread_id.clone()), ChatBody::Messages);
                self.last_opened_chat = Some(thread_id.clone());
                self.chat_pages = 1;
                self.chat_scroll = None;

                self.add_users_checked.clear();
                self.search_users_input_value = "".to_string();

                if !thread_id.starts_with("draft:") {
                    return Task::batch(vec![
                        self.snap_to_open(),
                        authed_task(
                            access_tokens_arc,
                            "https://ic3.teams.office.com/.default",
                            &tenant,
                            move |token| async move {
                                let time = get_epoch_ms();
                                let body = format!(
                                    "{{\"consumptionhorizon\":\"{};{};{}\"}}",
                                    time, time, time
                                );
                                // A failed read receipt shouldn't take anything down
                                if let Err(e) = consumption_horizon(&token, &thread_id, body).await {
                                    eprintln!("Failed to mark chat as read: {}", e);
                                }
                                thread_id
                            },
                            Message::ReadChat,
                        ),
                    ]);
                } else {
                    return snap_to_latest();
                };
            }
            Message::OpenCurrentChat => {
                let access_tokens_arc = self.access_tokens.clone();
                let tenant = self.tenant.clone();

                self.page = Page::Chat(self.last_opened_chat.clone(), ChatBody::Messages);
                self.chat_pages = 1;
                self.chat_scroll = None;

                self.add_users_checked.clear();

                if let Some(chat_id) = self.last_opened_chat.clone() {
                    if !chat_id.starts_with("draft:") {
                        return Task::batch(vec![
                            snap_to_latest(),
                            authed_task(
                                access_tokens_arc,
                                "https://ic3.teams.office.com/.default",
                                &tenant,
                                move |token| async move {
                                    let time = get_epoch_ms();
                                    let body = format!(
                                        "{{\"consumptionhorizon\":\"{};{};{}\"}}",
                                        time, time, time
                                    );
                                    // A failed read receipt shouldn't take anything down
                                    if let Err(e) = consumption_horizon(&token, &chat_id, body).await {
                                        eprintln!("Failed to mark chat as read: {}", e);
                                    }
                                    chat_id
                                },
                                Message::ReadChat,
                            ),
                        ]);
                    } else {
                        return snap_to_latest();
                    };
                }
                Task::none()
            }
            Message::ReadChat(thread_id) => {
                if let Some(chat) = self.chats.iter_mut().find(|chat| chat.id == thread_id) {
                    chat.is_read = Some(true);
                }
                Task::none()
            }
            Message::ToggleReplyOptions(conversation_id) => {
                let reply_options = &mut self.reply_options;
                let option = reply_options.entry(conversation_id).or_insert(false);
                *option = !*option;

                Task::none()
            }
            Message::ShowChatMessageOptions(message_id) => {
                self.message_hover.enter(message_id);
                Task::none()
            }
            Message::StopShowChatMessageOptions(message_id) => {
                self.message_hover.leave(&message_id);
                Task::none()
            }
            Message::EnterMessageBar(message_id) => {
                self.message_hover.enter_bar(message_id);
                Task::none()
            }
            Message::ExpandImage(identifier, image_type) => {
                self.just_opened_overlay = true;
                self.expanded_image = Some((identifier, image_type));
                Task::none()
            }
            Message::StopExpandImage => {
                self.expanded_image = None;
                // The picture is gone from under the mouse without an exit event
                self.is_in_centered_overlay = false;
                Task::none()
            }
            Message::SearchTeamsContentChanged(content) => {
                self.search_teams_input_value = content;
                Task::none()
            }
            Message::SearchChatsContentChanged(content) => {
                self.search_chats_input_value = content;
                Task::none()
            }
            Message::SearchUsersContentChanged(content) => {
                self.start_chat_selected = 0;
                self.search_users_input_value = content;
                Task::none()
            }
            Message::SearchEmojisContentChanged(content) => {
                self.search_emojis_input_value = content;
                Task::none()
            }
            Message::SubjectInputContentChanged(content) => {
                self.subject_input_value = Some(content);
                Task::none()
            }
            Message::ToggleNewChatMenu => {
                self.just_opened_overlay = true;
                self.show_start_chat = !self.show_start_chat;
                self.search_users_input_value = String::new();
                self.start_chat_selected = 0;
                focus(Id::new("search_users_input"))
            }
            Message::Reply(reply) => {
                if self.show_more_options && self.is_in_more_options {
                    self.show_more_options = false;
                    self.is_in_more_options = false;
                    self.more_menu_message_id = None;
                }

                if !self.can_post() {
                    return Task::none();
                }
                let Some(conversation_id) = self.current_conversation_id() else {
                    return Task::none();
                };
                self.draft_attachments.entry(conversation_id).or_default().reply = Some(reply);

                focus(Id::new("message_area"))
            }
            Message::OpenPersonChat(user_id) => {
                if user_id == self.me.id {
                    return Task::none();
                }
                // Opens what is loaded without asking Teams again, only a chat never loaded is fetched
                match self.one_on_one_with(&user_id) {
                    Some(chat_id) if self.current_conversation_id().as_ref() == Some(&chat_id) => {
                        Task::none()
                    }
                    Some(chat_id)
                        if chat_id.starts_with("draft:")
                            || self.chat_conversations.contains_key(&chat_id) =>
                    {
                        self.handle_message(Message::OpenChat(chat_id))
                    }
                    Some(chat_id) => self.navigate(NavTarget::Chat(chat_id)),
                    None => self.handle_message(Message::StartChat(vec![user_id])),
                }
            }
            Message::RemoveDraftReply => {
                if let Some(conversation_id) = self.current_conversation_id() {
                    if let Some(attachments) = self.draft_attachments.get_mut(&conversation_id) {
                        attachments.reply = None;
                    }
                }
                focus(Id::new("message_area"))
            }
            Message::CopyText(text) => {
                if self.show_more_options && self.is_in_more_options {
                    self.show_more_options = false;
                    self.is_in_more_options = false;
                    self.more_menu_message_id = None;
                }
                clipboard::write(text)
            }
            Message::Delete(conversation_id, message_id) => {
                // Probably impossible
                let Some(message_id) = message_id else {
                    return Task::none();
                };

                let access_tokens_arc = self.access_tokens.clone();
                let tenant = self.tenant.clone();

                if self.show_more_options && self.is_in_more_options {
                    self.show_more_options = false;
                    self.is_in_more_options = false;
                    self.more_menu_message_id = None;
                }

                authed_task(
                    access_tokens_arc,
                    "https://ic3.teams.office.com/.default",
                    &tenant,
                    move |token| async move {
                        delete_message(&token, &conversation_id, &message_id)
                            .await
                            .map(|_| ())
                            .map_err(|e| (conversation_id, e.to_string()))
                    },
                    |result| match result {
                        Ok(()) => Message::DoNothing(()),
                        Err((conversation_id, e)) => Message::MessageChangeFailed(conversation_id, None, None, e),
                    },
                )
            }
            Message::Restore(conversation_id, message_id) => {
                // Probably impossible
                let Some(message_id) = message_id else {
                    return Task::none();
                };

                let access_tokens_arc = self.access_tokens.clone();
                let tenant = self.tenant.clone();

                if self.show_more_options && self.is_in_more_options {
                    self.show_more_options = false;
                    self.is_in_more_options = false;
                    self.more_menu_message_id = None;
                }

                authed_task(
                    access_tokens_arc,
                    "https://ic3.teams.office.com/.default",
                    &tenant,
                    move |token| async move {
                        message_property(
                            &token,
                            Method::DELETE,
                            "deletetime",
                            &conversation_id,
                            &message_id,
                            "{\"deletetime\":null}".to_string(),
                        )
                        .await
                        .unwrap_or_else(|e| eprintln!("Failed to restore a message: {}", e));
                    },
                    Message::DoNothing,
                )
            }
            Message::EmojiPickerScrollTo(y) => scroll_to(
                Id::new("emoji_column"),
                AbsoluteOffset { x: None, y: Some(y) },
            ),
            Message::CopySelected(selection) => {
                let selection_string = selected_text(selection);

                // Nothing selected in the messages (e.g. Cmd+C in the text box): leave the clipboard alone
                if selection_string.is_empty() {
                    return Task::none();
                }

                clipboard::write(selection_string)
            }
            Message::RightClicked(at) => {
                self.context_menu = None;
                self.right_click = Some((at, None));
                Task::none()
            }
            Message::LinkRightClicked(url) => {
                if let Some((_, link)) = &mut self.right_click {
                    *link = Some(url);
                }
                Task::none()
            }
            Message::MessageRightClicked(message, can_reply) => {
                let can_edit = self.can_post()
                    && Editable::of(&message, &self.me.id).is_some()
                    && self.current_conversation_id().is_some_and(|conversation_id| {
                        self.conversation_messages(&conversation_id).any(|other| other.id == message.id)
                    });
                let target = Target::Message { message, can_reply, can_edit };
                selectable_text::selected(|selected| selected)
                    .map(move |selected| Message::OpenContextMenu(target.clone(), selected))
            }
            Message::MessageAreaRightClicked => {
                self.handle_message(Message::OpenContextMenu(Target::MessageArea, Vec::new()))
            }
            Message::OpenContextMenu(target, selected) => {
                if let Some((at, link)) = self.right_click.take() {
                    self.context_menu = Some(ContextMenu { at, target, link, selected: selected_text(selected) });
                }
                Task::none()
            }
            Message::ContextMenuPicked(message) => {
                self.context_menu = None;
                self.handle_message(*message)
            }
            Message::CloseContextMenu => {
                self.context_menu = None;
                Task::none()
            }
            Message::AddSubject => {
                self.subject_input_value = Some(String::new());
                Task::none()
            }
            Message::RemoveSubject => {
                self.subject_input_value = None;
                Task::none()
            }
            Message::ToggleShowMoreOptions(message_id) => {
                // We need to hide the other overlays.
                if self.show_profile {
                    self.show_profile = false;
                    self.is_in_profile = false;
                }

                if self.show_message_emoji_picker {
                    self.show_message_emoji_picker = false;
                    self.is_in_emoji_picker = false;
                    self.emoji_picker_message_id = None;
                }

                if self.show_plus_emoji_picker {
                    self.show_plus_emoji_picker = false;
                    self.is_in_emoji_picker = false;
                    self.emoji_picker_message_id = None;
                }

                if self.show_message_area_emoji_picker {
                    self.show_message_area_emoji_picker = false;
                    self.is_in_emoji_picker = false;
                }

                self.just_opened_overlay = true;
                self.show_more_options = !self.show_more_options;
                if self.show_more_options {
                    self.more_menu_message_id = Some(message_id);
                } else {
                    self.more_menu_message_id = None;
                }
                Task::none()
            }
            Message::EnterMoreOptions => {
                self.is_in_more_options = true;
                Task::none()
            }
            Message::ExitMoreOptions => {
                self.is_in_more_options = false;
                Task::none()
            }
            Message::ToggleSettings => {
                self.show_settings = !self.show_settings;
                self.show_shortcuts_help = false;
                self.show_quick_switcher = false;
                self.show_profile = false;
                self.search = None;
                self.just_opened_overlay = self.show_settings;
                // Picks up a change made in System Settings
                if self.show_settings && self.settings.notifications {
                    Task::perform(notifications::request_permission(), Message::NotificationPermission)
                } else {
                    Task::none()
                }
            }
            Message::SetAppearance(appearance) => {
                self.settings.appearance = appearance;
                self.settings_changed()
            }
            Message::PickTheme(theme) => {
                self.settings.pick_theme(theme);
                self.settings_changed()
            }
            Message::SetAccent(accent) => {
                self.settings.accent = accent;
                self.settings_changed()
            }
            Message::SetNotifications(on) => {
                self.settings.notifications = on;
                let saved = self.settings_changed();
                if on {
                    Task::batch([
                        saved,
                        Task::perform(notifications::request_permission(), Message::NotificationPermission),
                    ])
                } else {
                    saved
                }
            }
            Message::SetNotificationPreviews(on) => {
                self.settings.notification_previews = on;
                self.settings_changed()
            }
            Message::GroupDomainInput(input) => {
                self.group_domain_input = input;
                self.group_domain_status = None;
                Task::none()
            }
            Message::AddGroupDomain => {
                let domain = self.group_domain_input.trim().trim_start_matches('@').to_lowercase();
                if domain.is_empty() || self.settings.group.iter().any(|group| group.domain == domain) {
                    self.group_domain_input.clear();
                    return Task::none();
                }
                self.group_domain_status = Some(format!("Looking up {domain}…"));
                Task::perform(
                    {
                        let domain = domain.clone();
                        async move { org_boundary::tenant_of_domain(&domain).await }
                    },
                    move |tenant| Message::GotGroupDomain(domain.clone(), tenant),
                )
            }
            Message::GotGroupDomain(domain, tenant) => match tenant {
                Ok(tenant) => {
                    if self.group_domain_input.trim().trim_start_matches('@').eq_ignore_ascii_case(&domain) {
                        self.group_domain_input.clear();
                    }
                    self.group_domain_status = None;
                    if !self.settings.group.iter().any(|group| group.domain == domain) {
                        self.settings.group.push(settings::GroupDomain { domain, tenant });
                    }
                    self.group_changed()
                }
                Err(error) => {
                    self.group_domain_status = Some(error);
                    Task::none()
                }
            },
            Message::RemoveGroupDomain(domain) => {
                self.settings.group.retain(|group| group.domain != domain);
                self.group_changed()
            }
            Message::NotificationPermission(permission) => {
                self.notification_permission = permission;
                Task::none()
            }
            Message::NotificationClicked(thread_id) => {
                if self.chats.iter().any(|chat| chat.id == thread_id) {
                    return self.navigate(NavTarget::Chat(thread_id));
                }
                let team_id = self
                    .teams
                    .iter()
                    .find(|team| team.channels.iter().any(|channel| channel.id == thread_id))
                    .map(|team| team.id.clone());
                match team_id {
                    Some(team_id) => self.navigate(NavTarget::Channel(team_id, thread_id)),
                    None => Task::none(),
                }
            }
            Message::OpenNotificationSettings => {
                notifications::open_system_settings();
                Task::none()
            }
            Message::CheckSystemAppearance => self.check_system_appearance(),
            Message::SystemAppearance(dark) => {
                if dark != self.system_dark {
                    self.system_dark = dark;
                    self.apply_theme();
                }
                Task::none()
            }
            Message::WindowFocused => {
                self.window_focused = true;
                // What came in while I was away is read now that I see it
                let read = match self.read_on_focus.take() {
                    Some(thread_id) if self.current_conversation_id().as_ref() == Some(&thread_id) => {
                        mark_read_task(self.access_tokens.clone(), &self.tenant, thread_id)
                    }
                    _ => Task::none(),
                };
                // Picks up a change made in another instance
                let settings = Settings::load();
                let mut refetch = Task::none();
                if settings != self.settings {
                    if settings.group != self.settings.group {
                        org_boundary::set_group(&settings.group);
                        refetch = user_details_task(self.access_tokens.clone(), &self.tenant);
                    }
                    self.settings = settings;
                    self.apply_theme();
                }
                Task::batch([read, refetch, self.refresh_read_positions(), self.check_system_appearance()])
            }
            Message::ToggleShowProfile => {
                // We need to hide the other overlays.
                if self.show_more_options {
                    self.show_more_options = false;
                    self.is_in_more_options = false;
                    self.more_menu_message_id = None;
                }

                if self.show_message_emoji_picker {
                    self.show_message_emoji_picker = false;
                    self.is_in_emoji_picker = false;
                    self.emoji_picker_message_id = None;
                }

                if self.show_plus_emoji_picker {
                    self.show_plus_emoji_picker = false;
                    self.is_in_emoji_picker = false;
                    self.emoji_picker_message_id = None;
                }

                if self.show_message_area_emoji_picker {
                    self.show_message_area_emoji_picker = false;
                    self.is_in_emoji_picker = false;
                }

                self.just_opened_overlay = true;
                self.show_profile = !self.show_profile;
                self.show_status_menu = false;

                Task::none()
            }
            Message::ToggleStatusMenu => {
                self.show_status_menu = !self.show_status_menu;
                Task::none()
            }
            Message::SetStatus(choice) => {
                self.show_status_menu = false;
                self.show_profile = false;
                authed_task(
                    self.access_tokens.clone(),
                    "https://presence.teams.microsoft.com/.default",
                    &self.tenant,
                    move |token| async move { api::set_status(&token, choice).await },
                    move |result| Message::StatusSet(choice, result),
                )
            }
            Message::ActivityReported(result) => {
                if let Err(e) = result {
                    eprintln!("Failed to report activity: {}", e);
                    // Tried again on the next tick
                    self.activity_reports.reset();
                }
                Task::none()
            }
            Message::StatusSet(_, Err(e)) => {
                eprintln!("Failed to set the status: {}", e);
                Task::none()
            }
            Message::StatusSet(choice, Ok(())) => {
                // Shown once Teams has taken it. The websocket then sends the status Teams settled
                // on, which is also what a reset shows
                if let Some(availability) = choice.availability() {
                    let mri = format!("8:orgid:{}", self.me.id);
                    let presence = self.user_presences.entry(mri.clone()).or_insert_with(|| Presence {
                        mri,
                        ..Default::default()
                    });
                    presence.presence.availability = Some(availability.to_string());
                    presence.presence.activity = Some(availability.to_string());
                }
                Task::none()
            }
            Message::EnterProfile => {
                self.is_in_profile = true;
                Task::none()
            }
            Message::ExitProfile => {
                self.is_in_profile = false;
                Task::none()
            }
            Message::SetStartChatSelected(index) => {
                self.start_chat_selected = index;
                Task::none()
            }
            Message::StartChatOpen(target) => {
                self.show_start_chat = false;
                self.is_in_centered_overlay = false;

                match target {
                    StartChatTarget::Chat(chat_id) => self.update(Message::OpenChat(chat_id)),
                    StartChatTarget::User(user_id) => {
                        self.update(Message::StartChat(vec![user_id]))
                    }
                    StartChatTarget::Channel(team_id, channel_id) => {
                        // The sidebar fetches a channel on hover, which didn't happen here
                        let prefetch =
                            self.update(Message::PrefetchTeam(team_id.clone(), channel_id.clone()));
                        self.channel_list_options.remove(&channel_id);
                        let open = self.update(Message::OpenTeam(team_id, channel_id));
                        Task::batch(vec![prefetch, open])
                    }
                }
            }
            Message::GotActivities(activities) => {
                self.all_activities = activities;
                let activities = self.known_activities();
                let mut tasks = vec![];

                // If not read, fetch the conversation of the activity and add it to activity_expanded_conversations with GotExpandedActivity
                for activity_message in &activities {
                    if activity_message
                        .properties
                        .clone()
                        .unwrap()
                        .is_read
                        .unwrap_or(false)
                    {
                        continue;
                    }

                    let message_activity_id = activity_message.id.clone().unwrap().to_string();

                    if let Some(activity) = activity_message.properties.clone().unwrap().activity {
                        let access_tokens_arc = self.access_tokens.clone();
                        let tenant = self.tenant.clone();
                        tasks.push(authed_task(
                            access_tokens_arc,
                            "https://ic3.teams.office.com/.default",
                            &tenant,
                            move |token| async move {
                                let conversation = conversations(
                                    &token,
                                    &activity.source_thread_id,
                                    &Some(
                                        activity
                                            .source_reply_chain_id
                                            .unwrap_or(activity.source_message_id),
                                    ),
                                )
                                .await;
                                match conversation {
                                    Ok(c) => Some((message_activity_id, c.messages)),
                                    Err(_) => None,
                                }
                            },
                            |result| match result {
                                Some((id, msgs)) => Message::GotExpandedActivity(id, msgs),
                                None => Message::DoNothing(()),
                            },
                        ));
                    }
                }

                self.activities = activities;
                Task::batch(tasks)
            }
            Message::GotUsers(user_profiles, profile) => {
                let before = std::mem::replace(&mut self.users, user_profiles);
                let outside = before.into_values().filter(outside_names::is_outside);
                outside_names::add(&mut self.users, outside);
                self.me = profile;
                self.drop_chats_with_outside_guests();
                Task::batch([self.subscribe_to_presences(), self.look_up_outside_names()])
            }
            Message::GotOutsideNames(_, Some(profiles)) => {
                outside_names::add(&mut self.users, profiles);
                let outside: Vec<_> =
                    self.users.values().filter(|profile| outside_names::is_outside(profile)).collect();
                save_to_cache(outside_names::CACHE_FILE, &outside);
                Task::none()
            }
            Message::GotOutsideNames(mris, None) => {
                // Asked for again the next time the chats load
                self.outside_names_asked.retain(|mri| !mris.contains(mri));
                Task::none()
            }
            Message::GotUserDetails(teams, chats) => {
                self.teams = teams;
                // Drafts only exist here
                let drafts = self.chats.drain(..).filter(|chat| chat.id.starts_with("draft:"));
                self.chats = drafts.chain(chats).collect();
                self.drop_chats_with_outside_guests();
                outside_names::forget_strangers(&mut self.users, &self.chats);
                for message in std::mem::take(&mut self.unnotified) {
                    if self.knows_message_thread(&message) {
                        self.notify(&message);
                    }
                }

                let presences = Task::batch([self.subscribe_to_presences(), self.look_up_outside_names()]);

                // For when logging in for the first time
                if self.page == Page::Chat(None, ChatBody::Messages) {
                    let first_chat = self.chats.get(0).map(|chat| chat.id.clone());

                    if let Some(thread_id) = first_chat {
                        let access_tokens_arc = self.access_tokens.clone();
                        let tenant = self.tenant.clone();
                        self.page = Page::Chat(Some(thread_id.clone()), ChatBody::Messages);
                        self.last_opened_chat = Some(thread_id.clone());

                        let thread_id_clone = thread_id.clone();
                        let messages = authed_task(
                            access_tokens_arc,
                            "https://ic3.teams.office.com/.default",
                            &tenant,
                            move |token| async move {
                                conversations(&token, &thread_id, &None).await.unwrap()
                            },
                            move |result| {
                                Message::GotChatConversationsFirst(thread_id_clone, result)
                            },
                        );
                        return Task::batch([presences, messages]);
                    }
                }
                presences
            }
            // UI initiated
            Message::OpenActivity => {
                self.page = Page::Activity;
                Task::none()
            }
            Message::ToggleExpandActivity(thread_id, message_id, message_activity_id) => {
                let access_tokens_arc = self.access_tokens.clone();
                let tenant = self.tenant.clone();
                if let Some(activity) = self
                    .activity_expanded_conversations
                    .get_mut(&message_activity_id)
                {
                    if activity.0 {
                        activity.0 = false;
                        return authed_task(
                            access_tokens_arc,
                            "https://ic3.teams.office.com/.default",
                            &tenant,
                            move |token| async move {
                                message_property(
                                    &token,
                                    Method::PUT,
                                    "isread",
                                    "48:notifications",
                                    &message_activity_id,
                                    "{\"isread\":\"true\"}".to_string(),
                                )
                                .await
                                .unwrap();
                            },
                            Message::DoNothing,
                        );
                    } else {
                        activity.0 = true;
                        return Task::none(); // Send isread false instead ?
                    }
                }

                authed_task(
                    access_tokens_arc,
                    "https://ic3.teams.office.com/.default",
                    &tenant,
                    move |token| async move {
                        let conversation =
                            conversations(&token, &thread_id, &Some(message_id))
                                .await
                                .unwrap();
                        (message_activity_id, conversation.messages)
                    },
                    |result| Message::GotExpandedActivity(result.0, result.1),
                )
            }
            Message::GotExpandedActivity(message_activity_id, messages) => {
                self.activity_expanded_conversations
                    .insert(message_activity_id, (true, messages));
                Task::none()
            }
            Message::PrefetchChat(thread_id) => {
                let thread_id_clone = thread_id.clone();
                let access_tokens_arc = self.access_tokens.clone();
                let tenant = self.tenant.clone();

                self.chat_list_options.insert(thread_id.clone(), true);

                if !thread_id.starts_with("draft:") && self.should_prefetch(&thread_id) {
                    authed_task(
                        access_tokens_arc,
                        "https://ic3.teams.office.com/.default",
                        &tenant,
                        move |token| async move {
                            conversations(&token, &thread_id, &None)
                                .await
                                .map_err(|e| eprintln!("Failed to prefetch chat: {}", e))
                                .ok()
                        },
                        move |result| match result {
                            Some(result) => Message::GotChatConversations(thread_id_clone, result),
                            None => Message::DoNothing(()),
                        },
                    )
                } else {
                    Task::none()
                }
            }
            Message::ResizeChatList(width) => {
                self.chat_list_width = width;
                Task::none()
            }
            Message::SaveChatListWidth => {
                save_to_cache(CHAT_LIST_WIDTH_CACHE_FILE, &self.chat_list_width);
                Task::none()
            }
            Message::StopShowChatListOptions(chat_id) => {
                self.chat_list_options.remove(&chat_id);
                Task::none()
            }
            Message::PrefetchCurrentChat => {
                if let Page::Team(chat_id, _) = &self.page {
                    if let Some(chat_id) = chat_id {
                        let chat_id_clone = chat_id.clone();
                        let chat_id_clone2 = chat_id.clone();

                        let access_tokens_arc = self.access_tokens.clone();
                        let tenant = self.tenant.clone();

                        if !chat_id.starts_with("draft:") {
                            return authed_task(
                                access_tokens_arc,
                                "https://ic3.teams.office.com/.default",
                                &tenant,
                                move |token| async move {
                                    conversations(&token, &chat_id_clone, &None)
                                        .await
                                        .unwrap()
                                },
                                move |result| Message::GotChatConversations(chat_id_clone2, result), // This calls a message
                            );
                        }
                    }
                }
                Task::none()
            }
            Message::PrefetchTeam(team_id, channel_id) => {
                self.channel_list_options.insert(channel_id.clone(), true);

                if !self.should_prefetch(&channel_id) {
                    return Task::none();
                }

                self.fetch_first_page(team_id, channel_id)
            }
            Message::StopShowChannelListOptions(channel_id) => {
                self.channel_list_options.remove(&channel_id);
                Task::none()
            }
            Message::GotConversations(channel_id, conversations) => {
                // A refresh of the first page keeps the older threads already loaded
                let existing = self.team_conversations.remove(&channel_id);
                self.team_conversations.insert(
                    channel_id,
                    channel_history::merge_first_page(existing, conversations),
                );
                if self.search_scroll_pending {
                    search::scroll_to_hit()
                } else {
                    Task::none()
                }
            }
            Message::LoadOlderOpenChannel => {
                let (Page::Team(Some(team_id), Some(channel_id))
                | Page::ChannelInChats(team_id, channel_id)) = &self.page
                else {
                    return Task::none();
                };
                let (team_id, channel_id) = (team_id.clone(), channel_id.clone());
                self.handle_message(Message::LoadOlderChannel(team_id, channel_id))
            }
            Message::LoadOlderChannel(team_id, channel_id) => {
                if self.older_pages.is_loading(&channel_id) {
                    return Task::none();
                }
                let Some(token) = self
                    .team_conversations
                    .get(&channel_id)
                    .filter(|conversations| conversations.has_more != Some(false))
                    .and_then(|conversations| conversations.continuation_token.clone())
                else {
                    return Task::none();
                };
                self.older_pages.started(&channel_id);

                let channel_id_clone = channel_id.clone();
                // Every outcome comes back, or the channel would stay loading for good
                authenticated_task(
                    self.access_tokens.clone(),
                    "https://chatsvcagg.teams.microsoft.com/.default",
                    &self.tenant,
                    move |access_token| async move {
                        team_conversations(&access_token, &team_id, &channel_id, Some(&token))
                            .await
                            .map_err(|e| eprintln!("Failed to load older posts: {}", e))
                    },
                    move |result| {
                        let result = match result {
                            Ok(Ok(older)) => Ok(older),
                            Ok(Err(())) | Err(AuthError::Other(_)) => Err(OlderFailed::Request),
                            Err(AuthError::TokenExpired(_)) => Err(OlderFailed::LoginExpired),
                        };
                        Message::GotOlderChannel(channel_id_clone, result)
                    },
                )
            }
            Message::GotOlderChannel(channel_id, result) => match result {
                Ok(older) => {
                    self.older_pages.finished(&channel_id, None);
                    if let Some(existing) = self.team_conversations.remove(&channel_id) {
                        self.team_conversations
                            .insert(channel_id, channel_history::append_older(existing, older));
                    }
                    Task::none()
                }
                Err(failed) => {
                    self.older_pages.finished(&channel_id, Some(Instant::now()));
                    match failed {
                        OlderFailed::LoginExpired => self.handle_message(Message::AuthExpired),
                        OlderFailed::Request => Task::none(),
                    }
                }
            },
            Message::GotChatConversations(thread_id, conversations) => {
                let read = self.fetch_read_positions(thread_id.clone());
                self.chat_conversations
                    .insert(thread_id, conversations.messages);
                if self.search_scroll_pending {
                    Task::batch([read, search::scroll_to_hit()])
                } else {
                    read
                }
            }
            Message::GotChatConversationsFirst(thread_id, conversations) => {
                let read = self.fetch_read_positions(thread_id.clone());
                self.chat_conversations
                    .insert(thread_id, conversations.messages);
                Task::batch([read, self.snap_to_open()])
            }
            Message::OnScroll(viewport) => {
                // Anchored at the bottom, so the offset is the distance from the bottom
                let max_scroll = viewport.content_bounds().height - viewport.bounds().height;
                let scroll = viewport.absolute_offset().y;
                self.scrollbar_percentage_scroll = 1.0 - (scroll / max_scroll);
                self.scrollbar_scroll = scroll as u64;
                self.chat_scroll = Some(chat_window::Place {
                    from_bottom: scroll,
                    content_height: viewport.content_bounds().height,
                });
                if self.is_at_latest() {
                    self.new_messages_below = None;
                }

                // Lay out older messages before the top is reached
                if max_scroll - scroll < viewport.bounds().height
                    && let Page::Chat(Some(chat_id), _) = &self.page
                    && let Some(messages) = self.chat_conversations.get(chat_id)
                    && let Some(pages) = chat_window::more_pages(
                        messages,
                        self.chat_pages,
                        self.window_height,
                        self.search_highlight.as_deref(),
                    )
                {
                    self.chat_pages = pages;
                }
                Task::none()
            }
            Message::OnChannelScroll(viewport) => {
                // Anchored at the bottom, so the offset is the distance from the bottom
                let max_scroll = viewport.content_bounds().height - viewport.bounds().height;
                let scroll = viewport.absolute_offset().y;
                self.scrollbar_percentage_scroll = 1.0 - (scroll / max_scroll);
                self.scrollbar_scroll = scroll as u64;
                if self.is_at_latest() {
                    self.new_messages_below = None;
                }

                let (Page::Team(Some(team_id), Some(channel_id))
                | Page::ChannelInChats(team_id, channel_id)) = &self.page
                else {
                    return Task::none();
                };
                let load = self.older_pages.should_load(
                    channel_id,
                    self.team_conversations.get(channel_id),
                    max_scroll - scroll,
                    Instant::now(),
                );
                if load {
                    let (team_id, channel_id) = (team_id.clone(), channel_id.clone());
                    return self.handle_message(Message::LoadOlderChannel(team_id, channel_id));
                }
                Task::none()
            }
            Message::PostMessage => self.post_current_draft(),
            Message::JumpToLatest => {
                self.new_messages_below = None;
                snap_to_latest()
            }
            Message::StartChat(user_ids) if self.includes_outside_guest(&user_ids) => Task::none(),
            Message::StartChat(user_ids) => {
                if self.show_add_users {
                    self.show_add_users = false;
                    self.is_in_centered_overlay = false;
                }

                if self.show_start_chat {
                    self.show_start_chat = false;
                    self.is_in_centered_overlay = false;
                }

                let mut user_ids = user_ids;
                // Check if the one to one chat already exists
                if user_ids.len() == 1 {
                    for chat in &self.chats {
                        if chat.members.len() == 2 {
                            if chat
                                .members
                                .iter()
                                .any(|member| member.mri.replace("8:orgid:", "") == user_ids[0])
                            {
                                let chat_id = chat.id.clone();

                                self.page = Page::Chat(Some(chat_id.clone()), ChatBody::Messages);

                                let chat_id_clone = chat_id.clone();
                                let access_tokens_arc = self.access_tokens.clone();
                                let tenant = self.tenant.clone();

                                // Prefetch the chat in case it wasn't already fetched
                                return Task::batch(vec![
                                    authed_task(
                                        access_tokens_arc,
                                        "https://ic3.teams.office.com/.default",
                                        &tenant,
                                        move |token| async move {
                                            conversations(&token, &chat_id, &None)
                                                .await
                                                .unwrap()
                                        },
                                        move |result| {
                                            Message::GotChatConversations(
                                                chat_id_clone.clone(),
                                                result,
                                            )
                                        },
                                    ),
                                    snap_to_latest(),
                                ]);
                            }
                        }
                    }
                }

                user_ids.push(self.me.id.clone());

                let members: Vec<ChatMember> = user_ids
                    .iter()
                    .map(|user_id| ChatMember {
                        mri: format!("8:orgid:{}", user_id), // Users should all be of 8:orgid:
                        is_muted: None,
                        object_id: None,
                        is_identity_masked: None,
                        role: None,
                        tenant_id: None,
                    })
                    .collect();

                let mut rng = StdRng::from_os_rng();

                let draft_id = format!("draft:{}", rng.random::<u64>()); // generate the temproary draft chat_id randomly

                self.chats.insert(
                    0,
                    Chat {
                        id: draft_id.clone(), // Signal that it isn't a real chat
                        members: members,
                        is_read: None,
                        is_high_importance: None,
                        is_one_on_one: if user_ids.len() > 2 {
                            Some(false)
                        } else {
                            Some(true)
                        },
                        is_conversation_deleted: None,
                        is_external: None,
                        is_messaging_disabled: None,
                        is_disabled: None,
                        title: None,
                        last_message: None,
                        is_last_message_from_me: None,
                        chat_sub_type: None,
                        last_join_at: None,
                        created_at: None,
                        creator: None,
                        hidden: None,
                        added_by: None,
                        chat_type: Some("draft".to_string()),
                        picture: None,
                        tenant_id: None,
                        added_by_tenant_id: None,
                        interop_type: None,
                        is_sms_thread: None,
                        relationship_state: None,
                        conversation_blocked_at: None,
                    },
                );

                self.page = Page::Chat(Some(draft_id), ChatBody::Messages);

                Task::none()
            }
            Message::CreatedGroupChat(draft_id, thread_link, message, attachments) => {
                // https://<region>.ng.msg.teams.microsoft.com/v1/threads/<id>, whatever the region
                let chat_id = region::thread_id_from_link(&thread_link)
                    .unwrap_or(&thread_link)
                    .to_string();

                self.chats
                    .iter_mut()
                    .find(|chat| chat.id == draft_id)
                    .unwrap()
                    .chat_type = Some("chat".to_string());

                self.chats
                    .iter_mut()
                    .find(|chat| chat.id == draft_id)
                    .unwrap()
                    .id = chat_id.clone();

                self.chat_conversations.insert(chat_id.clone(), vec![]);

                self.page = Page::Chat(Some(chat_id.clone()), ChatBody::Messages);

                post_message_task(
                    message,
                    self.access_tokens.clone(),
                    self.tenant.clone(),
                    chat_id,
                    self.me.id.clone(),
                    self.me.display_name.clone(),
                    None,
                    attachments,
                    FileDestination::Chat,
                    &mut self.present_messages,
                    &mut self.chat_conversations,
                    &mut self.team_conversations,
                    &mut self.chats,
                )
                .chain(snap_to_latest())
            }
            Message::AddToGroupChat(_, user_ids) if self.includes_outside_guest(&user_ids) => {
                Task::none()
            }
            Message::AddToGroupChat(chat_id, user_ids) => {
                if self.show_add_users {
                    self.show_add_users = false;
                    self.is_in_centered_overlay = false;
                }

                // Handle if it is a draft
                if chat_id.starts_with("draft:") {
                    self.chats
                        .iter_mut()
                        .find(|chat| chat.id == chat_id)
                        .unwrap()
                        .members
                        .extend(user_ids.iter().map(|user_id| ChatMember {
                            mri: format!("8:orgid:{}", user_id), // Users should all be of 8:orgid:
                            role: None,
                            is_muted: None,
                            object_id: None,
                            is_identity_masked: None,
                            tenant_id: None,
                        }));

                    self.page = Page::Chat(Some(chat_id.clone()), ChatBody::Messages);

                    return Task::none();
                }

                let members: Vec<ThreadMember> = user_ids
                    .iter()
                    .map(|user_id| ThreadMember {
                        id: format!("8:orgid:{}", user_id), // Users should all be of 8:orgid:
                        role: "Admin".to_string(),
                        share_history_time: Some(-1),
                    })
                    .collect();

                let chat_thread = Thread {
                    members: members,
                    properties: None,
                };

                // Serialize to JSON
                let body = serde_json::to_string_pretty(&chat_thread).unwrap();

                let acess_tokens_arc = self.access_tokens.clone();
                let tenant = self.tenant.clone();
                authed_task(
                    acess_tokens_arc,
                    "https://ic3.teams.office.com/.default",
                    &tenant,
                    move |token| async move {
                        add_member(&token, &chat_id.clone(), body)
                            .await
                            .unwrap();

                        (chat_id, user_ids)
                    },
                    |(chat_id, user_ids)| Message::AddedToGroupChat(chat_id, user_ids),
                )
            }
            Message::AddedToGroupChat(chat_id, user_ids) => {
                let mut chat = self.chats.iter_mut().find(|chat| chat.id == chat_id);
                // Shouldn't happen
                if let Some(chat) = chat.as_mut() {
                    for user_id in user_ids {
                        chat.members.push(ChatMember {
                            mri: user_id,
                            is_muted: None,
                            object_id: None,
                            role: None,
                            is_identity_masked: None,
                            tenant_id: None,
                        });
                    }
                }

                self.page = Page::Chat(Some(chat_id.clone()), ChatBody::Messages);

                Task::none()
            }
            Message::FetchTeamImage(identifier, picture_e_tag, group_id, display_name) => {
                let acess_tokens_arc = self.access_tokens.clone();
                let tenant = self.tenant.clone();
                authed_task(
                    acess_tokens_arc,
                    "https://api.spaces.skype.com/Authorization.ReadWrite",
                    &tenant,
                    move |token| async move {
                        let picture_e_tag = picture_e_tag;

                        if let Ok(bytes) = authorize_team_picture(
                            &token,
                            &group_id,
                            &picture_e_tag,
                            &display_name,
                        )
                        .await
                        {
                            save_cached_image(identifier, "jpeg", bytes);
                        }
                    },
                    Message::DoNothing,
                )
            }
            Message::FetchUserImage(identifier, user_id, display_name) => {
                let acess_tokens_arc = self.access_tokens.clone();
                let tenant = self.tenant.clone();
                authed_task(
                    acess_tokens_arc,
                    "https://api.spaces.skype.com/Authorization.ReadWrite",
                    &tenant,
                    move |token| async move {
                        let user_id = user_id;

                        if let Ok(bytes) =
                            authorize_profile_picture(&token, &user_id, &display_name).await
                        {
                            save_cached_image(identifier, "jpeg", bytes);
                        }
                    },
                    Message::DoNothing,
                )
            }
            Message::FetchMergedProfilePicture(identifier, users) => {
                let acess_tokens_arc = self.access_tokens.clone();
                let tenant = self.tenant.clone();
                let user_id = self.me.id.clone();
                authed_task(
                    acess_tokens_arc,
                    "https://api.spaces.skype.com/Authorization.ReadWrite",
                    &tenant,
                    move |token| async move {
                        if let Ok(bytes) =
                            authorize_merged_profile_picture(&token, &users, &user_id).await
                        {
                            save_cached_image(identifier, "jpeg", bytes);
                        }
                    },
                    Message::DoNothing,
                )
            }
            // A message still sending shows its images from the cache, there's nothing to fetch
            Message::AuthorizeImage(url, _) if url.starts_with(attachments::LOCAL_PREVIEW_PREFIX) => {
                Task::none()
            }
            Message::AuthorizeImage(url, identifier) => {
                let acess_tokens_arc = self.access_tokens.clone();
                let tenant = self.tenant.clone();
                authed_task(
                    acess_tokens_arc.clone(),
                    "https://api.spaces.skype.com/Authorization.ReadWrite",
                    &tenant,
                    move |token| async move {
                        let downloaded = match get_or_gen_skype_token(acess_tokens_arc, token).await {
                            Ok(skype_token) => authorize_image(&skype_token, &url).await,
                            Err(e) => Err(api::ImageError::Unreachable(format!("No skype token: {:?}", e))),
                        };
                        match downloaded {
                            Ok(bytes) => save_cached_image(identifier, "jpeg", bytes),
                            Err(e) => {
                                eprintln!("Failed to load image: {}", e);
                                let retry = e.is_transient().then(|| next_retry(&url, e.retry_after())).flatten();
                                match retry {
                                    // Tried again only once it is on screen after the wait, so a
                                    // picture scrolled away costs nothing
                                    Some(delay) => {
                                        sleep(delay).await;
                                        viewport::rearm(&identifier);
                                        viewport::rearm(&ams_image_identifier(&url));
                                    }
                                    None => mark_download_failed(&url),
                                }
                            }
                        }
                    },
                    Message::DoNothing,
                )
            }
            Message::DownloadImage(url, identifier) => Task::perform(
                async move {
                    match api::download_giphy(&url).await {
                        Ok(bytes) => save_cached_image(identifier, "gif", bytes),
                        Err(e) => eprintln!("Failed to download gif: {}", e),
                    }
                },
                Message::DoNothing,
            ),
            Message::DownloadFile(file) => {
                let acess_tokens_arc = self.access_tokens.clone();
                let tenant = self.tenant.clone();

                // A chat's file is opened through its share link. The self chat's and a channel's
                // files have none; Graph resolves their own url the same way, if I can read them.
                let Some(url) = file.file_info.share_url.or(file.file_info.file_url) else {
                    return Task::none();
                };
                let share_id = BASE64_URL_SAFE_NO_PAD.encode(url);

                authed_task(
                    acess_tokens_arc.clone(),
                    "https://graph.microsoft.com/.default",
                    &tenant,
                    move |token| async move {
                        let url = format!(
                            "https://graph.microsoft.com/v1.0/shares/u!{}/driveItem/content",
                            share_id
                        );

                        sharepoint_download_file(&token, &url).await.ok()
                    },
                    Message::DownloadedFile,
                )
            }
            Message::DownloadedFile(url) => {
                match url {
                    Some(url) => {
                        if !webbrowser::open(url.as_str()).is_ok() {
                            eprintln!("Failed to open link : {}", url);
                        }
                    }
                    None => eprintln!("Failed to download file"),
                }
                Task::none()
            }
            Message::ToggleShowChatMembers => {
                if let Page::Chat(chat_id, chat_body) = &self.page {
                    if *chat_body != ChatBody::Members {
                        self.page = Page::Chat(chat_id.clone(), ChatBody::Members);
                        snap_to(Id::new("members_column"), RelativeOffset { x: 0.0, y: 0.0 })
                    } else {
                        self.page = Page::Chat(chat_id.clone(), ChatBody::Messages);

                        snap_to(
                            Id::new("conversation_column"),
                            RelativeOffset {
                                x: 0.0,
                                y: 1.0 - self.scrollbar_percentage_scroll,
                            },
                        )
                    }
                } else {
                    Task::none()
                }
            }
            Message::StartRename => {
                let Page::Chat(Some(chat_id), _) = &self.page else {
                    return Task::none();
                };
                let Some(chat) = self.chats.iter().find(|chat| &chat.id == chat_id) else {
                    return Task::none();
                };
                self.renaming = Some(rename::Renaming {
                    chat_id: chat_id.clone(),
                    name: chat.title.clone().unwrap_or_default(),
                    is_hovered: false,
                    just_opened: true,
                });
                Task::batch([
                    focus(Id::new("rename_input")),
                    iced::widget::operation::select_all(Id::new("rename_input")),
                ])
            }
            Message::RenameChanged(name) => {
                if let Some(renaming) = &mut self.renaming {
                    renaming.name = name;
                }
                Task::none()
            }
            Message::RenameHover(is_hovered) => {
                if let Some(renaming) = &mut self.renaming {
                    renaming.is_hovered = is_hovered;
                }
                Task::none()
            }
            Message::SaveRename => {
                let focus_message_area = focus(Id::new("message_area"));
                let Some(rename::Renaming { chat_id, name, .. }) = self.renaming.take() else {
                    return Task::none();
                };
                let Some(chat) = self.chats.iter_mut().find(|chat| chat.id == chat_id) else {
                    return Task::none();
                };
                let Some(name) = rename::new_name(&name, chat.title.as_deref()) else {
                    return focus_message_area;
                };
                // Shown right away, and taken back if Teams doesn't accept it
                let before = chat.title.replace(name.clone());
                let renamed = chat_id.clone();
                Task::batch([
                    focus_message_area,
                    authed_task(
                        self.access_tokens.clone(),
                        "https://ic3.teams.office.com/.default",
                        &self.tenant,
                        move |token| async move { api::rename_chat(&token, &chat_id, &name).await },
                        move |result| Message::Renamed(renamed, before, result),
                    ),
                ])
            }
            Message::Renamed(_, _, Ok(())) => Task::none(),
            Message::Renamed(chat_id, before, Err(e)) => {
                eprintln!("Failed to rename the chat: {}", e);
                if let Some(chat) = self.chats.iter_mut().find(|chat| chat.id == chat_id) {
                    chat.title = before;
                }
                self.send_errors.insert(chat_id, "Couldn't rename the group".to_string());
                Task::none()
            }
            Message::ToggleShowChatAdd => {
                self.search_users_input_value = String::new();
                self.just_opened_overlay = true;
                self.show_add_users = !self.show_add_users;
                focus(Id::new("search_users_input"))
            }
            Message::ToggleUserCheckbox(checked, id) => {
                self.add_users_checked.insert(id, !checked);
                Task::none()
            }
            Message::ToggleMessageAreaEmojiPicker => {
                if self.show_profile {
                    self.show_profile = false;
                    self.is_in_profile = false;
                }

                if self.show_more_options {
                    self.show_more_options = false;
                    self.is_in_more_options = false;
                    self.more_menu_message_id = None;
                }

                if self.show_plus_emoji_picker {
                    self.show_plus_emoji_picker = false;
                    self.is_in_emoji_picker = false;
                    self.emoji_picker_message_id = None;
                }

                if self.show_message_emoji_picker {
                    self.show_message_emoji_picker = false;
                    self.emoji_picker_message_id = None;
                }

                self.just_opened_overlay = true;
                self.show_message_area_emoji_picker = !self.show_message_area_emoji_picker;

                if self.show_message_area_emoji_picker {
                    self.focus_emoji_search()
                } else {
                    focus(Id::new("message_area"))
                }
            }
            Message::ToggleMessageEmojiPicker(message_id) => {
                if self.show_profile {
                    self.show_profile = false;
                    self.is_in_profile = false;
                }

                if self.show_more_options {
                    self.show_more_options = false;
                    self.is_in_more_options = false;
                    self.more_menu_message_id = None;
                }

                if self.show_plus_emoji_picker {
                    self.show_plus_emoji_picker = false;
                    self.is_in_emoji_picker = false;
                    self.emoji_picker_message_id = None;
                }

                if self.show_message_area_emoji_picker {
                    self.show_message_area_emoji_picker = false;
                }

                self.just_opened_overlay = true;
                self.show_message_emoji_picker = !self.show_message_emoji_picker;

                if self.show_message_emoji_picker {
                    self.emoji_picker_message_id = Some(message_id);
                    self.focus_emoji_search()
                } else {
                    self.emoji_picker_message_id = None;
                    Task::none()
                }
            }
            Message::TogglePlusEmojiPicker(message_id) => {
                if self.show_profile {
                    self.show_profile = false;
                    self.is_in_profile = false;
                }

                if self.show_more_options {
                    self.show_more_options = false;
                    self.is_in_more_options = false;
                    self.more_menu_message_id = None;
                }

                if self.show_message_emoji_picker {
                    self.show_message_emoji_picker = false;
                    self.is_in_emoji_picker = false;
                    self.emoji_picker_message_id = None;
                }

                if self.show_message_area_emoji_picker {
                    self.show_message_area_emoji_picker = false;
                }

                self.just_opened_overlay = true;
                self.show_plus_emoji_picker = !self.show_plus_emoji_picker;

                if self.show_plus_emoji_picker {
                    self.emoji_picker_message_id = Some(message_id);
                    self.focus_emoji_search()
                } else {
                    self.emoji_picker_message_id = None;
                    Task::none()
                }
            }
            Message::EnterEmojiPicker => {
                self.is_in_emoji_picker = true;
                Task::none()
            }
            Message::ExitEmojiPicker => {
                self.is_in_emoji_picker = false;
                Task::none()
            }
            Message::EnterCenteredOverlay => {
                self.is_in_centered_overlay = true;
                Task::none()
            }
            Message::ExitCenteredOverlay => {
                self.is_in_centered_overlay = false;
                Task::none()
            }
            Message::DragWindow => window::latest().and_then(window::drag),
            Message::ZoomWindow => window::latest().and_then(window::toggle_maximize),
            Message::EmojiPickerSend(_emoji_id, emoji_unicode) => {
                emoji_usage::record(&emoji_unicode);
                let refocus = if self.show_message_area_emoji_picker && self.is_in_emoji_picker {
                    self.close_emoji_picker()
                } else {
                    Task::none()
                };

                let Some(content) = self.current_draft_mut() else {
                    return refocus;
                };

                content_send(content, &emoji_unicode);

                refocus
            }
            Message::EmojiPickerReaction(emoji_id, emoji_unicode, message_id, thread_id) => {
                emoji_usage::record(&emoji_unicode);
                if self.show_message_emoji_picker && self.is_in_emoji_picker {
                    self.show_message_emoji_picker = false;
                    self.is_in_emoji_picker = false;
                    self.emoji_picker_message_id = None;
                }

                if self.show_plus_emoji_picker && self.is_in_emoji_picker {
                    self.show_plus_emoji_picker = false;
                    self.is_in_emoji_picker = false;
                    self.emoji_picker_message_id = None;
                }

                let access_tokens_arc = self.access_tokens.clone();
                let tenant = self.tenant.clone();

                let time = get_epoch_ms();

                let body = format!(
                    "{{\"emotions\":{{\"key\":\"{}\",\"value\":{}}}}}",
                    emoji_id, time
                );

                let message_id = message_id.clone();

                if let Some(message) = if thread_id.ends_with("@thread.tacv2") {
                    self.team_conversations
                        .get_mut(&thread_id)
                        .into_iter()
                        .flat_map(|team| team.reply_chains.iter_mut())
                        .find_map(|conversation| {
                            conversation
                                .messages
                                .iter_mut()
                                .find(|message| message.id.as_ref().unwrap() == &message_id)
                        })
                } else {
                    self.chat_conversations
                        .get_mut(&thread_id)
                        .into_iter()
                        .flatten()
                        .find(|message| message.id.as_ref().unwrap() == &message_id)
                } {
                    if let Some(properties) = message.properties.as_mut() {
                        properties.emotions.get_or_insert_default().push(Emotion {
                            key: emoji_id,
                            users: vec![EmotionUser {
                                mri: format!("8:orgid:{}", self.me.id.clone()),
                                time: time as u64,
                                value: "".to_string(),
                            }],
                        });
                    }
                };

                authed_task(
                    access_tokens_arc,
                    "https://ic3.teams.office.com/.default",
                    &tenant,
                    move |token| async move {
                        message_property(
                            &token,
                            Method::PUT,
                            "emotions",
                            &thread_id,
                            &message_id,
                            body,
                        )
                        .await
                        .unwrap();
                    },
                    Message::DoNothing,
                )
            }

            Message::EmotionClicked(message_id, emotion) => {
                let mut self_has_reacted = false;
                for reactor in &emotion.users {
                    if let Some(reactor_id) = reactor.mri.split(":").nth(2) {
                        if reactor_id == self.me.id {
                            self_has_reacted = true;
                        }
                    }
                }

                // Joining a reaction is a use, taking yours back isn't
                if !self_has_reacted
                    && let Some(emoji) = self.emoji_map.get(utils::strip_skin_tone_key(&emotion.key))
                {
                    emoji_usage::record(&emoji.unicode);
                }

                let access_tokens_arc = self.access_tokens.clone();
                let tenant = self.tenant.clone();

                let time = get_epoch_ms();

                let body = format!(
                    "{{\"emotions\":{{\"key\":\"{}\",\"value\":{}}}}}",
                    emotion.key, time
                );

                let thread_id = match &self.page {
                    Page::Team(_, Some(channel_id)) | Page::ChannelInChats(_, channel_id) => {
                        channel_id.clone()
                    }
                    Page::Chat(current_chat_id, _) => current_chat_id.clone().unwrap(),
                    _ => return Task::none(),
                };

                if self_has_reacted {
                    if let Some(message) = if let Page::Chat(_, _) = self.page {
                        self.chat_conversations
                            .get_mut(&thread_id)
                            .unwrap()
                            .iter_mut()
                            .find(|message| message.id.as_ref().unwrap() == &message_id)
                    } else {
                        self.team_conversations
                            .get_mut(&thread_id)
                            .and_then(|thread| {
                                thread.reply_chains.iter_mut().find_map(|conversation| {
                                    conversation.messages.iter_mut().find(|message| {
                                        message.id.as_ref().is_some_and(|id| id == &message_id)
                                    })
                                })
                            })
                    } {
                        if let Some(properties) = message.properties.as_mut() {
                            if let Some(emotions) = properties.emotions.as_mut() {
                                if let Some(pos) = emotions
                                    .iter()
                                    .position(|message_emotion| message_emotion.key == emotion.key)
                                {
                                    if emotions.len() == 0 {
                                        emotions.remove(pos);
                                    } else {
                                        if let Some(user_pos) =
                                            emotions[pos].users.iter().position(|emotion_user| {
                                                emotion_user.mri
                                                    == format!("8:orgid:{}", self.me.id)
                                            })
                                        {
                                            emotions[pos].users.remove(user_pos);
                                        }
                                    }
                                }
                            }
                        }
                    };

                    authed_task(
                        access_tokens_arc,
                        "https://ic3.teams.office.com/.default",
                        &tenant,
                        move |token| async move {
                            message_property(
                                &token,
                                Method::DELETE,
                                "emotions",
                                &thread_id,
                                &message_id,
                                body,
                            )
                            .await
                            .unwrap();
                        },
                        Message::DoNothing,
                    )
                } else {
                    if let Some(message) = if let Page::Chat(_, _) = self.page {
                        self.chat_conversations
                            .get_mut(&thread_id)
                            .unwrap()
                            .iter_mut()
                            .find(|message| message.id.as_ref().unwrap() == &message_id)
                    } else {
                        self.team_conversations
                            .get_mut(&thread_id)
                            .and_then(|thread| {
                                thread.reply_chains.iter_mut().find_map(|conversation| {
                                    conversation.messages.iter_mut().find(|message| {
                                        message.id.as_ref().is_some_and(|id| id == &message_id)
                                    })
                                })
                            })
                    } {
                        if let Some(properties) = message.properties.as_mut() {
                            if let Some(emotions) = properties.emotions.as_mut() {
                                if let Some(emotion) = emotions
                                    .iter_mut()
                                    .find(|message_emotion| message_emotion.key == emotion.key)
                                {
                                    emotion.users.push(EmotionUser {
                                        mri: format!("8:orgid:{}", self.me.id.clone()),
                                        time: time as u64,
                                        value: "".to_string(),
                                    });
                                }
                            }
                        }
                    };
                    authed_task(
                        access_tokens_arc,
                        "https://ic3.teams.office.com/.default",
                        &tenant,
                        move |token| async move {
                            message_property(
                                &token,
                                Method::PUT,
                                "emotions",
                                &thread_id,
                                &message_id,
                                body,
                            )
                            .await
                            .unwrap();
                        },
                        Message::DoNothing,
                    )
                }
            }
            Message::Shortcut(shortcut) => self.run_shortcut(shortcut, false),
            Message::RevealShortcutNumbers => {
                self.revealing_shortcut_numbers = None;
                self.show_shortcut_numbers = true;
                Task::none()
            }
            Message::SettleNavigation(target) => {
                self.settling_navigation = None;
                match target_page(&target) {
                    Some(page) if same_place(&page, &self.page) => self.navigate(target),
                    _ => Task::none(),
                }
            }
            Message::QuickSwitcherQueryChanged(query)
                if self.command_held && is_inserted_e(&self.quick_switcher_query, &query) =>
            {
                Task::none()
            }
            Message::QuickSwitcherQueryChanged(query) => {
                self.quick_switcher_query = query;
                self.quick_switcher_selected = 0;
                snap_to(Id::new("quick_switcher_list"), RelativeOffset::START)
            }
            // The selection is the result whose alias is being edited
            Message::QuickSwitcherHover(_) if self.quick_switcher_alias_edit.is_some() => Task::none(),
            Message::QuickSwitcherOpen(_) if self.quick_switcher_alias_edit.is_some() => Task::none(),
            Message::QuickSwitcherHover(index) => {
                self.quick_switcher_selected = index;
                Task::none()
            }
            Message::QuickSwitcherOpen(index) => {
                self.quick_switcher_selected = index;
                self.handle_message(Message::QuickSwitcherSubmit)
            }
            Message::SearchInput(text) => {
                let Some(state) = &mut self.search else {
                    return Task::none();
                };
                // Backspace in the empty input sends the empty text again: it removes the last chip
                if text.is_empty() && state.text.is_empty() {
                    if state.chips.pop().is_none() {
                        return Task::none();
                    }
                }
                state.text = text;
                self.search_changed()
            }
            Message::SearchSettled(generation) => {
                let suggesting = self.search_suggestions().is_some();
                let Some(state) = &self.search else {
                    return Task::none();
                };
                if generation != state.generation {
                    return Task::none();
                }
                match state.query(suggesting) {
                    // Still paused, typing stopped before the pause ends
                    Some(_) if self.search_cache.wait().is_some() => self.search_changed(),
                    Some(kql) => self.search_request(kql, 0),
                    None => Task::none(),
                }
            }
            Message::SearchResults(generation, kql, offset, result) => {
                // Kept even when the palette has closed, opening it again finds it
                if let Ok(page) = &result {
                    self.search_cache.remember(kql.clone(), offset, page.clone());
                }
                if let Err(search::SearchFailure::Throttled(wait)) = &result {
                    self.search_cache.pause(*wait);
                }
                let Some(state) = &mut self.search else {
                    return Task::none();
                };
                if generation != state.generation {
                    return Task::none();
                }
                state.request = None;
                match result {
                    Ok(page) => {
                        state.show_page(kql, offset, page);
                        // The relative snap would jump with the longer list, back to the selection
                        if offset > 0 && state.keyboard_scrolled {
                            let y = state.selected as f32 / (state.hits.len().max(2) - 1) as f32;
                            return snap_to(Id::new("search_list"), RelativeOffset { x: 0.0, y });
                        }
                        Task::none()
                    }
                    Err(search::SearchFailure::Throttled(wait)) => {
                        eprintln!("Search throttled, waiting {}s", wait.as_secs());
                        state.loading = false;
                        state.error = Some(format!(
                            "Teams is busy, searching again in {}s",
                            wait.as_secs().max(1)
                        ));
                        // Asks once more when the pause ends, a page further down waits for a scroll
                        if offset > 0 {
                            return Task::none();
                        }
                        let (retry, handle) =
                            Task::perform(sleep(wait), move |_| Message::SearchSettled(generation))
                                .abortable();
                        state.debounce = Some(handle.abort_on_drop());
                        retry
                    }
                    Err(search::SearchFailure::Other(e)) => {
                        eprintln!("Search failed: {}", e);
                        state.loading = false;
                        state.error = Some("couldn't reach Teams".to_string());
                        Task::none()
                    }
                }
            }
            Message::SearchHover(index) => {
                if let Some(state) = &mut self.search {
                    state.selected = index;
                    state.keyboard_scrolled = false;
                }
                Task::none()
            }
            Message::SearchOpen(index) => {
                if let Some(state) = &mut self.search {
                    state.selected = index;
                }
                self.handle_message(Message::SearchSubmit)
            }
            Message::SearchSubmit => {
                let suggestions = self.search_suggestions();
                let Some(state) = &mut self.search else {
                    return Task::none();
                };
                if let Some((_, suggestions)) = suggestions {
                    let Some(suggestion) = suggestions.into_iter().nth(state.selected) else {
                        return Task::none();
                    };
                    state.add_chip(suggestion.chip);
                    return Task::batch([focus(Id::new("search_input")), self.search_changed()]);
                }

                let Some(hit) = state.hits.get(state.selected).cloned() else {
                    return Task::none();
                };
                // A chat or channel Crews doesn't list opens in Teams
                let Some(target) = search::target(&hit, &self.chats, &self.teams) else {
                    let Some(link) = search::teams_link(&hit, &self.teams) else {
                        return Task::none();
                    };
                    self.search = None;
                    return self.handle_message(Message::LinkClicked(link));
                };
                self.search = None;
                let message_id = search::message_id(&hit);
                // A channel hit is the thread's first post, the match may be in a reply
                if let (NavTarget::ChannelInChats(..), Some(id)) = (&target, &message_id) {
                    self.reply_options.insert(id.clone(), true);
                }
                // Set after navigating, which clears an earlier one; then scrolls to it once its
                // messages are on screen
                let navigate = self.navigate(target);
                self.search_highlight = message_id;
                self.search_scroll_pending = self.search_highlight.is_some();
                Task::batch([navigate, self.snap_to_open()])
            }
            Message::SearchHitShown => {
                self.search_scroll_pending = false;
                Task::none()
            }
            Message::SearchScrolled(viewport) => {
                let keyboard_scrolled = self.search.as_ref().is_some_and(|state| state.keyboard_scrolled);
                if !keyboard_scrolled && viewport.relative_offset().y > 0.85 {
                    self.search_more()
                } else {
                    Task::none()
                }
            }
            Message::QuickSwitcherAliasChanged(value) => {
                if let Some(edit) = &mut self.quick_switcher_alias_edit
                    && !(self.command_held && is_inserted_e(&edit.value, &value))
                {
                    edit.value = value;
                }
                Task::none()
            }
            Message::QuickSwitcherAliasHover(is_in) => {
                self.is_in_alias_input = is_in;
                Task::none()
            }
            Message::QuickSwitcherAliasSubmit => {
                let Some(edit) = self.quick_switcher_alias_edit.take() else {
                    return Task::none();
                };
                self.is_in_alias_input = false;
                if self.aliases.get(&edit.key).map(String::as_str).unwrap_or("")
                    != aliases::normalize(&edit.value)
                {
                    self.aliases = aliases::set(&edit.key, &edit.value);
                }

                // The new alias can reorder the results, keep the edited one selected
                if let Some(index) = self
                    .quick_switcher_items()
                    .iter()
                    .position(|item| item.alias_key == edit.key)
                {
                    self.quick_switcher_selected = index;
                }
                Task::batch([focus(Id::new("quick_switcher_input")), self.scroll_quick_switcher()])
            }
            Message::QuickSwitcherSubmit => {
                let Some(item) = self
                    .quick_switcher_items()
                    .into_iter()
                    .nth(self.quick_switcher_selected)
                else {
                    return Task::none();
                };

                self.show_quick_switcher = false;
                self.is_in_centered_overlay = false;
                self.navigate(item.target)
            }
            Message::UploadFile => {
                if !self.can_post() {
                    return Task::none();
                }
                let Some(conversation_id) = self.current_conversation_id() else {
                    return Task::none();
                };
                Task::perform(
                    async {
                        let paths: Vec<PathBuf> = AsyncFileDialog::new()
                            .set_directory(home_dir().unwrap_or("/".into()))
                            .pick_files()
                            .await
                            .unwrap_or_default()
                            .iter()
                            .map(|file| file.path().to_path_buf())
                            .collect();
                        tokio::task::spawn_blocking(move || attachments::load_attachments(&paths))
                            .await
                            .unwrap_or_default()
                    },
                    move |attachments| Message::AddDraftAttachments(conversation_id, attachments),
                )
            }
            Message::Paste => {
                if !self.can_post() {
                    return Task::none();
                }
                let Some(conversation_id) = self.current_conversation_id() else {
                    return Task::none();
                };
                Task::perform(
                    async {
                        tokio::task::spawn_blocking(attachments::read_clipboard)
                            .await
                            .unwrap_or(Pasted::Nothing)
                    },
                    move |pasted| Message::Pasted(conversation_id, pasted),
                )
            }
            Message::Pasted(conversation_id, pasted) => match pasted {
                Pasted::Text(text) => {
                    self.message_drafts
                        .entry(conversation_id)
                        .or_insert_with(Draft::new)
                        .perform(Action::Edit(Edit::Paste(Arc::new(text))));
                    Task::none()
                }
                Pasted::Attachments(attachments) => {
                    self.handle_message(Message::AddDraftAttachments(conversation_id, attachments))
                }
                Pasted::Nothing => Task::none(),
            },
            Message::FileDropped(path) => self.attach_files(vec![path]),
            Message::AddDraftAttachments(conversation_id, mut attachments) => {
                // A file's link reaches only the organization, guests couldn't open it
                let is_external = self
                    .chats
                    .iter()
                    .any(|chat| chat.id == conversation_id && chat.is_external == Some(true));
                if is_external && !attachments.files.is_empty() {
                    eprintln!("Files can't be sent to a chat with people outside the organization");
                    attachments.files.clear();
                }
                if attachments.is_empty() {
                    return Task::none();
                }
                self.draft_attachments.entry(conversation_id).or_default().extend(attachments);
                focus(Id::new("message_area"))
            }
            Message::RemoveDraftImage(index) => {
                if let Some(conversation_id) = self.current_conversation_id()
                    && let Some(attachments) = self.draft_attachments.get_mut(&conversation_id)
                    && index < attachments.images.len()
                {
                    attachments.images.remove(index);
                }
                Task::none()
            }
            Message::RemoveDraftFile(index) => {
                if let Some(conversation_id) = self.current_conversation_id()
                    && let Some(attachments) = self.draft_attachments.get_mut(&conversation_id)
                    && index < attachments.files.len()
                {
                    attachments.files.remove(index);
                }
                Task::none()
            }

            Message::ReadUpdate => self.refresh_read_positions(),
            Message::GotReadPositions(chat_id, read) => {
                self.read_up_to.insert(chat_id, read);
                Task::none()
            }

            // Websockets
            Message::WSConnected(info) => {
                self.websockets_connection_info = Some(info);
                // A new connection starts without subscriptions
                self.presence_subscriptions.clear();
                self.activity_reports.reset();
                Task::batch([self.subscribe_to_presences(), self.report_activity()])
            }
            // Chats and channels outside the organization are left out of the lists, and so
            // is anything the websocket says about them
            // A chat started while the app runs isn't known yet, so the chat list is fetched again
            // to show it if it's one to show
            Message::GotWSMessage(message) if !self.knows_message_thread(&message.resource) => {
                let is_due = self
                    .chats_refreshed_at
                    .is_none_or(|refreshed_at| refreshed_at.elapsed() >= CHAT_LIST_REFRESH_GAP);
                if self.is_incoming_message(&message.resource) && is_due {
                    self.chats_refreshed_at = Some(Instant::now());
                    return user_details_task(self.access_tokens.clone(), &self.tenant);
                }
                Task::none()
            }
            Message::GotWSMessage(message) => {
                let access_tokens_arc = self.access_tokens.clone();
                let tenant = self.tenant.clone();

                let message = message.resource;
                if let Some(message_type) = &message.message_type {
                    if message_type == "Control/Typing" {
                        let chat_id = message.conversation_link.unwrap().replace(
                            "https://notifications.skype.net/v1/users/ME/conversations/",
                            "",
                        );
                        let user_id = message.from.unwrap();

                        let timeout_entry = self
                            .users_typing_timeouts
                            .entry(chat_id.clone())
                            .or_insert_with(HashMap::new);

                        if let Some(timeout) = timeout_entry.get(&user_id) {
                            timeout.abort();
                        } else {
                            //let entry = self.users_typing.entry(chat_id).or_insert_with(Vec::new);
                            //entry.push(user_id);
                        }

                        let user_id_clone = user_id.clone();

                        let (task, handle) = Task::perform(
                            async {
                                sleep(Duration::from_secs(4)).await;
                            },
                            move |_| {
                                Message::TypingTimeoutFinished(
                                    chat_id.clone(),
                                    user_id_clone.clone(),
                                )
                            },
                        )
                        .abortable();
                        timeout_entry.insert(user_id, handle);
                        return task;

                        //handle.abort();
                    } else {
                        // Channels show as unread in the team list and the Chats list, whichever
                        // page is open
                        let mut read_task = Task::none();
                        let is_incoming = self.is_incoming_message(&message);
                        if is_incoming
                            && let Some(conversation_link) = &message.conversation_link
                        {
                            let thread_id = conversation_link
                                .replace(
                                    "https://notifications.skype.net/v1/users/ME/conversations/",
                                    "",
                                )
                                .split(';')
                                .next()
                                .unwrap_or_default()
                                .to_string();
                            let is_open = matches!(
                                &self.page,
                                Page::Team(_, Some(channel_id)) | Page::ChannelInChats(_, channel_id)
                                    if *channel_id == thread_id
                            );

                            if let Some(channel) = self
                                .teams
                                .iter_mut()
                                .flat_map(|team| team.channels.iter_mut())
                                .find(|channel| channel.id == thread_id)
                            {
                                channel.last_message = Some(message.clone());
                                if is_open {
                                    channel.is_message_read = Some(true);
                                    if self.window_focused {
                                        read_task =
                                            mark_read_task(access_tokens_arc.clone(), &tenant, thread_id);
                                    } else {
                                        self.read_on_focus = Some(thread_id);
                                    }
                                } else {
                                    channel.is_message_read = Some(false);
                                }
                            }
                        }

                        // The chat page keeps its own list up to date below
                        if is_incoming
                            && !matches!(self.page, Page::Chat(_, _))
                            && let Some(conversation_link) = &message.conversation_link
                        {
                            let chat_id = conversation_link.replace(
                                "https://notifications.skype.net/v1/users/ME/conversations/",
                                "",
                            );
                            if let Some(pos) = self.chats.iter().position(|chat| chat.id == chat_id) {
                                let mut chat = self.chats.remove(pos);
                                chat.is_read = Some(false);
                                chat.last_message = Some(message.clone());
                                self.chats.insert(0, chat);
                            }
                        }

                        match &self.page {
                            Page::Chat(current_chat_id, _) => {
                                let chat_id = message.conversation_link.clone().unwrap().replace(
                                    "https://notifications.skype.net/v1/users/ME/conversations/",
                                    "",
                                );

                                // Update conversations

                                let mut is_new = false;
                                if let Some(client_message_id) = &message.client_message_id
                                    && self.present_messages.contains(client_message_id)
                                {
                                    if let Some(conversation) =
                                        self.chat_conversations.get_mut(&chat_id)
                                    {
                                        if let Some(pos) = conversation.iter().position(|item| {
                                            item.client_message_id == message.client_message_id
                                        }) {
                                            conversation[pos] = message.clone();
                                            self.present_messages.remove(client_message_id);
                                        }
                                    }
                                } else if let Some(conversation) =
                                    self.chat_conversations.get_mut(&chat_id)
                                {
                                    if let Some(pos) =
                                        conversation.iter().position(|item| item.id == message.id)
                                    {
                                        conversation[pos] = message.clone();
                                    } else {
                                        conversation.insert(0, message.clone());
                                        is_new = true;
                                    }
                                }

                                if let Some(current_chat_id) = &current_chat_id {
                                    if let Some(pos) =
                                        self.chats.iter_mut().position(|chat| chat.id == chat_id)
                                    {
                                        let mut chat = self.chats.remove(pos);

                                        // Add notification, but not for edits and reactions

                                        if &chat_id != current_chat_id && is_incoming {
                                            chat.is_read = Some(false);
                                        }
                                        chat.last_message = Some(message.clone());

                                        // Move the chat to the top

                                        self.chats.insert(0, chat);
                                    }
                                }

                                // Clear  is typing timeouts

                                let user_id = message.from.unwrap();

                                if let Some(timeoutes) =
                                    self.users_typing_timeouts.get_mut(&chat_id)
                                {
                                    timeoutes.remove(&user_id);
                                }

                                // Tasks

                                let mut tasks = vec![];

                                if let Some(current_chat_id) = &current_chat_id {
                                    if &chat_id == current_chat_id {
                                        if is_new && is_incoming {
                                            tasks.push(self.follow_new_message(&chat_id));
                                        } else if self.is_at_latest() {
                                            tasks.push(snap_to_latest())
                                        }
                                        if !self.window_focused {
                                            self.read_on_focus = Some(chat_id);
                                            return Task::batch(tasks);
                                        }
                                        tasks.push(authed_task(
                                            access_tokens_arc,
                                            "https://ic3.teams.office.com/.default",
                                            &tenant,
                                            move |token| async move {
                                                let time = get_epoch_ms();
                                                let body = format!(
                                                    "{{\"consumptionhorizon\":\"{};{};{}\"}}",
                                                    time, time, time
                                                );
                                                // A failed read receipt shouldn't take anything down
                                                if let Err(e) = consumption_horizon(&token, &chat_id, body).await {
                                                    eprintln!("Failed to mark chat as read: {}", e);
                                                }
                                            },
                                            Message::DoNothing,
                                        ))
                                    }
                                }

                                return Task::batch(tasks);
                            }
                            Page::Team(_, _) | Page::ChannelInChats(_, _) => {
                                let message_link_data = message
                                    .conversation_link
                                    .clone()
                                    .unwrap()
                                    .replace(
                                    "https://notifications.skype.net/v1/users/ME/conversations/",
                                    "",
                                );

                                let message_link_parts: Vec<&str> =
                                    message_link_data.split(";").collect();

                                let channel_id = *message_link_parts.get(0).unwrap();

                                if !channel_id.contains("@thread.tacv")
                                    || channel_id.contains("48:threads")
                                {
                                    // If not a "team channel" conversation return.
                                    return Task::none();
                                }

                                if message_link_parts.get(1).is_none() {
                                    // Should't happpen, but just to be sure
                                    return Task::none();
                                }

                                let message_link_id =
                                    message_link_parts.get(1).unwrap().replace("messageid=", "");

                                // Check if it is a new post, post edit, new reply, reply edit

                                let mut reply_chain_exists = false;
                                let mut reply_chain_message_exists = false;
                                let mut refresh_channel = false;
                                let mut is_new_post = false;

                                if let Some(client_message_id) = &message.client_message_id
                                    && self.present_messages.contains(client_message_id)
                                {
                                    if let Some(conversation) =
                                        self.team_conversations.get_mut(channel_id)
                                    {
                                        for conversation in &mut conversation.reply_chains {
                                            for (pos, conversation_message) in
                                                conversation.messages.iter_mut().enumerate()
                                            {
                                                if conversation_message.client_message_id
                                                    == message.client_message_id
                                                {
                                                    // Edit
                                                    conversation.messages[pos] = message.clone();
                                                    self.present_messages.remove(client_message_id);

                                                    break;
                                                }
                                            }
                                        }
                                    }
                                } else if let Some(conversation) =
                                    self.team_conversations.get_mut(channel_id)
                                {
                                    for conversation in &mut conversation.reply_chains {
                                        if message_link_id == conversation.id {
                                            reply_chain_exists = true;

                                            for (pos, conversation_message) in
                                                conversation.messages.iter_mut().enumerate()
                                            {
                                                if conversation_message.id == message.id {
                                                    // Edit
                                                    conversation.messages[pos] = message.clone();
                                                    reply_chain_message_exists = true;
                                                    break;
                                                }
                                            }
                                        }
                                    }

                                    if !reply_chain_exists && message.id.as_deref() != Some(&message_link_id) {
                                        // A reply to a thread that isn't loaded. It isn't a post of its own: the
                                        // thread is now the most recently active, so the first page brings it.
                                        refresh_channel = true;
                                    } else if !reply_chain_exists {
                                        // New post
                                        is_new_post = true;
                                        conversation.reply_chains.insert(
                                            0,
                                            Conversation {
                                                messages: vec![message.clone()],
                                                container_id: message.id.clone().unwrap(),
                                                id: message.id.clone().unwrap(),
                                                latest_delivery_time: message
                                                    .original_arrival_time
                                                    .unwrap_or("n/a".to_string()),
                                            },
                                        );
                                    } else if !reply_chain_message_exists {
                                        // New reply
                                        for conversation in &mut conversation.reply_chains {
                                            if conversation.id == message_link_id {
                                                conversation.messages.insert(0, message.clone());
                                            }
                                        }
                                    }
                                }

                                let mut tasks = vec![read_task];
                                let team_id = self
                                    .teams
                                    .iter()
                                    .find(|team| team.channels.iter().any(|channel| channel.id == channel_id))
                                    .map(|team| team.id.clone());
                                if refresh_channel
                                    && let Some(team_id) = team_id
                                    && self.should_prefetch(channel_id)
                                {
                                    tasks.push(self.fetch_first_page(team_id, channel_id.to_string()));
                                }
                                // A reply stays with its thread, so only a new post lands at the bottom
                                let is_open = self.current_conversation_id().as_deref() == Some(channel_id);
                                if is_open && is_new_post && is_incoming {
                                    tasks.push(self.follow_new_message(channel_id));
                                } else if self.is_at_latest() {
                                    tasks.push(snap_to_latest());
                                }
                                return Task::batch(tasks);
                            }
                            _ => {}
                        }
                    }
                }

                Task::none()
            }
            Message::GotWSPresences(presences) => {
                for presence in presences.presence {
                    self.user_presences.insert(presence.mri.clone(), presence);
                }
                Task::none()
            }
            Message::TypingTimeoutFinished(chat_id, user_id) => {
                self.users_typing_timeouts
                    .get_mut(&chat_id)
                    .unwrap()
                    .remove(&user_id);
                Task::none()
            }

            // Meeting reminders
            Message::GotCalendarEvents(events) => {
                if let Some(events) = events {
                    self.calendar_events = events;
                }
                // Picks up meetings dismissed in other instances
                if let Some(on_disk) = get_cache::<DismissedMeetings>(DISMISSED_CACHE_FILE) {
                    calendar::merge_dismissed(&mut self.dismissed_meetings, on_disk, Utc::now());
                }
                Task::none()
            }
            Message::CalendarTick => {
                let mut activity = self.report_activity();
                // In case the websocket didn't say so
                if self.window_focused {
                    activity = Task::batch([activity, self.refresh_read_positions()]);
                }
                // Wall clock instead of Instant, so a refresh is due right after the Mac wakes up
                let now = Utc::now();
                if now - self.calendar_requested_at >= calendar::CALENDAR_REFRESH {
                    self.calendar_requested_at = now;
                    return Task::batch([activity, calendar_task(self.access_tokens.clone(), &self.tenant)]);
                }
                activity
            }
            Message::DismissMeetingReminder(key) => {
                self.dismiss_meeting(key);
                Task::none()
            }
            Message::JoinMeeting(key, url) => {
                self.dismiss_meeting(key);
                self.update(Message::LinkClicked(url))
            }

            // Other
            #[cfg(feature = "demo")]
            Message::Demo(event) => demo::shoot::update(event),
            Message::DoNothing(_) => Task::none(),
            Message::Join => {
                println!("Join message called!");
                Task::none()
            }
            Message::Hello(message) => {
                println!("Hello {message}");
                Task::none()
            }
        }
    }

    fn subscription(&self) -> Subscription<Message> {
        let mut subscriptions = vec![event::listen_with(app_event)];

        let data = WebsocketData {
            access_tokens: self.access_tokens.clone(),
            tenant: self.tenant.clone(),
        };

        // The demo build has no server to connect to
        if self.is_authorized && !cfg!(feature = "demo") {
            subscriptions.push(Subscription::run_with(data, websocket_builder).map(
                |response_type| match response_type {
                    WebsocketResponse::Connected(info) => Message::WSConnected(info),
                    WebsocketResponse::Message(value) => Message::GotWSMessage(value),
                    WebsocketResponse::Presences(value) => Message::GotWSPresences(value),
                    WebsocketResponse::ReadUpdate => Message::ReadUpdate,
                    WebsocketResponse::AuthExpired => Message::AuthExpired,
                    WebsocketResponse::Other(_value) => Message::DoNothing(()),
                },
            ));
        }
        if self.is_authorized {
            subscriptions.push(Subscription::run(notifications::clicks).map(Message::NotificationClicked));
            // Moves the banner's countdown along and refreshes the calendar when it's due
            subscriptions.push(iced::time::every(Duration::from_secs(30)).map(|_| Message::CalendarTick));
        }
        if self.page == Page::Login {
            subscriptions.push(iced::time::every(Duration::from_secs(2)).map(|_| Message::CheckLoginCache));
        }
        // macOS can switch on its own at sunset, while the window has focus
        if self.settings.appearance == Appearance::System {
            subscriptions.push(iced::time::every(Duration::from_secs(60)).map(|_| Message::CheckSystemAppearance));
        }

        Subscription::batch(subscriptions)
    }

    // The default theming system is not used, except for the background and the default text color
    fn theme(&self) -> Theme {
        let custom_palette = iced::theme::palette::Palette {
            background: self.theme.colors.background,
            // Text that doesn't set its own color
            text: self.theme.colors.text,
            primary: Color {
                r: 1.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            },
            success: Color {
                r: 1.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            },
            danger: Color {
                r: 1.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            },
            warning: Color {
                r: 1.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            },
        };

        Theme::custom(self.theme.name.label().to_string(), custom_palette)
    }
}

pub fn main() -> iced::Result {
    #[cfg(not(feature = "demo"))]
    utils::migrate_legacy_dirs();
    #[cfg(feature = "demo")]
    demo::prepare();
    iced::application(Counter::new, Counter::update, Counter::view)
        .window(window::Settings {
            size: Size {
                width: WINDOW_WIDTH,
                height: WINDOW_HEIGHT,
            },
            // Hides the title bar so the top bar can take its place, keeping the window buttons
            #[cfg(target_os = "macos")]
            platform_specific: window::settings::PlatformSpecific {
                title_hidden: true,
                titlebar_transparent: true,
                fullsize_content_view: true,
            },
            ..Default::default()
        })
        .settings(iced::Settings { default_text_size: style::TEXT_SIZE.into(), ..Default::default() })
        .subscription(Counter::subscription)
        .theme(Counter::theme)
        .scale_factor(|state: &Counter| state.zoom)
        .font(include_bytes!("../resources/CrewsInter-Regular.ttf").as_slice())
        .font(include_bytes!("../resources/CrewsInter-Medium.ttf").as_slice())
        .font(include_bytes!("../resources/CrewsInter-SemiBold.ttf").as_slice())
        .font(include_bytes!("../resources/CrewsInter-Bold.ttf").as_slice())
        .font(include_bytes!("../resources/CrewsInter-Italic.ttf").as_slice())
        .font(include_bytes!("../resources/CrewsInter-BoldItalic.ttf").as_slice())
        .default_font(style::FONT)
        .title(window_title())
        .run()
}

// Debug builds add the git branch, so instances run from different worktrees can be told apart.
fn window_title() -> &'static str {
    if !cfg!(debug_assertions) {
        return "Crews";
    }
    let branch = std::process::Command::new("git")
        .args(["rev-parse", "--abbrev-ref", "HEAD"])
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string());
    match branch {
        Some(branch) => Box::leak(format!("Crews (dev: {})", branch).into_boxed_str()),
        None => "Crews (dev)",
    }
}

#[cfg(test)]
mod tests {
    use super::send_error_text;

    #[test]
    fn send_errors_say_what_failed_without_the_response() {
        let acl = r#"Status code: 403 Forbidden, Response body: {"errorCode":209,"message":"{\"subCode\":\"AclCheckFailed\",\"details\":\"Member role User does not have the desired capability NewPost, it is disabled by capability override.\"}"}"#;
        assert_eq!(send_error_text(acl), "Couldn't send: this channel only allows replies, not new posts");
        assert_eq!(
            send_error_text("Failed to upload report.pdf: Status code: 507 Insufficient Storage, Response body: {}"),
            "Couldn't send: failed to upload report.pdf"
        );
        assert_eq!(send_error_text("error sending request for url"), "Couldn't send the message");
    }
}
