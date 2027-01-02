// Expands demo/org.json, a short description of a made-up organization, into what the Teams and
// Graph APIs return for it. The values are built as the JSON those services send and parsed with
// the real types, so the demo exercises the same deserializers and the same rendering as live data.

use crate::api::{
    CalendarView, Chat, Conversation, Conversations, Message, Profile, Team, TeamConversations,
    UserDetails,
};
use crate::self_chat;
use crate::websockets::Presences;
use chrono::{DateTime, Duration, SecondsFormat, Utc};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::LazyLock;
use xxhash_rust::xxh3::xxh3_64;

pub const TENANT_ID: &str = "4f1c2a9e-0d5b-4c3e-9a71-6b2d8e0f3c15";
const CONVERSATION_PREFIX: &str = "https://notifications.skype.net/v1/users/ME/conversations/";
// Inline images point at Teams' media service like real ones; the demo api serves these from disk
const IMAGE_URL_PREFIX: &str = "https://eu-api.asm.skype.com/v1/objects/0-weu-d1-demo-";
const IMAGE_URL_SUFFIX: &str = "/views/imgo";
const NOTIFICATIONS_THREAD: &str = "48:notifications";

pub fn data_dir() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/demo"))
}

// Built once, at the first request, so every "minutes ago" counts from the same launch time
pub static FIXTURES: LazyLock<Fixtures> = LazyLock::new(|| {
    let text = std::fs::read_to_string(data_dir().join("org.json")).expect("demo/org.json is missing");
    let org: Org = serde_json::from_str(&text).expect("demo/org.json is invalid");
    Fixtures::build(&org, Utc::now())
});

// ---- What demo/org.json describes ----

#[derive(Deserialize)]
struct Org {
    company: String,
    domain: String,
    me: String,
    people: Vec<Person>,
    #[serde(default)]
    bots: Vec<Bot>,
    chats: Vec<ChatSpec>,
    teams: Vec<TeamSpec>,
    meeting: Option<MeetingSpec>,
}

#[derive(Deserialize)]
struct Person {
    id: String,
    name: String,
    title: String,
    // Only for someone from another organization
    company: Option<String>,
    presence: String,
}

#[derive(Deserialize)]
struct Bot {
    id: String,
    name: String,
}

#[derive(Deserialize)]
struct ChatSpec {
    key: String,
    title: Option<String>,
    members: Vec<String>,
    #[serde(default)]
    unread: bool,
    messages: Vec<MessageSpec>,
}

#[derive(Deserialize)]
struct TeamSpec {
    key: String,
    name: String,
    channels: Vec<ChannelSpec>,
}

#[derive(Deserialize)]
struct ChannelSpec {
    key: String,
    name: String,
    threads: Vec<ThreadSpec>,
}

#[derive(Deserialize)]
struct ThreadSpec {
    subject: Option<String>,
    // A card file in demo/cards, posted as the thread's first message
    card: Option<String>,
    messages: Vec<MessageSpec>,
}

#[derive(Deserialize)]
struct MessageSpec {
    from: String,
    ago: i64, // Minutes before launch
    #[serde(default)]
    html: String,
    // Index of the message in the same chat this one quotes
    reply_to: Option<usize>,
    #[serde(default)]
    reactions: HashMap<String, Vec<String>>,
}

#[derive(Deserialize)]
struct MeetingSpec {
    subject: String,
    in_minutes: i64,
    length_minutes: i64,
}

// ---- What the demo api serves ----

pub struct Fixtures {
    pub me: Profile,
    pub users: HashMap<String, Profile>,
    pub details: UserDetails,
    // Newest first, as the chat service returns them
    pub chat_messages: HashMap<String, Vec<Message>>,
    pub channel_threads: HashMap<String, TeamConversations>,
    pub presences: Presences,
    pub calendar: CalendarView,
    // Avatar file in demo/avatars by user id, and by team group id
    pub avatars: HashMap<String, String>,
    // Ids by the keys demo/org.json gives them, for the screenshot scenes
    chat_ids: HashMap<String, String>,
    channel_ids: HashMap<(String, String), (String, String)>,
}

