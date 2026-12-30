use crate::api::{self, OrgLink, UploadedFile};
use crate::draft::DraftReply;
use bytes::Bytes;
use iced::widget::image::Handle;
use image::{ImageFormat, ImageReader, RgbaImage};
use serde_json::{Value, json};
use std::io::Cursor;
use std::path::{Path, PathBuf};

// The images a message shows while it's being sent live in the image cache under these urls, so
// they render before the upload finishes. Leftovers are removed on the next start.
pub const LOCAL_PREVIEW_PREFIX: &str = "crews-local://";

pub const IMAGE_EXTENSIONS: [&str; 8] = ["png", "jpg", "jpeg", "gif", "webp", "bmp", "tif", "tiff"];

// Teams web caps the height of inline images at 250 and scales the width along
const MAX_DISPLAY_HEIGHT: f32 = 250.0;

// An image waiting in the composer to go out with the next message
#[derive(Clone)]
pub struct DraftImage {
    pub bytes: Bytes,
    pub file_name: String,
    pub format: &'static str, // png, jpeg or gif, the formats Teams shows as they are
    pub width: u32,
    pub height: u32,
    pub handle: Handle,
}

// Leaves the bytes out, a screenshot would flood the log
impl std::fmt::Debug for DraftImage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DraftImage")
            .field("file_name", &self.file_name)
            .field("format", &self.format)
            .field("width", &self.width)
            .field("height", &self.height)
            .finish()
    }
}

impl DraftImage {
    fn new(bytes: Vec<u8>, file_name: String, format: &'static str, width: u32, height: u32) -> Self {
        let bytes = Bytes::from(bytes);
        DraftImage {
            handle: Handle::from_bytes(bytes.clone()),
            bytes,
            file_name,
            format,
            width,
            height,
        }
    }

    // The size Teams shows it at
    fn display_size(&self) -> (f32, f32) {
        let (width, height) = (self.width.max(1) as f32, self.height.max(1) as f32);
        if height <= MAX_DISPLAY_HEIGHT {
            (width, height)
        } else {
            (width * MAX_DISPLAY_HEIGHT / height, MAX_DISPLAY_HEIGHT)
        }
    }
}

// Any other file waiting in the composer. Only its size is read until it's sent.
#[derive(Debug, Clone)]
pub struct DraftFile {
    pub path: PathBuf,
    pub file_name: String,
    pub size: u64,
    pub uploaded: Option<UploadedFile>, // Kept when the send fails, so a retry doesn't upload it again
}

// What goes out with the next message besides the text
#[derive(Debug, Clone, Default)]
pub struct DraftAttachments {
    pub images: Vec<DraftImage>,
    pub files: Vec<DraftFile>,
    // Kept here, not in the text, so editing can't break the quote
    pub reply: Option<DraftReply>,
}

impl DraftAttachments {
    pub fn is_empty(&self) -> bool {
        self.images.is_empty() && self.files.is_empty()
    }

    pub fn extend(&mut self, other: DraftAttachments) {
        self.images.extend(other.images);
        self.files.extend(other.files);
    }

    // Puts these back in front of what was added since
    pub fn prepend(&mut self, earlier: DraftAttachments) {
        self.images.splice(0..0, earlier.images);
        self.files.splice(0..0, earlier.files);
        self.reply = self.reply.take().or(earlier.reply);
    }
}

// Where a conversation's files are kept, which also decides who can open them
#[derive(Debug, Clone, PartialEq)]
pub enum FileDestination {
    SelfChat, // My OneDrive, nobody else needs access
    Chat,     // My OneDrive, with a link so the members can open it
    Channel { group_id: String, channel_id: String }, // The channel's folder, the team can open it
}

impl FileDestination {
    pub fn for_chat(conversation_id: &str) -> Self {
        if conversation_id == crate::self_chat::ID {
            FileDestination::SelfChat
        } else {
            FileDestination::Chat
        }
    }
}

pub fn is_image_file(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| IMAGE_EXTENSIONS.contains(&extension.to_ascii_lowercase().as_str()))
}

