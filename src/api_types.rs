use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use std::str::FromStr;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct AccessToken {
    pub value: String,
    pub expires: u64,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TeamSiteInformation {
    pub group_id: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Channel {
    pub id: String,
    pub display_name: String,
    pub is_message_read: Option<bool>,
    pub is_muted: Option<bool>,
    // False for a channel hidden in Teams ("Hide" clears it), and for ones it doesn't show by default
    pub is_favorite: Option<bool>,
    pub last_message: Option<Message>,
    pub is_shared: Option<bool>,
    pub tenant_id: Option<String>,
    // Who may write here, see posting.rs
    pub is_general: Option<bool>,
    pub is_archived: Option<bool>,
    pub is_moderator: Option<bool>,
    pub member_role: Option<u64>,
    pub channel_settings: Option<ChannelSettings>,
}

// Set on channels with moderation on
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ChannelSettings {
    pub channel_post_permissions: Option<u64>,
    pub channel_reply_permissions: Option<u64>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TeamSettings {
    pub general_channel_posting: Option<u64>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Team {
    pub id: String,
    pub channels: Vec<Channel>,
    pub smtp_address: Option<String>,
    pub team_site_information: TeamSiteInformation,
    pub display_name: String,
    #[serde(deserialize_with = "trim_quotes")]
    pub picture_e_tag: Option<String>, // In some small cases this is not set
    pub tenant_id: Option<String>,
    // Who may write here, see posting.rs
    pub is_archived: Option<bool>,
    pub member_role: Option<u64>,
    pub team_settings: Option<TeamSettings>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct File {
    pub version: Option<i64>,
    pub id: Option<String>,
    pub base_url: Option<String>,
    #[serde(rename = "type")]
    pub title: Option<String>,
    pub object_url: Option<String>,
    #[serde(rename = "itemid")]
    pub item_id: Option<String>,
    pub file_name: Option<String>,
    pub file_type: Option<String>,
    pub file_info: FileInfo,
    // A picture Teams made of an image file, stored with the inline images. Files sent from Crews
    // carry an empty one.
    #[serde(default, deserialize_with = "lenient_file_preview")]
    pub file_preview: Option<FilePreview>,
    // Everything else Teams keeps about the file, for an edit to send the file back as it came
    #[serde(flatten)]
    pub rest: serde_json::Map<String, Value>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FilePreview {
    pub preview_url: Option<String>,
    #[serde(default, deserialize_with = "lenient_size")]
    pub preview_width: Option<u32>,
    #[serde(default, deserialize_with = "lenient_size")]
    pub preview_height: Option<u32>,
}

// Teams doesn't document filePreview: anything unexpected in it means no preview, never a message
// (and with it the whole page of messages) that can't be read
fn lenient_file_preview<'de, D>(deserializer: D) -> Result<Option<FilePreview>, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Value::deserialize(deserializer)?;
    Ok(serde_json::from_value(value).ok())
}

// A size as a number, a float or a string; anything else is no size
fn lenient_size<'de, D>(deserializer: D) -> Result<Option<u32>, D::Error>
where
    D: Deserializer<'de>,
{
    let size = match Value::deserialize(deserializer)? {
        Value::Number(number) => number.as_f64(),
        Value::String(text) => text.trim().parse::<f64>().ok(),
        _ => None,
    };
    Ok(size.filter(|size| size.is_finite() && *size >= 1.0 && *size <= u32::MAX as f64).map(|size| size as u32))
}

// Where an image file's picture is and how big it is, to show it like an inline image
#[derive(Debug, Clone, PartialEq)]
pub struct ImagePreview {
    pub url: String,
    pub size: Option<(f32, f32)>,
}

impl File {
    // The picture to show in place of the file chip: only for image files, and only from Teams'
    // media service, the one host the skype token may go to
    pub fn image_preview(&self) -> Option<ImagePreview> {
        let name = self.file_name.as_deref().unwrap_or_default();
        if !crate::attachments::is_image_file(std::path::Path::new(name)) {
            return None;
        }
        let preview = self.file_preview.as_ref()?;
        let url = preview.preview_url.as_deref().filter(|url| crate::api::is_teams_media_url(url))?;
        let size = match (preview.preview_width, preview.preview_height) {
            (Some(width), Some(height)) if width > 0 && height > 0 => Some((width as f32, height as f32)),
            _ => None,
        };
        Some(ImagePreview { url: url.to_string(), size })
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FileInfo {
    pub item_id: Option<String>,
    pub file_url: Option<String>,
    pub site_url: Option<String>,
    pub server_relative_url: Option<String>,
    pub share_url: Option<String>,
    pub share_id: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EmotionUser {
    pub mri: String,
    pub time: u64,
    pub value: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Emotion {
    pub key: String,
    pub users: Vec<EmotionUser>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ActivityContext {
    pub teams_app_id: Option<String>,
    pub location: Option<String>,
    pub template_parameter: Option<String>,
    pub entitlement_search_locations: Option<String>,
    pub attributed_to_actor: Option<String>,
    pub attributed_to_actor_id: Option<String>,
    #[serde(rename = "AggregationId")]
    pub aggregation_id: Option<String>,
    #[serde(rename = "WebhookCorrelationId")]
    pub webhook_correlation_id: Option<String>,
    #[serde(rename = "ClumpId")]
    pub clump_id: Option<String>,
    #[serde(rename = "ClumpType")]
    pub clump_type: Option<String>,
    #[serde(rename = "ClumpTitle")]
    pub clump_title: Option<String>,
    pub activity_version: Option<String>,
    pub activity_processing_latency: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Activity {
    pub activity_type: String,
    pub activity_subtype: Option<String>,
    pub activity_timestamp: String,
    #[serde(deserialize_with = "u64_or_float_to_u64")]
    pub activity_id: u64,
    pub source_message_id: u64,
    pub source_reply_chain_id: Option<u64>,
    pub source_user_id: String,
    pub source_user_im_display_name: Option<String>,
    pub target_user_id: String,
    pub source_thread_id: String,
    pub message_preview: String,
    pub message_preview_template_option: String,
    pub source_thread_topic: Option<String>,
    pub source_thread_roster_non_bot_member_count: Option<u64>,
    #[serde(deserialize_with = "string_to_bool")]
    pub source_thread_is_private_channel: bool,
    pub activity_context: ActivityContext,
}

// One of a message's mentions, which its HTML points at by itemid
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MentionEntry {
    pub itemid: String,
    pub mri: String,
    pub mention_type: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MessageProperties {
    #[serde(default)]
    #[serde(deserialize_with = "deserialize_mentions")]
    pub mentions: Option<Vec<MentionEntry>>,
    #[serde(default)]
    #[serde(deserialize_with = "string_to_i64")]
    pub edittime: i64,
    pub subject: Option<String>,
    #[serde(default)]
    #[serde(deserialize_with = "deserialize_files")]
    pub files: Option<Vec<File>>, // is string that should be parsed to vec of File
    #[serde(default)]
    #[serde(deserialize_with = "deserialize_cards")]
    pub cards: Option<Vec<Card>>,
    #[serde(default)]
    #[serde(deserialize_with = "string_to_i64")]
    pub deletetime: i64,
    #[serde(default)]
    #[serde(deserialize_with = "string_to_bool")]
    pub systemdelete: bool,
    pub title: Option<String>,
    pub emotions: Option<Vec<Emotion>>,
    #[serde(default)]
    #[serde(rename = "isread")]
    #[serde(deserialize_with = "string_to_option_bool")]
    pub is_read: Option<bool>,
    pub activity: Option<Activity>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CardContentButton {
    #[serde(rename = "type")]
    pub button_type: String,
    pub title: String,
    pub value: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CardContent {
    pub text: Option<String>,
    pub component_url: Option<String>,
    pub source_type: Option<String>,
    pub buttons: Option<Vec<CardContentButton>>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Card {
    pub app_id: Option<String>,
    pub app_name: Option<String>,
    pub app_icon: Option<String>,
    pub card_client_id: String,
    pub content: CardContent,
    pub content_type: String,
    pub preview_hidden: Option<bool>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    pub content: Option<String>,
    #[serde(alias = "clientmessageid")]
    pub client_message_id: Option<String>,
    #[serde(deserialize_with = "strip_url")]
    // In some cases the id is displayed as a contacts url, https://teams.microsoft.com/api/chatsvc/<region>/v1/users/ME/contacts/8:orgid:<user id>
    pub from: Option<String>,
    #[serde(alias = "imdisplayname")]
    pub im_display_name: Option<String>,
    #[serde(alias = "messagetype")]
    pub message_type: Option<String>,
    pub properties: Option<MessageProperties>,
    pub compose_time: Option<String>,
    #[serde(alias = "originalarrivaltime")]
    pub original_arrival_time: Option<String>,
    pub conversation_link: Option<String>,
    pub id: Option<String>,
    pub container_id: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Conversation {
    pub messages: Vec<Message>,
    pub container_id: String,
    pub id: String,
    pub latest_delivery_time: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Conversations {
    pub messages: Vec<Message>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TeamConversations {
    pub reply_chains: Vec<Conversation>,
    // The cursor to the next 20 older reply chains, while hasMore is true
    pub continuation_token: Option<String>,
    pub has_more: Option<bool>,
    // Set once an older page was added, so refreshing the first page keeps the cursor
    #[serde(skip)]
    pub older_loaded: bool,
}
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ChatMember {
    pub is_muted: Option<bool>,
    pub mri: String,
    pub object_id: Option<String>,
    pub role: Option<String>,
    pub is_identity_masked: Option<bool>,
    // Only set for members of another tenant
    pub tenant_id: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RelationshipState {
    // A message request from outside the organization, waiting to be accepted
    pub in_quarantine: Option<bool>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Chat {
    pub id: String,
    pub members: Vec<ChatMember>,
    pub is_read: Option<bool>,
    pub is_high_importance: Option<bool>,
    pub is_one_on_one: Option<bool>,
    pub is_conversation_deleted: Option<bool>,
    pub is_external: Option<bool>,
    pub is_messaging_disabled: Option<bool>,
    pub is_disabled: Option<bool>,
    pub title: Option<String>,
    pub last_message: Option<Message>,
    pub is_last_message_from_me: Option<bool>,
    pub chat_sub_type: Option<u64>,
    pub last_join_at: Option<String>,
    pub created_at: Option<String>,
    pub creator: Option<String>,
    pub hidden: Option<bool>,
    pub added_by: Option<String>,
    pub chat_type: Option<String>,
    pub picture: Option<String>,
    // The tenant hosting the chat, and the one of whoever added me to it
    pub tenant_id: Option<String>,
    pub added_by_tenant_id: Option<String>,
    // Non zero for chats with Skype or other consumer accounts
    pub interop_type: Option<u64>,
    pub is_sms_thread: Option<bool>,
    pub relationship_state: Option<RelationshipState>,
    // When I blocked the chat, 0 if I didn't
    pub conversation_blocked_at: Option<u64>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct UserDetails {
    pub teams: Vec<Team>,
    pub chats: Vec<Chat>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ShortProfile {
    pub user_principal_name: Option<String>,
    pub given_name: Option<String>,
    pub surname: Option<String>,
    pub job_title: Option<String>,
    pub department: Option<String>,
    pub user_location: Option<String>,
    pub email: Option<String>,
    pub user_type: Option<String>,
    pub is_short_profile: Option<bool>,
    pub tenant_name: Option<String>,
    pub company_name: Option<String>,
    pub display_name: Option<String>,
    pub r#type: Option<String>,
    pub mri: String,
    pub object_id: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FetchShortProfile {
    pub r#type: Option<String>,
    pub value: Vec<ShortProfile>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
#[derive(Default)]
pub struct Profile {
    pub id: String,
    pub display_name: Option<String>,
    pub business_phones: Option<Vec<String>>,
    pub given_name: Option<String>,
    pub job_title: Option<String>,
    pub mail: Option<String>,
    pub mobile_phone: Option<String>,
    pub office_location: Option<String>,
    pub preferred_language: Option<String>,
    pub is_short_profile: Option<bool>,
    pub surname: Option<String>,
    pub company_name: Option<String>,
    pub user_principal_name: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Users {
    #[serde(rename = "@odata.context")]
    pub content: Option<String>,
    #[serde(rename = "@odata.nextLink")]
    pub next_link: Option<String>,
    pub value: Vec<Profile>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UserProperties {
    pub is_skype_teams_user_set_in_settings_store: Option<String>,
    pub first_login_information: Option<String>,
    pub favorites: Option<String>,
    pub license_type: Option<String>,
    pub enable_channels_v2: Option<String>,
    pub personal_file_site: Option<String>,
    pub self_chat_settings: Option<String>,
    pub cortana_settings: Option<String>,
    pub teams_order: Option<String>,
    pub user_personal_settings: Option<String>,
    pub user_details: Option<String>,
    pub enable_push_to_talk: Option<String>,
    pub user_pinned_apps: Option<String>,
    pub locale: Option<String>,
    pub read_receipts_enabled: Option<String>,
    pub cid: Option<String>,
    pub cid_hex: Option<String>,
    pub dogfood_user: Option<bool>,
    pub primary_member_name: Option<String>,
    pub skype_name: Option<String>,
}

pub fn strip_url<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: Deserializer<'de>,
{
    let opt = Option::<String>::deserialize(deserializer)?;
    Ok(opt.map(|url| crate::region::contact_from_link(&url).unwrap_or(&url).to_string()))
}

fn trim_quotes<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: Deserializer<'de>,
{
    let opt_s: Option<String> = Option::deserialize(deserializer)?;
    Ok(opt_s.map(|s| s.trim_matches('"').to_string()))
}

fn string_to_i64<'de, D>(deserializer: D) -> Result<i64, D::Error>
where
    D: Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    match value {
        serde_json::Value::String(s) => i64::from_str(&s).map_err(serde::de::Error::custom),
        serde_json::Value::Number(n) => n
            .as_i64()
            .ok_or_else(|| serde::de::Error::custom("Number is not a valid i64")),
        _ => Err(serde::de::Error::custom("Unexpected type")),
    }
}

/// sometimes we get the number in scientific notation, for those we need to parse it as f64 first
fn u64_or_float_to_u64<'de, D>(deserializer: D) -> Result<u64, D::Error>
where
    D: Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    match value.as_u64() {
        Some(u) => Ok(u),
        None => match value.as_f64() {
            Some(n) => Ok(n as u64),
            None => Err(serde::de::Error::custom("Number is not a valid u64")),
        },
    }
}

fn string_to_bool<'de, D>(deserializer: D) -> Result<bool, D::Error>
where
    D: Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    match value {
        serde_json::Value::Bool(b) => Ok(b),
        serde_json::Value::String(s) => match s.as_str() {
            "true" => Ok(true),
            "false" => Ok(false),
            _ => Err(serde::de::Error::custom(format!(
                "Invalid boolean string: {}",
                s
            ))),
        },
        _ => Err(serde::de::Error::custom("Unexpected type")),
    }
}

pub fn string_to_option_bool<'de, D>(deserializer: D) -> Result<Option<bool>, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Option::<Value>::deserialize(deserializer)?;
    if let Some(value) = value {
        match value {
            serde_json::Value::Bool(b) => Ok(Some(b)),
            serde_json::Value::String(s) => match s.as_str() {
                "true" => Ok(Some(true)),
                "false" => Ok(Some(false)),
                _ => Err(serde::de::Error::custom(format!(
                    "Invalid boolean string: {}",
                    s
                ))),
            },
            _ => Err(serde::de::Error::custom("Unexpected type")),
        }
    } else {
        Ok(None)
    }
}

// A JSON string from Teams (an array once cached), with itemid a number or a string. Anything
// unexpected is no mentions rather than a message that fails to load.
fn deserialize_mentions<'de, D>(deserializer: D) -> Result<Option<Vec<MentionEntry>>, D::Error>
where
    D: Deserializer<'de>,
{
    let value: Option<Value> = Option::deserialize(deserializer)?;
    let list = match value {
        Some(Value::String(json)) => serde_json::from_str::<Value>(&json).ok(),
        other => other,
    };
    let Some(Value::Array(items)) = list else {
        return Ok(None);
    };
    let mentions = items
        .iter()
        .filter_map(|item| {
            Some(MentionEntry {
                itemid: match item.get("itemid")? {
                    Value::Number(number) => number.to_string(),
                    Value::String(id) => id.clone(),
                    _ => return None,
                },
                mri: item.get("mri")?.as_str()?.to_string(),
                mention_type: item.get("mentionType").and_then(Value::as_str).map(str::to_string),
            })
        })
        .collect();
    Ok(Some(mentions))
}

fn deserialize_files<'de, D>(deserializer: D) -> Result<Option<Vec<File>>, D::Error>
where
    D: Deserializer<'de>,
{
    let s: Option<String> = Option::deserialize(deserializer)?;
    match s {
        Some(json_str) => {
            if json_str == "[]" {
                Ok(None)
            } else {
                serde_json::from_str(&json_str)
                    .map(Some)
                    .map_err(serde::de::Error::custom)
            }
        }
        None => Ok(None),
    }
}

fn deserialize_cards<'de, D>(deserializer: D) -> Result<Option<Vec<Card>>, D::Error>
where
    D: Deserializer<'de>,
{
    let s: Option<String> = Option::deserialize(deserializer)?;
    match s {
        Some(json_str) => {
            if json_str == "[]" {
                Ok(None)
            } else {
                serde_json::from_str(&json_str)
                    .map(Some)
                    .map_err(serde::de::Error::custom)
            }
        }
        None => Ok(None),
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct CalendarView {
    pub value: Vec<CalendarEvent>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CalendarEvent {
    pub id: String,
    pub subject: Option<String>,
    pub start: DateTimeTimeZone,
    pub end: DateTimeTimeZone,
    pub is_all_day: Option<bool>,
    pub is_cancelled: Option<bool>,
    pub show_as: Option<String>,
    pub response_status: Option<ResponseStatus>,
    pub online_meeting: Option<OnlineMeetingInfo>,
    pub location: Option<Location>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DateTimeTimeZone {
    pub date_time: String,
    pub time_zone: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ResponseStatus {
    pub response: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OnlineMeetingInfo {
    pub join_url: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Location {
    pub display_name: Option<String>,
}

// A file just uploaded to OneDrive or SharePoint, with the fields asked for in its $select
#[derive(Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UploadedFile {
    pub id: String,
    pub name: String,
    pub web_url: String,
    pub parent_reference: ParentReference,
    pub sharepoint_ids: SharepointIds,
}

#[derive(Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ParentReference {
    pub drive_id: String,
}

#[derive(Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SharepointIds {
    pub list_id: String,
    pub list_item_unique_id: String,
    pub site_id: String,
    pub site_url: String,
    pub web_id: String,
}

// An organization-wide view link, what Teams makes so a chat's members can open the file
#[derive(Debug, Clone, PartialEq)]
pub struct OrgLink {
    pub share_url: String,
    pub share_id: String,
}

// Substrate search, what Teams web's search box calls. Only the fields Crews shows are kept.
#[derive(Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(rename_all = "PascalCase")]
pub struct SearchResponse {
    #[serde(default)]
    pub entity_sets: Vec<SearchEntitySet>,
}

#[derive(Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(rename_all = "PascalCase")]
pub struct SearchEntitySet {
    #[serde(default)]
    pub result_sets: Vec<SearchResultSet>,
}

#[derive(Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(rename_all = "PascalCase")]
pub struct SearchResultSet {
    #[serde(default)]
    pub total: u64,
    #[serde(default)]
    pub more_results_available: bool,
    #[serde(default)]
    pub results: Vec<SearchResult>,
}

#[derive(Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "PascalCase")]
pub struct SearchResult {
    pub source: SearchSource,
}

#[derive(Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "PascalCase")]
pub struct SearchSource {
    pub preview: Option<String>,
    pub date_time_received: Option<String>,
    pub from: Option<SearchFrom>,
    // The chat or channel, "19:…@unq.gbl.spaces" or "19:…@thread.tacv2"
    pub client_thread_id: Option<String>,
    // The thread id plus ";messageid=…", the message in a chat, the thread's first post in a channel
    pub client_conversation_id: Option<String>,
    pub channel_name: Option<String>,
    pub team_name: Option<String>,
    // The recipients' names, everyone but the sender, separated by ";"
    pub display_to: Option<String>,
    pub extensions: Option<SearchExtensions>,
}

#[derive(Deserialize, Debug, Clone, PartialEq)]
pub struct SearchExtensions {
    // A channel hit's team, by the team's own thread id ("19:…@thread.tacv2"), like Team::id
    #[serde(rename = "SkypeSpaces_ConversationPost_Extension_SkypeGroupId")]
    pub team_id: Option<String>,
}

#[derive(Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "PascalCase")]
pub struct SearchFrom {
    pub email_address: SearchEmailAddress,
}

#[derive(Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "PascalCase")]
pub struct SearchEmailAddress {
    pub name: Option<String>,
    pub address: Option<String>,
}

// One page of hits, flattened from the response
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SearchPage {
    pub total: u64,
    pub more: bool,
    pub hits: Vec<SearchSource>,
}

#[cfg(test)]
mod tests {
    use super::*;

    // A screenshot dropped into a channel, as Teams sends it (2026-10-29)
    const SCREENSHOT_FILES: &str = r#"{"files":"[{\"itemid\":\"fd69c8b2-b383-4b33-b89a-7caa354cf737\",\"fileName\":\"Screenshot 2026-01-15 at 09.30.00.png\",\"fileType\":\"png\",\"fileInfo\":{\"itemId\":null,\"fileUrl\":\"https://contoso.sharepoint.com/sites/Engineering/Shared Documents/Screenshot 2026-01-15 at 09.30.00.png\",\"siteUrl\":\"https://contoso.sharepoint.com/sites/Engineering\",\"serverRelativeUrl\":\"\",\"shareUrl\":null,\"shareId\":null},\"fileChicletState\":{\"serviceName\":\"teams\",\"state\":\"active\"},\"@type\":\"http://schema.skype.com/File\",\"version\":2,\"id\":\"fd69c8b2-b383-4b33-b89a-7caa354cf737\",\"baseUrl\":\"https://contoso.sharepoint.com/sites/Engineering\",\"objectUrl\":\"https://contoso.sharepoint.com/sites/Engineering/Shared Documents/Screenshot 2026-01-15 at 09.30.00.png\",\"openUrl\":null,\"type\":\"png\",\"title\":\"Screenshot 2026-01-15 at 09.30.00.png\",\"state\":\"active\",\"filePreview\":{\"previewUrl\":\"https://ch-prod.asyncgw.teams.microsoft.com/v1/objects/0-wch-d1-0123456789abcdef0123456789abcdef/views/imgo\",\"previewHeight\":1600,\"previewWidth\":1200},\"sharepointIds\":null}]"}"#;

    fn screenshot() -> File {
        let properties: MessageProperties = serde_json::from_str(SCREENSHOT_FILES).unwrap();
        properties.files.unwrap().remove(0)
    }

    // An edit sends the files back, and Teams must get them as they came
    #[test]
    fn a_file_goes_back_out_as_it_came() {
        let properties: Value = serde_json::from_str(SCREENSHOT_FILES).unwrap();
        let sent: Value = serde_json::from_str(properties["files"].as_str().unwrap()).unwrap();
        let back = serde_json::to_value(screenshot()).unwrap();
        for (key, value) in sent[0].as_object().unwrap() {
            assert_eq!(&back[key], value, "{key}");
        }
    }

    #[test]
    fn an_attached_screenshot_shows_its_preview() {
        assert_eq!(
            screenshot().image_preview(),
            Some(ImagePreview {
                url: "https://ch-prod.asyncgw.teams.microsoft.com/v1/objects/0-wch-d1-0123456789abcdef0123456789abcdef/views/imgo".to_string(),
                size: Some((1200.0, 1600.0)),
            })
        );
    }

    #[test]
    fn only_image_files_with_a_teams_preview_show_one() {
        let mut empty = screenshot();
        empty.file_preview = Some(FilePreview { preview_url: Some(String::new()), preview_width: Some(0), preview_height: Some(0) });
        assert_eq!(empty.image_preview(), None);

        let mut missing = screenshot();
        missing.file_preview = None;
        assert_eq!(missing.image_preview(), None);

        let mut elsewhere = screenshot();
        elsewhere.file_preview.as_mut().unwrap().preview_url = Some("https://example.com/views/imgo".to_string());
        assert_eq!(elsewhere.image_preview(), None);

        let mut document = screenshot();
        document.file_name = Some("Report.pdf".to_string());
        assert_eq!(document.image_preview(), None);
    }

    #[test]
    fn an_odd_preview_never_breaks_the_message() {
        let with = |preview: &str| {
            let files = format!(r#"[{{"fileName":"a.png","fileInfo":{{}},"filePreview":{}}}]"#, preview);
            let properties: MessageProperties =
                serde_json::from_value(serde_json::json!({ "files": files })).unwrap();
            properties.files.unwrap().remove(0).file_preview
        };
        let url = "https://ch-prod.asyncgw.teams.microsoft.com/v1/objects/x/views/imgo";

        let floats = with(&format!(r#"{{"previewUrl":"{url}","previewWidth":1200.0,"previewHeight":"1600"}}"#)).unwrap();
        assert_eq!((floats.preview_width, floats.preview_height), (Some(1200), Some(1600)));
        let junk = with(&format!(r#"{{"previewUrl":"{url}","previewWidth":true,"previewHeight":-4}}"#)).unwrap();
        assert_eq!((junk.preview_width, junk.preview_height), (None, None));
        assert_eq!(with(r#"{"previewUrl":42}"#), None);
        assert_eq!(with(r#""not an object""#), None);
        assert_eq!(with("null"), None);
    }

    #[test]
    fn a_preview_without_a_size_still_shows() {
        let mut unsized_preview = screenshot();
        unsized_preview.file_preview.as_mut().unwrap().preview_width = None;
        assert_eq!(unsized_preview.image_preview().unwrap().size, None);
    }

    #[test]
    fn mentions_read_from_a_json_string_or_an_array() {
        let from_teams: MessageProperties = serde_json::from_str(
            r#"{"mentions":"[{\"itemid\":0,\"mri\":\"8:orgid:1\",\"mentionType\":\"person\"},{\"itemid\":\"1\",\"mri\":\"19:x@thread.v2\",\"mentionType\":\"channel\"}]"}"#,
        )
        .unwrap();
        let mentions = from_teams.mentions.unwrap();
        assert_eq!(mentions[0], MentionEntry { itemid: "0".into(), mri: "8:orgid:1".into(), mention_type: Some("person".into()) });
        assert_eq!(mentions[1].itemid, "1");

        let cached: MessageProperties =
            serde_json::from_str(r#"{"mentions":[{"itemid":"2","mri":"8:orgid:3"}]}"#).unwrap();
        assert_eq!(cached.mentions.unwrap()[0].mri, "8:orgid:3");

        let odd: MessageProperties = serde_json::from_str(r#"{"mentions":"not json"}"#).unwrap();
        assert_eq!(odd.mentions, None);
    }
}