impl Fixtures {
    pub fn chat_id(&self, key: &str) -> String {
        self.chat_ids.get(key).cloned().unwrap_or_else(|| panic!("no chat {key} in demo/org.json"))
    }

    // The team's and the channel's id
    pub fn channel_ids(&self, team: &str, channel: &str) -> (String, String) {
        self.channel_ids
            .get(&(team.to_string(), channel.to_string()))
            .cloned()
            .unwrap_or_else(|| panic!("no channel {team}/{channel} in demo/org.json"))
    }

    pub fn conversations(&self, thread_id: &str) -> Conversations {
        let messages = if thread_id == NOTIFICATIONS_THREAD {
            self.activities()
        } else {
            self.chat_messages.get(thread_id).cloned().unwrap_or_default()
        };
        Conversations { messages }
    }

    // What the chat service returns for thread;messageid=<id>: the reply chain with that root in a
    // channel, the message itself in a chat
    pub fn conversation_at(&self, thread_id: &str, message_id: u64) -> Conversations {
        let id = message_id.to_string();
        let messages = match self.channel_threads.get(thread_id) {
            Some(threads) => threads
                .reply_chains
                .iter()
                .find(|thread| thread.id == id)
                .map(|thread| thread.messages.clone())
                .unwrap_or_default(),
            None => self
                .chat_messages
                .get(thread_id)
                .into_iter()
                .flatten()
                .filter(|message| message.id.as_deref() == Some(id.as_str()))
                .cloned()
                .collect(),
        };
        Conversations { messages }
    }

    pub fn image_path(url: &str) -> Option<PathBuf> {
        let name = url.strip_prefix(IMAGE_URL_PREFIX)?.strip_suffix(IMAGE_URL_SUFFIX)?;
        // Only plain file names, never a path out of the folder
        (!name.contains('/') && !name.contains("..")).then(|| data_dir().join("images").join(name))
    }

    fn activities(&self) -> Vec<Message> {
        let me = mri(&self.me.id);
        let mut activities = Vec::new();
        for (thread_id, messages) in &self.chat_messages {
            for message in messages {
                let props = message.properties.as_ref();
                let mentions_me = props
                    .and_then(|props| props.mentions.as_ref())
                    .is_some_and(|mentions| mentions.iter().any(|mention| mention.mri == me));
                if mentions_me {
                    activities.push(activity(thread_id, message, message.from.as_deref().unwrap_or(""), "mention", None, &self.me.id));
                }
                if message.from.as_deref() == Some(me.as_str()) {
                    for emotion in props.and_then(|props| props.emotions.as_ref()).into_iter().flatten() {
                        for user in &emotion.users {
                            activities.push(activity(thread_id, message, &user.mri, "reactionInChat", Some(&emotion.key), &self.me.id));
                        }
                    }
                }
            }
        }
        activities.sort_by(|a, b| b.original_arrival_time.cmp(&a.original_arrival_time));
        activities
    }