pub fn load_image_file(path: &Path) -> Result<DraftImage, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {}", path.display(), e))?;
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "image".to_string());
    from_bytes(bytes, file_name).map_err(|e| format!("{}: {}", path.display(), e))
}

fn draft_file(path: &Path) -> Result<DraftFile, String> {
    let metadata = std::fs::metadata(path).map_err(|e| format!("{}: {}", path.display(), e))?;
    if !metadata.is_file() {
        return Err(format!("{}: only files can be attached", path.display()));
    }
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .ok_or_else(|| format!("{}: no file name", path.display()))?;
    Ok(DraftFile {
        path: path.to_path_buf(),
        file_name,
        size: metadata.len(),
        uploaded: None,
    })
}

// Blocking. Images go inline like before, everything else is attached as a file. Skips, and logs,
// what can't be read.
pub fn load_attachments(paths: &[PathBuf]) -> DraftAttachments {
    let mut attachments = DraftAttachments::default();
    for path in paths {
        let attached = if is_image_file(path) {
            load_image_file(path).map(|image| attachments.images.push(image))
        } else {
            draft_file(path).map(|file| attachments.files.push(file))
        };
        if let Err(e) = attached {
            eprintln!("Failed to attach: {}", e);
        }
    }
    attachments
}

// PNG, JPEG and GIF go out untouched, so a GIF keeps its animation. Anything else becomes a PNG.
fn from_bytes(bytes: Vec<u8>, file_name: String) -> Result<DraftImage, String> {
    let format = image::guess_format(&bytes).map_err(|e| e.to_string())?;
    let format_name = match format {
        ImageFormat::Png => "png",
        ImageFormat::Jpeg => "jpeg",
        ImageFormat::Gif => "gif",
        _ => {
            let decoded = image::load_from_memory_with_format(&bytes, format).map_err(|e| e.to_string())?;
            let stem = Path::new(&file_name)
                .file_stem()
                .map(|stem| stem.to_string_lossy().to_string())
                .unwrap_or_else(|| "image".to_string());
            return encode_png(decoded.to_rgba8(), format!("{}.png", stem));
        }
    };

    let (width, height) = ImageReader::with_format(Cursor::new(&bytes), format)
        .into_dimensions()
        .map_err(|e| e.to_string())?;
    Ok(DraftImage::new(bytes, file_name, format_name, width, height))
}

fn encode_png(image: RgbaImage, file_name: String) -> Result<DraftImage, String> {
    let (width, height) = image.dimensions();
    let mut png = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok(DraftImage::new(png, file_name, "png", width, height))
}

#[derive(Debug, Clone)]
pub enum Pasted {
    Attachments(DraftAttachments),
    Text(String),
    Nothing,
}

// Blocking, run it off the UI thread. Copied files come first because Finder also puts their names
// on the clipboard as text. Text beats image data so copying from Office apps, which add a picture
// of the selection, still pastes the text.
pub fn read_clipboard() -> Pasted {
    let Ok(mut clipboard) = arboard::Clipboard::new() else {
        return Pasted::Nothing;
    };

    let files = clipboard.get().file_list().unwrap_or_default();
    let attachments = load_attachments(&files);
    if !attachments.is_empty() {
        return Pasted::Attachments(attachments);
    }

    if let Ok(text) = clipboard.get_text()
        && !text.is_empty()
    {
        return Pasted::Text(text);
    }

    if let Ok(image) = clipboard.get_image() {
        let rgba = RgbaImage::from_raw(image.width as u32, image.height as u32, image.bytes.into_owned());
        if let Some(rgba) = rgba {
            match encode_png(rgba, "image.png".to_string()) {
                Ok(image) => {
                    return Pasted::Attachments(DraftAttachments {
                        images: vec![image],
                        files: Vec::new(),
                        reply: None,
                    });
                }
                Err(e) => eprintln!("Failed to paste image: {}", e),
            }
        }
    }

    Pasted::Nothing
}

pub fn local_preview_url(client_message_id: &str, index: usize) -> String {
    format!("{}{}-{}", LOCAL_PREVIEW_PREFIX, client_message_id, index)
}

