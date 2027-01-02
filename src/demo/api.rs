// The api module of the demo build (cargo feature "demo"), compiled in place of src/api.rs.
//
// It re-exports the real module, types and helpers included, and shadows every function that
// would reach a Microsoft service with one answering from the made-up organization in
// demo/org.json. Nothing leaves the machine: reading works, and actions that would change
// something on the server either succeed locally or say they aren't available in the demo.

// Its network functions are all shadowed below, so most of them go unused here
#[path = "../api.rs"]
#[allow(dead_code)]
mod live;

pub use live::*;

use crate::demo::fixtures::{FIXTURES, Fixtures, data_dir};
use bytes::Bytes;
use reqwest::{Method, StatusCode};
use std::error::Error;
use std::path::Path;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn unavailable<T>(what: &str) -> Result<T> {
    Err(format!("{what} isn't available in the demo").into())
}

fn token() -> AccessToken {
    // Valid for a day, so the app never tries to renew it
    AccessToken { value: "demo".to_string(), expires: crate::utils::get_epoch_s() + 86_400 }
}

fn read_file(path: &Path) -> Result<Bytes> {
    Ok(Bytes::from(std::fs::read(path)?))
}

// By object id, or by a message author's MRI (8:orgid:<object id>)
fn avatar(id: &str) -> Result<Bytes> {
    match FIXTURES.avatars.get(id.strip_prefix("8:orgid:").unwrap_or(id)) {
        Some(file) => read_file(&data_dir().join("avatars").join(file)),
        // Bots and anyone without a file get their initials, as in the real app
        None => unavailable("This picture"),
    }
}

// ---- Sign-in ----

// Unused by the app today, shadowed so a future caller can't reach the network
#[allow(dead_code)]
pub async fn gen_refresh_token_from_code(_code: &str, _code_verifier: &str, _tenant_id: &str) -> Result<AccessToken> {
    Ok(token())
}

pub async fn renew_refresh_token(_refresh_token: &AccessToken, _tenant_id: &str) -> std::result::Result<AccessToken, String> {
    Ok(token())
}

pub async fn gen_token(_refresh_token: &AccessToken, _scope: &str, _tenant_id: &str) -> std::result::Result<AccessToken, String> {
    Ok(token())
}

pub async fn gen_skype_token(_token: &AccessToken) -> Result<AccessToken> {
    Ok(token())
}

// ---- Reading ----

pub async fn teams_me(_token: &AccessToken) -> Result<UserDetails> {
    Ok(FIXTURES.details.clone())
}

// Unused by the app today, shadowed so a future caller can't reach the network
#[allow(dead_code)]
pub async fn properties(_token: &AccessToken) -> Result<UserProperties> {
    unavailable("User properties")
}

pub async fn me(_token: &AccessToken) -> Result<Profile> {
    Ok(FIXTURES.me.clone())
}

pub async fn users(_token: &AccessToken, _parameters: &str) -> Result<Users> {
    Ok(Users { content: None, next_link: None, value: FIXTURES.users.values().cloned().collect() })
}