    fn build(org: &Org, now: DateTime<Utc>) -> Self {
        let ids: HashMap<&str, String> = org.people.iter().map(|p| (p.id.as_str(), user_id(&p.id))).collect();
        let mut senders: HashMap<&str, (String, String)> = org
            .people
            .iter()
            .map(|p| (p.id.as_str(), (mri(&ids[p.id.as_str()]), p.name.clone())))
            .collect();
        for bot in &org.bots {
            senders.insert(&bot.id, (format!("28:{}", user_id(&bot.id)), bot.name.clone()));
        }
        let ctx = Context { org, ids: &ids, senders: &senders, now };

        let users: HashMap<String, Profile> = org
            .people
            .iter()
            .map(|person| {
                let (given, surname) = person.name.split_once(' ').unwrap_or((&person.name, ""));
                let mail = format!("{}@{}", person.id, org.domain);
                let profile: Profile = parse(json!({
                    "id": ids[person.id.as_str()],
                    "displayName": person.name,
                    "givenName": given,
                    "surname": surname,
                    "jobTitle": person.title,
                    "mail": mail,
                    "userPrincipalName": mail,
                    "companyName": person.company.as_ref().unwrap_or(&org.company),
                    "isShortProfile": person.company.is_some(),
                    "officeLocation": "Lisbon",
                }));
                (profile.id.clone(), profile)
            })
            .collect();
        let me = users[&ids[org.me.as_str()]].clone();

        let mut avatars: HashMap<String, String> =
            org.people.iter().map(|p| (ids[p.id.as_str()].clone(), format!("{}.png", p.id))).collect();

        let mut chat_messages = HashMap::new();
        let mut chat_ids = HashMap::new();
        let mut channel_ids = HashMap::new();
        let chats: Vec<Chat> = org
            .chats
            .iter()
            .map(|spec| {
                let one_on_one = spec.members.len() == 2 && spec.title.is_none();
                let id = if one_on_one {
                    let mut pair: Vec<&str> = spec.members.iter().map(|m| ids[m.as_str()].as_str()).collect();
                    pair.sort();
                    format!("19:{}_{}@unq.gbl.spaces", pair[0], pair[1])
                } else if spec.members == [org.me.as_str()] {
                    self_chat::ID.to_string()
                } else {
                    format!("19:{:016x}@thread.v2", xxh3_64(spec.key.as_bytes()))
                };
                let messages = ctx.messages(&id, &spec.messages, None);
                let last = messages.first().cloned();
                chat_messages.insert(id.clone(), messages);
                chat_ids.insert(spec.key.clone(), id.clone());
                parse(json!({
                    "id": id,
                    "members": spec.members.iter().map(|m| json!({
                        "mri": mri(&ids[m.as_str()]),
                        "objectId": ids[m.as_str()],
                        "role": "Admin",
                    })).collect::<Vec<_>>(),
                    "isRead": !spec.unread,
                    "isOneOnOne": one_on_one,
                    "title": spec.title,
                    "lastMessage": last,
                    "isLastMessageFromMe": last.as_ref().and_then(|m| m.from.clone()) == Some(mri(&me.id)),
                    "chatType": "chat",
                    "createdAt": time(now, 60 * 24 * 90),
                    "hidden": false,
                    "tenantId": TENANT_ID,
                }))
            })
            // Like Teams, which has it but doesn't list it
            .filter(|chat: &Chat| !self_chat::is_self_chat(chat))
            .collect();

        let mut channel_threads = HashMap::new();
        let teams: Vec<Team> = org
            .teams
            .iter()
            .map(|spec| {
                let team_id = format!("19:{:016x}@thread.tacv2", xxh3_64(spec.key.as_bytes()));
                let group_id = user_id(&format!("team-{}", spec.key));
                avatars.insert(group_id.clone(), format!("team-{}.png", spec.key));
                let channels: Vec<Value> = spec
                    .channels
                    .iter()
                    .map(|channel| {
                        // The General channel has the team's id
                        let general = channel.key == "general";
                        let channel_id = if general {
                            team_id.clone()
                        } else {
                            format!("19:{:016x}@thread.tacv2", xxh3_64(format!("{}/{}", spec.key, channel.key).as_bytes()))
                        };
                        channel_ids.insert((spec.key.clone(), channel.key.clone()), (team_id.clone(), channel_id.clone()));
                        let threads = ctx.threads(&channel_id, &channel.threads);
                        let last = threads
                            .iter()
                            .flat_map(|thread| thread.messages.first())
                            .max_by(|a, b| a.original_arrival_time.cmp(&b.original_arrival_time))
                            .cloned();
                        channel_threads.insert(
                            channel_id.clone(),
                            TeamConversations { reply_chains: threads, continuation_token: None, has_more: Some(false), older_loaded: false },
                        );
                        json!({
                            "id": channel_id,
                            "displayName": channel.name,
                            "isMessageRead": true,
                            "isMuted": false,
                            "isFavorite": true,
                            "lastMessage": last,
                            "isGeneral": general,
                            "memberRole": 2,
                        })
                    })
                    .collect();
                parse(json!({
                    "id": team_id,
                    "channels": channels,
                    "teamSiteInformation": { "groupId": group_id },
                    "displayName": spec.name,
                    "pictureETag": format!("demo-{}", spec.key),
                    "tenantId": TENANT_ID,
                    "memberRole": 2,
                }))
            })
            .collect();

        let presences = parse(json!({
            "presence": org.people.iter().map(|person| json!({
                "mri": mri(&ids[person.id.as_str()]),
                "etag": "1",
                "presence": {
                    "availability": if person.presence == "OutOfOffice" { "Offline" } else { person.presence.as_str() },
                    "activity": person.presence,
                },
            })).collect::<Vec<_>>(),
            "isSnapshot": true,
        }));

        let calendar = parse(json!({
            "value": org.meeting.iter().map(|meeting| {
                let start = now + Duration::minutes(meeting.in_minutes);
                let end = start + Duration::minutes(meeting.length_minutes);
                json!({
                    "id": "demo-meeting",
                    "subject": meeting.subject,
                    "start": { "dateTime": start.format("%Y-%m-%dT%H:%M:%S%.6f").to_string(), "timeZone": "UTC" },
                    "end": { "dateTime": end.format("%Y-%m-%dT%H:%M:%S%.6f").to_string(), "timeZone": "UTC" },
                    "isAllDay": false,
                    "isCancelled": false,
                    "showAs": "busy",
                    "responseStatus": { "response": "accepted" },
                    "onlineMeeting": { "joinUrl": "https://teams.microsoft.com/l/meetup-join/demo" },
                    "location": { "displayName": "Microsoft Teams Meeting" },
                })
            }).collect::<Vec<_>>(),
        }));

        Fixtures {
            me,
            users,
            details: UserDetails { teams, chats },
            chat_messages,
            channel_threads,
            presences,
            calendar,
            avatars,
            chat_ids,
            channel_ids,
        }
    }
}

