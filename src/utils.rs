use chrono::{DateTime, Datelike, Local, NaiveDate};
use directories::ProjectDirs;
use serde::de::DeserializeOwned;
use serde::Serialize;
use std::{
    env, fs, io::Write, path::{Path, PathBuf}, time::{SystemTime, UNIX_EPOCH}
};

pub fn truncate_name(name: String, max_length: usize) -> String {
    if name.len() > max_length {
        let cutoff = max_length.saturating_sub(3);
        let mut end = name.len();

        for (idx, _) in name.char_indices() {
            if idx > cutoff {
                end = idx;
                break;
            }
        }

        let mut truncated = name[..end].to_string();
        truncated.push_str("...");
        truncated
    } else {
        name.to_string()
    }
}

// ~/Library/Caches/local.crews and ~/Library/Application Support/local.crews on macOS.
// crews-login builds the same path itself, keep the two in sync. The demo build has folders of its
// own, so it never reads or overwrites a real account's.
pub fn project_dirs() -> Option<ProjectDirs> {
    ProjectDirs::from("", "local", if cfg!(feature = "demo") { "crews-demo" } else { "crews" })
}

// Moves the folders from when the app was called Squads, once. Rename never overwrites:
// when the new folder already exists the old one is left alone.
pub fn migrate_legacy_dirs() {
    let (Some(new), Some(old)) = (project_dirs(), ProjectDirs::from("", "ianterzo", "squads")) else {
        return;
    };
    let mut moves = vec![
        (old.cache_dir().to_path_buf(), new.cache_dir().to_path_buf()),
        (old.data_dir().to_path_buf(), new.data_dir().to_path_buf()),
    ];
    // WebKit data of the sign-in window, named after its binary
    if let Some(base) = directories::BaseDirs::new() {
        moves.push((base.cache_dir().join("squads-login"), base.cache_dir().join("crews-login")));
    }
    for (from, to) in moves {
        if from.exists() && !to.exists() {
            if let Some(parent) = to.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let _ = fs::rename(from, to);
        }
    }
}

pub fn save_to_cache<T>(filename: &str, content: &T)
where
    T: Serialize,
{
    let project_dirs = project_dirs();
    let mut cache_dir = project_dirs.unwrap().cache_dir().to_path_buf();
    fs::create_dir_all(cache_dir.clone()).expect("Failed to create cache directory");
    restrict_permissions(&cache_dir, 0o700);

    cache_dir.push(filename);

    let json = serde_json::to_string_pretty(content).expect("Failed to serialize content");
    write_atomic(&cache_dir, json.as_bytes()).unwrap();
}

// Several instances (one per git worktree) can share the cache, so write to a temp file and
// rename it into place: a reader never sees a half-written file.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let file_name = path.file_name().and_then(|name| name.to_str()).unwrap_or("cache");
    let tmp_path = path.with_file_name(format!(".{}.{}.tmp", file_name, std::process::id()));
    let mut file = private_file_options().open(&tmp_path)?;
    // The cache holds access tokens (and the refresh token when there is no credential store),
    // keep it readable only by the current user
    restrict_permissions(&tmp_path, 0o600);
    file.write_all(bytes)?;
    fs::rename(&tmp_path, path)
}

fn private_file_options() -> fs::OpenOptions {
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options
}

// Also fixes files and directories created by older versions with the default permissions
fn restrict_permissions(path: &Path, mode: u32) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(mode));
    }
    #[cfg(not(unix))]
    let _ = (path, mode);
}

pub fn get_cache<T: DeserializeOwned>(filename: &str) -> Option<T> {
    let project_dirs = project_dirs();

    let mut cache_dir = project_dirs.unwrap().cache_dir().to_path_buf();
    cache_dir.push(filename);

    if cache_dir.exists() {
        let file_content = fs::read_to_string(cache_dir).ok()?;
        serde_json::from_str(&file_content).ok()
    } else {
        None
    }
}

pub fn get_epoch_s() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

pub fn get_epoch_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis()
}

pub fn get_image_dir() -> PathBuf {
	asset_dir("CREWS_IMAGE_DIR", "images")
}