// The tag Teams web sends for a pasted image
pub fn image_html(src: &str, object_id: &str, image: &DraftImage) -> String {
    let (width, height) = image.display_size();
    format!(
        r#"<p><img src="{src}" itemtype="http://schema.skype.com/AMSImage" itemscope="{format}" width="{width}" height="{height}" alt="image" id="{object_id}" itemid="{object_id}"></p>"#,
        format = image.format,
    )
}

pub fn format_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    let bytes_f = bytes as f64;
    if bytes_f < KB {
        format!("{} B", bytes)
    } else if bytes_f < KB * KB {
        format!("{:.0} KB", bytes_f / KB)
    } else if bytes_f < KB * KB * KB {
        format!("{:.1} MB", bytes_f / (KB * KB))
    } else {
        format!("{:.1} GB", bytes_f / (KB * KB * KB))
    }
}

fn file_type(file_name: &str) -> String {
    file_name
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase())
        .unwrap_or_default()
}

// The properties.files entry Teams web writes for a file sent in a chat ("p2p") or a channel
// ("teams"), without a preview, which Teams leaves empty for anything but images
pub fn file_entry(file: &UploadedFile, link: Option<&OrgLink>, in_channel: bool) -> Value {
    let ids = &file.sharepoint_ids;
    let file_type = file_type(&file.name);
    // Chats give the site with a trailing slash, channels without
    let site_url = if in_channel {
        ids.site_url.trim_end_matches('/').to_string()
    } else {
        format!("{}/", ids.site_url.trim_end_matches('/'))
    };

    let mut entry = json!({
        "@type": "http://schema.skype.com/File",
        "version": 2,
        "id": ids.list_item_unique_id,
        "itemid": ids.list_item_unique_id,
        "baseUrl": site_url,
        "objectUrl": file.web_url,
        "openUrl": null,
        "fileName": file.name,
        "title": file.name,
        "fileType": file_type,
        "type": file_type,
        "state": "active",
        "fileChicletState": {
            "serviceName": if in_channel { "teams" } else { "p2p" },
            "state": "active",
        },
        "fileInfo": {
            "itemId": if in_channel { None } else { Some(&file.id) },
            "fileUrl": file.web_url,
            "siteUrl": site_url,
            "serverRelativeUrl": "",
            "shareUrl": link.map(|link| &link.share_url),
            "shareId": link.map(|link| &link.share_id),
        },
        "filePreview": { "previewUrl": "", "previewWidth": 0, "previewHeight": 0 },
        "botFileProperties": {},
        "chicletBreadcrumbs": null,
        "isUploadError": null,
        "progressComplete": null,
        "providerData": "",
        "permissionScope": link.map(|_| "Organization"),
    });

    let extra = if in_channel {
        json!({
            "sharepointIds": null,
            "publication": { "level": null, "versionId": null },
            "site": { "dataLocationCode": null, "template": { "id": null } },
        })
    } else {
        json!({
            "sharepointIds": {
                "driveId": file.parent_reference.drive_id,
                "listId": ids.list_id,
                "listItemUniqueId": ids.list_item_unique_id,
                "siteId": ids.site_id,
                "siteUrl": ids.site_url.trim_end_matches('/'),
                "webId": ids.web_id,
            },
            "publication": null,
            "site": null,
        })
    };
    if let (Some(entry), Value::Object(extra)) = (entry.as_object_mut(), extra) {
        entry.extend(extra);
    }
    entry
}