struct Context<'a> {
    org: &'a Org,
    ids: &'a HashMap<&'a str, String>,
    senders: &'a HashMap<&'a str, (String, String)>,
    now: DateTime<Utc>,
}

impl Context<'_> {
    // Oldest first in, newest first out, as the chat service returns them
    fn threads(&self, channel_id: &str, threads: &[ThreadSpec]) -> Vec<Conversation> {
        threads
            .iter()
            .rev()
            .map(|thread| {
                let messages = self.messages(channel_id, &thread.messages, Some(thread));
                // The root is the oldest message, and its id is the thread's
                let root = messages.last().and_then(|m| m.id.clone()).unwrap_or_default();
                let latest = messages.first().and_then(|m| m.original_arrival_time.clone()).unwrap_or_default();
                Conversation {
                    messages: messages
                        .into_iter()
                        .map(|mut message| {
                            message.conversation_link = Some(format!("{CONVERSATION_PREFIX}{channel_id};messageid={root}"));
                            message
                        })
                        .collect(),
                    container_id: channel_id.to_string(),
                    id: root,
                    latest_delivery_time: latest,
                }
            })
            .collect()
    }

    // Oldest first in, newest first out
    fn messages(&self, thread_id: &str, specs: &[MessageSpec], thread: Option<&ThreadSpec>) -> Vec<Message> {
        let mut built: Vec<Value> = Vec::new();
        for (index, spec) in specs.iter().enumerate() {
            let at = self.now - Duration::minutes(spec.ago);
            // Distinct ids even for messages sent the same minute
            let id = (at.timestamp_millis() + index as i64).to_string();
            let (from, name) = self.senders.get(spec.from.as_str()).cloned().expect("unknown sender in demo/org.json");
            let (html, mentions) = self.expand(&spec.html);
            let quote = spec.reply_to.and_then(|i| built.get(i)).map(quote_html).unwrap_or_default();
            let card = thread.and_then(|t| t.card.as_ref()).filter(|_| index == 0);
            let mut properties = json!({
                "emotions": spec.reactions.iter().map(|(key, people)| json!({
                    "key": key,
                    "users": people.iter().map(|p| json!({
                        "mri": self.senders[p.as_str()].0,
                        "time": at.timestamp_millis() + 60_000,
                        "value": (at.timestamp_millis() + 60_000).to_string(),
                    })).collect::<Vec<_>>(),
                })).collect::<Vec<_>>(),
            });
            if !mentions.is_empty() {
                properties["mentions"] = Value::Array(mentions);
            }
            if let Some(subject) = thread.and_then(|t| t.subject.as_ref()).filter(|_| index == 0) {
                properties["subject"] = json!(subject);
            }
            let (message_type, content) = match card {
                Some(file) => {
                    let text = std::fs::read_to_string(data_dir().join("cards").join(file)).expect("demo card is missing");
                    let activity: Value = serde_json::from_str(&text).expect("demo card is invalid");
                    ("RichText/Media_Card", crate::cards::envelope::encode(&activity))
                }
                None => ("RichText/Html", format!("{quote}{html}")),
            };
            built.push(json!({
                "id": id,
                "clientmessageid": format!("{id}1"),
                "from": from,
                "imdisplayname": name,
                "messagetype": message_type,
                "content": content,
                "composetime": iso(at),
                "originalarrivaltime": iso(at),
                "conversationLink": format!("{CONVERSATION_PREFIX}{thread_id}"),
                "properties": properties,
            }));
        }
        built.into_iter().rev().map(parse).collect()
    }

    // @{person} becomes a mention and {image:file} an inline image
    fn expand(&self, html: &str) -> (String, Vec<Value>) {
        let mut out = String::new();
        let mut mentions = Vec::new();
        let mut rest = html;
        while let Some(start) = rest.find('{') {
            let Some(end) = rest[start..].find('}').map(|end| start + end) else { break };
            let token = &rest[start + 1..end];
            let mention = rest[..start].ends_with('@');
            if mention {
                out.push_str(&rest[..start - 1]);
                let person = self.org.people.iter().find(|p| p.id == token).expect("unknown mention in demo/org.json");
                let item = mentions.len();
                out.push_str(&format!(
                    r#"<span itemscope="" itemtype="http://schema.skype.com/Mention" itemid="{item}">{}</span>"#,
                    person.name
                ));
                mentions.push(json!({
                    "@type": "http://schema.skype.com/Mention",
                    "itemid": item,
                    "mri": mri(&self.ids[token]),
                    "mentionType": "person",
                    "displayName": person.name,
                }));
            } else if let Some(file) = token.strip_prefix("image:") {
                out.push_str(&rest[..start]);
                let (width, height) = image::image_dimensions(data_dir().join("images").join(file)).unwrap_or((800, 450));
                // A little under half size: the files are drawn for a 2x screen, and a chat has
                // other messages to show beside them
                out.push_str(&format!(
                    r#"<img itemscope="" itemtype="http://schema.skype.com/AMSImage" src="{IMAGE_URL_PREFIX}{file}{IMAGE_URL_SUFFIX}" width="{}" height="{}">"#,
                    width * 9 / 20,
                    height * 9 / 20
                ));
            } else {
                out.push_str(&rest[..=end]);
            }
            rest = &rest[end + 1..];
        }
        out.push_str(rest);
        (out, mentions)
    }
}