pub fn get_resource_dir() -> PathBuf {
	asset_dir("CREWS_RESOURCE_DIR", "resources")
}

// The env var wins; inside Crews.app the assets live in Contents/Resources next to the
// binary; otherwise (dev runs) they're resolved relative to the working directory.
fn asset_dir(var: &str, name: &str) -> PathBuf {
	if let Ok(dir) = env::var(var) {
		return PathBuf::from(dir);
	}
	env::current_exe()
		.ok()
		.and_then(|exe| Some(exe.parent()?.parent()?.join("Resources").join(name)))
		.filter(|dir| dir.is_dir())
		.unwrap_or_else(|| PathBuf::from(name))
}

// Teams deep links (https://teams.microsoft.com/l/...) opened with the msteams: scheme go
// straight to the desktop Teams app instead of through the browser.
pub fn teams_app_link(url: &str) -> Option<String> {
	let path = url.strip_prefix("https://teams.microsoft.com/l/")?;
	if path.starts_with("call/") || path.starts_with("meetup-join/") || path.starts_with("message/") {
		Some(format!("msteams:/l/{}", path))
	} else {
		None
	}
}

pub fn teams_call_link(user_principal_names: &[String], with_video: bool) -> String {
	let users = user_principal_names
		.iter()
		.map(|upn| urlencoding::encode(upn).into_owned())
		.collect::<Vec<_>>()
		.join(",");
	let mut url = format!("https://teams.microsoft.com/l/call/0/0?users={}", users);
	if with_video {
		url.push_str("&withVideo=true");
	}
	url
}

// Message links are written by other people, and other schemes (file:, smb:, app schemes) could
// start anything on the Mac
pub fn is_openable_link(url: &str) -> bool {
    url::Url::parse(url).is_ok_and(|url| matches!(url.scheme(), "https" | "http" | "mailto"))
}

// Where a link goes when its text doesn't say, so a link can't pass for another site
pub fn hidden_link_host(href: &str, text: &str) -> Option<String> {
    let url = url::Url::parse(href).ok()?;
    let host = url.host_str()?.trim_start_matches("www.").to_lowercase();

    let text = text.trim().to_lowercase();
    let text = text.strip_prefix("https://").or_else(|| text.strip_prefix("http://")).unwrap_or(&text);
    let text = text.strip_prefix("www.").unwrap_or(text);
    let shows_host = text
        .strip_prefix(host.as_str())
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', ':', '?', '#']));

    (!shows_host).then_some(host)
}

// webbrowser always hands the URL to a browser, so custom schemes go through the OS opener.
pub fn open_with_os(url: &str) -> std::io::Result<()> {
	#[cfg(target_os = "macos")]
	let mut command = std::process::Command::new("open");
	#[cfg(target_os = "windows")]
	let mut command = {
		// Not `cmd /C start`: cmd would treat the & in query strings as a command separator.
		let mut command = std::process::Command::new("rundll32");
		command.arg("url.dll,FileProtocolHandler");
		command
	};
	#[cfg(not(any(target_os = "macos", target_os = "windows")))]
	let mut command = std::process::Command::new("xdg-open");

	let status = command.arg(url).status()?;
	if status.success() {
		Ok(())
	} else {
		Err(std::io::Error::other(format!("opener exited with {}", status)))
	}
}

// Emoji always show in the default yellow, so drop the skin tone modifiers (U+1F3FB..U+1F3FF).
pub fn strip_skin_tones(text: &str) -> String {
    text.chars().filter(|c| !('\u{1F3FB}'..='\u{1F3FF}').contains(c)).collect()
}

// Same for reaction keys: "like-tone3" groups with (and shows as) "like"
pub fn strip_skin_tone_key(key: &str) -> &str {
    key.rsplit_once(['-', '_'])
        .filter(|(_, suffix)| {
            suffix.strip_prefix("tone").is_some_and(|tone| {
                !tone.is_empty() && tone.chars().all(|c| c.is_ascii_digit())
            })
        })
        .map_or(key, |(base, _)| base)
}