// What the message shows for a file while it's being sent, until Teams echoes the real entry
pub fn sending_file(file: &DraftFile) -> api::File {
    let file_name = file.uploaded.as_ref().map_or(&file.file_name, |uploaded| &uploaded.name);
    api::File {
        version: None,
        id: None,
        base_url: None,
        title: None,
        object_url: None,
        item_id: None,
        file_name: Some(file_name.clone()),
        file_type: Some(file_type(file_name)),
        file_info: api::FileInfo {
            item_id: None,
            file_url: None,
            site_url: None,
            server_relative_url: None,
            share_url: None,
            share_id: None,
        },
        file_preview: None,
        rest: Default::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        RgbaImage::new(width, height)
            .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
            .unwrap();
        bytes
    }

    #[test]
    fn png_goes_out_untouched() {
        let bytes = png(300, 150);
        let image = from_bytes(bytes.clone(), "shot.png".to_string()).unwrap();
        assert_eq!(image.bytes.as_ref(), bytes.as_slice());
        assert_eq!((image.format, image.width, image.height), ("png", 300, 150));
    }

    #[test]
    fn other_formats_become_png() {
        let mut bmp = Vec::new();
        RgbaImage::new(10, 20)
            .write_to(&mut Cursor::new(&mut bmp), ImageFormat::Bmp)
            .unwrap();
        let image = from_bytes(bmp, "scan.bmp".to_string()).unwrap();
        assert_eq!((image.format, image.file_name.as_str()), ("png", "scan.png"));
        assert_eq!(image::guess_format(&image.bytes).unwrap(), ImageFormat::Png);
    }

    #[test]
    fn tall_images_are_shown_at_most_250_high() {
        let image = from_bytes(png(1000, 500), "big.png".to_string()).unwrap();
        assert_eq!(image.display_size(), (500.0, 250.0));
        let small = from_bytes(png(300, 150), "small.png".to_string()).unwrap();
        assert_eq!(small.display_size(), (300.0, 150.0));
    }

    #[test]
    fn image_tag_matches_what_teams_sends() {
        let image = from_bytes(png(300, 150), "shot.png".to_string()).unwrap();
        let html = image_html("https://ch-prod.asyncgw.teams.microsoft.com/v1/objects/0-wch-d3-1/views/imgo", "0-wch-d3-1", &image);
        assert_eq!(
            html,
            r#"<p><img src="https://ch-prod.asyncgw.teams.microsoft.com/v1/objects/0-wch-d3-1/views/imgo" itemtype="http://schema.skype.com/AMSImage" itemscope="png" width="300" height="150" alt="image" id="0-wch-d3-1" itemid="0-wch-d3-1"></p>"#
        );
    }

    #[test]
    fn only_image_extensions_count() {
        assert!(is_image_file(Path::new("/tmp/Screenshot.PNG")));
        assert!(!is_image_file(Path::new("/tmp/report.pdf")));
        assert!(!is_image_file(Path::new("/tmp/noext")));
    }

    fn uploaded(site_url: &str) -> UploadedFile {
        UploadedFile {
            id: "01ABCDEFGHIJKLMNOPQRSTUVWXYZ234567".to_string(),
            name: "contoso-cli-3.1.2.tgz".to_string(),
            web_url: format!("{}/Documents/Microsoft%20Teams%20Chat%20Files/contoso-cli-3.1.2.tgz", site_url),
            parent_reference: api::ParentReference {
                drive_id: "b!AbCdEfGhIjKlMnOpQrStUvWxYz0123456789AbCdEfGhIjKlMnOpQrStUvWxYz01".to_string(),
            },
            sharepoint_ids: api::SharepointIds {
                list_id: "2eb6b4c0-ffbe-4e7f-b2ac-911a4dcadac7".to_string(),
                list_item_unique_id: "17d0efd4-fc63-448c-b502-91adbe9d474f".to_string(),
                site_id: "21dba4e0-7dc3-422b-aabe-6e7cbba41cab".to_string(),
                site_url: site_url.to_string(),
                web_id: "3e5e9cc7-66c8-4944-bcda-8209b229b3c7".to_string(),
            },
        }
    }

    fn keys(value: &Value) -> Vec<String> {
        let mut keys: Vec<String> = value.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        keys
    }

    // A tgz sent from Teams in a one on one chat, with the permissionScope the files others sent
    // in chats have (this one had null)
    const TEAMS_CHAT_ENTRY: &str = r#"{"@type":"http://schema.skype.com/File","baseUrl":"https://contoso-my.sharepoint.com/personal/ana_contoso_com/","botFileProperties":{},"chicletBreadcrumbs":null,"fileChicletState":{"serviceName":"p2p","state":"active"},"fileInfo":{"fileUrl":"https://contoso-my.sharepoint.com/personal/ana_contoso_com/Documents/Microsoft%20Teams%20Chat%20Files/contoso-cli-3.1.2.tgz","itemId":"01ABCDEFGHIJKLMNOPQRSTUVWXYZ234567","serverRelativeUrl":"","shareId":"66eb0341-48b3-4a28-a4ad-529fcd75fba2","shareUrl":"https://contoso-my.sharepoint.com/:u:/g/personal/ana_contoso_com/IQAbCdEfGhIjKlMnOpQrStUvWxYz0123456789AbCdEfGh","siteUrl":"https://contoso-my.sharepoint.com/personal/ana_contoso_com/"},"fileName":"contoso-cli-3.1.2.tgz","filePreview":{"previewHeight":0,"previewUrl":"","previewWidth":0},"fileType":"tgz","id":"17d0efd4-fc63-448c-b502-91adbe9d474f","isUploadError":null,"itemid":"17d0efd4-fc63-448c-b502-91adbe9d474f","objectUrl":"https://contoso-my.sharepoint.com/personal/ana_contoso_com/Documents/Microsoft%20Teams%20Chat%20Files/contoso-cli-3.1.2.tgz","openUrl":null,"permissionScope":"Organization","progressComplete":null,"providerData":"","publication":null,"sharepointIds":{"driveId":"b!AbCdEfGhIjKlMnOpQrStUvWxYz0123456789AbCdEfGhIjKlMnOpQrStUvWxYz01","listId":"2eb6b4c0-ffbe-4e7f-b2ac-911a4dcadac7","listItemUniqueId":"17d0efd4-fc63-448c-b502-91adbe9d474f","siteId":"21dba4e0-7dc3-422b-aabe-6e7cbba41cab","siteUrl":"https://contoso-my.sharepoint.com/personal/ana_contoso_com","webId":"3e5e9cc7-66c8-4944-bcda-8209b229b3c7"},"site":null,"state":"active","title":"contoso-cli-3.1.2.tgz","type":"tgz","version":2}"#;

    // A file sent from Teams in a channel
    const TEAMS_CHANNEL_ENTRY: &str = r#"{"@type":"http://schema.skype.com/File","baseUrl":"https://contoso.sharepoint.com/sites/Engineering","botFileProperties":{},"chicletBreadcrumbs":null,"fileChicletState":{"serviceName":"teams","state":"active"},"fileInfo":{"fileUrl":"https://contoso.sharepoint.com/sites/Engineering/Shared Documents/Design/ROADMAP.md","itemId":null,"serverRelativeUrl":"","shareId":null,"shareUrl":null,"siteUrl":"https://contoso.sharepoint.com/sites/Engineering"},"fileName":"ROADMAP.md","filePreview":{"previewHeight":0,"previewUrl":"","previewWidth":0},"fileType":"md","id":"6cf7fb01-11d6-4cdb-a16f-369e6c31ae19","isUploadError":null,"itemid":"6cf7fb01-11d6-4cdb-a16f-369e6c31ae19","objectUrl":"https://contoso.sharepoint.com/sites/Engineering/Shared Documents/Design/ROADMAP.md","openUrl":null,"permissionScope":null,"progressComplete":null,"providerData":"","publication":{"level":null,"versionId":null},"sharepointIds":null,"site":{"dataLocationCode":null,"template":{"id":null}},"state":"active","title":"ROADMAP.md","type":"md","version":2}"#;

    #[test]
    fn chat_entry_matches_what_teams_sends() {
        let link = OrgLink {
            share_url: "https://contoso-my.sharepoint.com/:u:/g/personal/ana_contoso_com/IQAbCdEfGhIjKlMnOpQrStUvWxYz0123456789AbCdEfGh".to_string(),
            share_id: "66eb0341-48b3-4a28-a4ad-529fcd75fba2".to_string(),
        };
        let site = "https://contoso-my.sharepoint.com/personal/ana_contoso_com";
        let entry = file_entry(&uploaded(site), Some(&link), false);
        let teams: Value = serde_json::from_str(TEAMS_CHAT_ENTRY).unwrap();
        assert_eq!(entry, teams);
    }

    #[test]
    fn self_chat_entry_has_no_link() {
        let site = "https://contoso-my.sharepoint.com/personal/ana_contoso_com";
        let entry = file_entry(&uploaded(site), None, false);
        assert_eq!(entry["fileInfo"]["shareUrl"], Value::Null);
        assert_eq!(entry["fileInfo"]["shareId"], Value::Null);
        assert_eq!(entry["permissionScope"], Value::Null);
        assert_eq!(entry["fileChicletState"]["serviceName"], "p2p");
    }

    #[test]
    fn channel_entry_has_the_fields_teams_sends() {
        let site = "https://contoso.sharepoint.com/sites/Engineering";
        let entry = file_entry(&uploaded(site), None, true);
        let teams: Value = serde_json::from_str(TEAMS_CHANNEL_ENTRY).unwrap();
        assert_eq!(keys(&entry), keys(&teams));
        assert_eq!(keys(&entry["fileInfo"]), keys(&teams["fileInfo"]));
        for field in ["baseUrl", "fileChicletState", "filePreview", "sharepointIds", "publication", "site", "permissionScope"] {
            assert_eq!(entry[field], teams[field], "{}", field);
        }
        assert_eq!(entry["fileInfo"]["siteUrl"], site);
        assert_eq!(entry["fileInfo"]["itemId"], Value::Null);
        assert_eq!(entry["id"], "17d0efd4-fc63-448c-b502-91adbe9d474f");
    }

    #[test]
    fn a_sent_entry_reads_back_as_a_file() {
        let site = "https://contoso-my.sharepoint.com/personal/ana_contoso_com";
        let entry = file_entry(&uploaded(site), None, false);
        let file: api::File = serde_json::from_value(entry).unwrap();
        assert_eq!(file.file_name.as_deref(), Some("contoso-cli-3.1.2.tgz"));
        assert!(file.file_info.file_url.unwrap().ends_with("/contoso-cli-3.1.2.tgz"));
        assert_eq!(file.file_info.share_url, None);
    }

    #[test]
    fn a_renamed_upload_shows_its_new_name() {
        let site = "https://contoso-my.sharepoint.com/personal/ana_contoso_com";
        let mut renamed = uploaded(site);
        renamed.name = "contoso-cli-3.1.2 1.tgz".to_string();
        let mut draft = DraftFile {
            path: PathBuf::from("/tmp/contoso-cli-3.1.2.tgz"),
            file_name: "contoso-cli-3.1.2.tgz".to_string(),
            size: 10,
            uploaded: None,
        };
        assert_eq!(sending_file(&draft).file_name.as_deref(), Some("contoso-cli-3.1.2.tgz"));
        draft.uploaded = Some(renamed);
        assert_eq!(sending_file(&draft).file_name.as_deref(), Some("contoso-cli-3.1.2 1.tgz"));
    }

    #[test]
    fn non_images_become_files_and_folders_are_skipped() {
        let dir = std::env::temp_dir().join(format!("crews-attach-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let pdf = dir.join("Report.PDF");
        std::fs::write(&pdf, b"%PDF-1.4").unwrap();
        let shot = dir.join("shot.png");
        std::fs::write(&shot, png(4, 4)).unwrap();

        let attachments = load_attachments(&[pdf, shot, dir.clone()]);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(attachments.images.len(), 1);
        assert_eq!(attachments.files.len(), 1);
        assert_eq!((attachments.files[0].file_name.as_str(), attachments.files[0].size), ("Report.PDF", 8));
        assert_eq!(file_type("Report.PDF"), "pdf");
    }

    #[test]
    fn sizes_read_like_teams() {
        assert_eq!(format_size(512), "512 B");
        assert_eq!(format_size(2048), "2 KB");
        assert_eq!(format_size(5 * 1024 * 1024 + 300 * 1024), "5.3 MB");
    }
}