fn quote_html(message: &Value) -> String {
    let id = message["id"].as_str().unwrap_or_default();
    let preview: String = scraper::Html::parse_fragment(message["content"].as_str().unwrap_or_default())
        .root_element()
        .text()
        .collect();
    format!(
        r#"<blockquote itemscope="" itemtype="http://schema.skype.com/Reply" itemid="{id}"><strong itemprop="mri" itemid="{}">{}</strong><span itemprop="time" itemid="{id}"></span><p itemprop="preview">{}</p></blockquote>"#,
        message["from"].as_str().unwrap_or_default(),
        message["imdisplayname"].as_str().unwrap_or_default(),
        preview.trim(),
    )
}

fn activity(thread_id: &str, message: &Message, actor_mri: &str, kind: &str, reaction: Option<&str>, me: &str) -> Message {
    let source_id: u64 = message.id.as_deref().and_then(|id| id.parse().ok()).unwrap_or_default();
    let preview: String = scraper::Html::parse_fragment(message.content.as_deref().unwrap_or_default())
        .root_element()
        .text()
        .collect();
    let when = message.original_arrival_time.clone().unwrap_or_default();
    let activity_id = source_id + xxh3_64(actor_mri.as_bytes()) % 1000;
    parse(json!({
        "id": activity_id.to_string(),
        "from": actor_mri,
        "messagetype": "Text",
        "content": "",
        "composetime": when,
        "originalarrivaltime": when,
        "conversationLink": format!("{CONVERSATION_PREFIX}{NOTIFICATIONS_THREAD}"),
        "properties": {
            "activity": {
                "activityType": kind,
                "activitySubtype": reaction,
                "activityTimestamp": when,
                "activityId": activity_id,
                "sourceMessageId": source_id,
                "sourceUserId": actor_mri,
                "targetUserId": mri(me),
                "sourceThreadId": thread_id,
                "messagePreview": preview.trim(),
                "messagePreviewTemplateOption": "",
                "sourceThreadIsPrivateChannel": "false",
                "activityContext": {},
            },
        },
    }))
}