// Arrival times come from the server in UTC; show them in the local time zone
pub fn local_arrival_time(message: &crate::api::Message) -> Option<DateTime<Local>> {
    message
        .original_arrival_time
        .as_deref()
        .and_then(|time| DateTime::parse_from_rfc3339(time).ok())
        .map(|time| time.with_timezone(&Local))
}

// Label of a day divider: "Today", "Yesterday", the weekday within the last week, otherwise
// the full date
pub fn day_label(day: NaiveDate, today: NaiveDate) -> String {
    let days_ago = (today - day).num_days();
    match days_ago {
        0 => "Today".to_string(),
        1 => "Yesterday".to_string(),
        2..=6 => day.format("%A").to_string(),
        _ if day.year() == today.year() => day.format("%A, %-d %B").to_string(),
        _ => day.format("%A, %-d %B %Y").to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn teams_links_open_in_the_app() {
        assert_eq!(
            teams_app_link("https://teams.microsoft.com/l/message/19:a@unq.gbl.spaces/1?context=x").as_deref(),
            Some("msteams:/l/message/19:a@unq.gbl.spaces/1?context=x")
        );
        assert!(teams_app_link("https://teams.microsoft.com/l/meetup-join/x").is_some());
        assert_eq!(teams_app_link("https://teams.microsoft.com/l/file/x"), None);
        assert_eq!(teams_app_link("https://example.com/l/message/x"), None);
    }

    #[test]
    fn only_web_and_mail_links_open() {
        assert!(is_openable_link("https://contoso.com/x"));
        assert!(is_openable_link("http://example.com"));
        assert!(is_openable_link("mailto:someone@contoso.com"));

        assert!(!is_openable_link("file:///Applications/Calculator.app"));
        assert!(!is_openable_link("smb://attacker.example/share"));
        assert!(!is_openable_link("x-apple-systempreferences:com.apple.preference"));
        assert!(!is_openable_link("javascript:alert(1)"));
        assert!(!is_openable_link("not a url"));
    }

    #[test]
    fn links_show_their_host_unless_the_text_already_does() {
        assert_eq!(hidden_link_host("https://contoso.com/docs", "https://contoso.com/docs"), None);
        assert_eq!(hidden_link_host("https://www.contoso.com/docs", "contoso.com/docs"), None);
        assert_eq!(hidden_link_host("https://contoso.com", "Contoso.com"), None);

        assert_eq!(hidden_link_host("https://evil.example/x", "Release notes").as_deref(), Some("evil.example"));
        assert_eq!(
            hidden_link_host("https://contoso.com.evil.example", "https://contoso.com").as_deref(),
            Some("contoso.com.evil.example")
        );
        assert_eq!(
            hidden_link_host("https://evil.example", "https://contoso.com/evil.example").as_deref(),
            Some("evil.example")
        );
        assert_eq!(hidden_link_host("mailto:someone@contoso.com", "someone@contoso.com"), None);
    }

    fn date(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    #[test]
    fn day_label_is_relative_within_a_week_then_a_date() {
        let today = date("2026-10-29");
        assert_eq!(day_label(date("2026-10-29"), today), "Today");
        assert_eq!(day_label(date("2026-10-28"), today), "Yesterday");
        assert_eq!(day_label(date("2026-10-23"), today), "Friday");
        assert_eq!(day_label(date("2026-10-22"), today), "Thursday, 22 October");
        assert_eq!(day_label(date("2025-12-31"), today), "Wednesday, 31 December 2025");
    }

    #[test]
    fn skin_tone_reaction_keys_group_under_the_base_key() {
        assert_eq!(strip_skin_tone_key("like-tone2"), "like");
        assert_eq!(strip_skin_tone_key("yes_tone5"), "yes");
        assert_eq!(strip_skin_tone_key("like"), "like");
        assert_eq!(strip_skin_tone_key("stone"), "stone");
        assert_eq!(strip_skin_tone_key("1f603_grinningfacewithbigeyes"), "1f603_grinningfacewithbigeyes");
    }
}