// Unused by the app today, shadowed so a future caller can't reach the network
#[allow(dead_code)]
pub async fn fetch_short_profile(_token: &AccessToken, _user_ids: &Vec<String>) -> Result<FetchShortProfile> {
    Ok(FetchShortProfile { r#type: None, value: Vec::new() })
}

pub async fn fetch_federated(_token: &AccessToken, _mris: &[String]) -> Result<Vec<ShortProfile>> {
    Ok(Vec::new())
}

pub async fn read_positions(_token: &AccessToken, _thread_id: &str) -> Result<crate::read_receipts::ReadUpTo> {
    // Everyone has read everything
    Ok(FIXTURES.users.keys().map(|id| (format!("8:orgid:{id}"), u64::MAX)).collect())
}

pub async fn conversations(_token: &AccessToken, thread_id: &str, message_id: &Option<u64>) -> Result<Conversations> {
    Ok(match message_id {
        Some(message_id) => FIXTURES.conversation_at(thread_id, *message_id),
        None => FIXTURES.conversations(thread_id),
    })
}

pub async fn last_message(_token: &AccessToken, thread_id: &str) -> Result<Option<Message>> {
    Ok(FIXTURES.conversations(thread_id).messages.into_iter().next())
}

pub async fn team_conversations(
    _token: &AccessToken,
    _team_id: &str,
    topic_id: &str,
    continuation_token: Option<&str>,
) -> Result<TeamConversations> {
    let threads = FIXTURES.channel_threads.get(topic_id).filter(|_| continuation_token.is_none());
    Ok(threads.cloned().unwrap_or(TeamConversations {
        reply_chains: Vec::new(),
        continuation_token: None,
        has_more: Some(false),
        older_loaded: false,
    }))
}

pub async fn calendar_view(_token: &AccessToken, _start: &str, _end: &str) -> Result<CalendarView> {
    Ok(FIXTURES.calendar.clone())
}

pub async fn substrate_search(_token: &AccessToken, _kql: &str, _from: usize, _size: usize) -> Result<SearchPage> {
    unavailable("Search")
}

// ---- Pictures ----

pub async fn authorize_profile_picture(_token: &AccessToken, user_id: &str, _display_name: &str) -> Result<Bytes> {
    avatar(user_id)
}

pub async fn authorize_team_picture(_token: &AccessToken, group_id: &str, _etag: &str, _display_name: &str) -> Result<Bytes> {
    avatar(group_id)
}

// A group chat's picture: up to four of the other members, side by side or in quarters, as in Teams
pub async fn authorize_merged_profile_picture(_token: &AccessToken, users: &Vec<(String, String)>, user_id: &str) -> Result<Bytes> {
    const SIZE: u32 = 192;
    let others: Vec<image::DynamicImage> = users
        .iter()
        .filter(|(id, _)| id.strip_prefix("8:orgid:").unwrap_or(id) != user_id)
        .filter_map(|(id, _)| image::load_from_memory(&avatar(id).ok()?).ok())
        .take(4)
        .collect();
    if others.is_empty() {
        return unavailable("This picture");
    }
    let half = SIZE / 2;
    // (x, y, width, height) of each member's part
    let parts: &[(u32, u32, u32, u32)] = match others.len() {
        1 => &[(0, 0, SIZE, SIZE)],
        2 => &[(0, 0, half, SIZE), (half, 0, half, SIZE)],
        3 => &[(0, 0, half, SIZE), (half, 0, half, half), (half, half, half, half)],
        _ => &[(0, 0, half, half), (half, 0, half, half), (0, half, half, half), (half, half, half, half)],
    };
    let mut canvas = image::RgbaImage::new(SIZE, SIZE);
    for (picture, &(x, y, width, height)) in others.iter().zip(parts) {
        let part = picture.resize_to_fill(width, height, image::imageops::FilterType::Lanczos3);
        image::imageops::overlay(&mut canvas, &part.to_rgba8(), x.into(), y.into());
    }
    let mut png = std::io::Cursor::new(Vec::new());
    canvas.write_to(&mut png, image::ImageFormat::Png)?;
    Ok(Bytes::from(png.into_inner()))
}

pub async fn authorize_image(_token: &AccessToken, url: &str) -> std::result::Result<Bytes, ImageError> {
    let missing = || ImageError::Status { status: StatusCode::NOT_FOUND, retry_after: None, body: String::new() };
    let path = Fixtures::image_path(url).ok_or_else(missing)?;
    std::fs::read(path).map(Bytes::from).map_err(|_| missing())
}

pub async fn download_giphy(_url: &str) -> Result<Bytes> {
    unavailable("Giphy")
}

pub async fn sharepoint_download_file(_token: &AccessToken, _url: &str) -> Result<String> {
    unavailable("Downloading files")
}

// ---- Writing: accepted, and kept on this machine ----

pub async fn send_message(_token: &AccessToken, _conversation_id: &str, _body: String) -> Result<String> {
    Ok(crate::utils::get_epoch_ms().to_string())
}

pub async fn edit_message(_token: &AccessToken, _conversation_id: &str, _message_id: &str, _body: String) -> Result<()> {
    Ok(())
}

pub async fn delete_message(_token: &AccessToken, _conversation_id: &str, message_id: &str) -> Result<String> {
    Ok(message_id.to_string())
}

pub async fn message_property(
    _token: &AccessToken,
    _method: Method,
    _property_name: &str,
    _thread_id: &str,
    _message_id: &str,
    _body: String,
) -> Result<()> {
    Ok(())
}

pub async fn consumption_horizon(_token: &AccessToken, _thread_id: &str, _body: String) -> Result<()> {
    Ok(())
}

pub async fn start_thread(_token: &AccessToken, _body: String) -> Result<String> {
    unavailable("Starting a chat")
}

pub async fn add_member(_token: &AccessToken, _thread_id: &str, _body: String) -> Result<()> {
    unavailable("Adding people")
}

pub async fn rename_chat(_token: &AccessToken, _thread_id: &str, _name: &str) -> std::result::Result<(), String> {
    Ok(())
}

// ---- Uploads ----

pub async fn learn_region(_token: &AccessToken) -> Result<()> {
    Ok(())
}

pub async fn media_service_url(_token: &AccessToken) -> Result<String> {
    unavailable("Uploading")
}

pub async fn upload_image(
    _token: &AccessToken,
    _media_service_url: &str,
    _conversation_id: &str,
    _file_name: &str,
    _bytes: Bytes,
) -> Result<String> {
    unavailable("Uploading images")
}

pub async fn upload_drive_file(_token: &AccessToken, _folder: &DriveFolder, _name: &str, _path: &Path) -> Result<UploadedFile> {
    unavailable("Uploading files")
}

pub async fn create_org_view_link(_token: &AccessToken, _drive_id: &str, _item_id: &str) -> Result<OrgLink> {
    unavailable("Sharing files")
}

pub async fn channel_files_folder(_token: &AccessToken, _group_id: &str, _channel_id: &str) -> Result<DriveFolder> {
    unavailable("Channel files")
}

// The status picked in the profile menu stays on this machine: the websocket of the demo doesn't
// echo it back, so main.rs shows it right away either way
pub async fn set_status(_token: &AccessToken, _choice: crate::my_status::Choice) -> std::result::Result<(), String> {
    Ok(())
}