fn parse<T: DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("demo fixture doesn't match the API types")
}

// A stable, made-up object id for a person, bot or team
fn user_id(key: &str) -> String {
    let hash = xxh3_64(key.as_bytes());
    format!("{:08x}-{:04x}-4{:03x}-8{:03x}-{:012x}", hash >> 32, hash & 0xffff, (hash >> 16) & 0xfff, (hash >> 4) & 0xfff, hash & 0xffff_ffff_ffff)
}

fn mri(user_id: &str) -> String {
    format!("8:orgid:{user_id}")
}

fn iso(at: DateTime<Utc>) -> String {
    at.to_rfc3339_opts(SecondsFormat::Millis, true)
}

fn time(now: DateTime<Utc>, minutes_ago: i64) -> String {
    iso(now - Duration::minutes(minutes_ago))
}

#[cfg(test)]
mod tests {
    use super::*;

    // Every sender, mention, reply and card in demo/org.json resolves, and the derived parts exist
    #[test]
    fn org_json_expands() {
        let fixtures = &*FIXTURES;
        let release = fixtures.chat_id("release");
        let messages = &fixtures.conversations(&release).messages;
        assert!(messages.iter().any(|m| m.content.as_deref().is_some_and(|c| c.contains("schema.skype.com/Reply"))));
        assert!(messages.iter().any(|m| m.content.as_deref().is_some_and(|c| c.contains("AMSImage"))));
        assert!(!fixtures.conversations(NOTIFICATIONS_THREAD).messages.is_empty());
        let (_, releases) = fixtures.channel_ids("platform", "releases");
        let threads = &fixtures.channel_threads[&releases].reply_chains;
        assert!(threads.iter().any(|t| t.messages.iter().any(|m| m.message_type.as_deref() == Some("RichText/Media_Card"))));
        // Newest thread first, as the chat service sends them
        assert!(threads[0].latest_delivery_time > threads[threads.len() - 1].latest_delivery_time);
        assert_eq!(fixtures.calendar.value.len(), 1);
    }
}
