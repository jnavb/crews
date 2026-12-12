// Release builds on Windows run without a console window
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
// Interactive (authorization-code + PKCE) login helper for Crews.
//
// The OAuth device-code flow is blocked by many organizations' Conditional Access policies.
// This helper instead opens Microsoft's real sign-in page in a webview and completes the
// regular interactive login, then writes the resulting refresh token into the cache file Crews
// reads. With CREWS_KEYCHAIN=1 Crews moves it from there into the OS credential store
// (src/token_store.rs). Crews starts it from its login page; it can also be run by hand.
//
// Your password is typed into Microsoft's page inside the webview and never passes
// through this program.

use std::collections::HashMap;
use std::sync::mpsc::{Sender, channel};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use directories::ProjectDirs;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::WindowBuilder;
use wry::WebViewBuilder;

// Same client id the Teams desktop app uses.
const TEAMS_CLIENT_ID: &str = "1fec8e78-bce4-4aaf-ab1b-5451cc387264";
// The native-client redirect is a Microsoft-hosted page that just shows the authorization
// code in its URL; it's the redirect registered for this client's interactive flow. The
// webview intercepts the navigation to it and reads the code, so the page never loads.
const REDIRECT_URI: &str = "https://login.microsoftonline.com/common/oauth2/nativeclient";
// Resource (v1 endpoint), matching the token Crews' device-code path already produces.
const RESOURCE: &str = "https://api.spaces.skype.com";
const TENANT: &str = "organizations";

// Must match Crews' AccessToken (src/api_types.rs) so the main app can read it back.
#[derive(Serialize, Deserialize)]
struct AccessToken {
    value: String,
    expires: u64,
}

#[derive(Debug)]
enum LoginEvent {
    GotCode(String),
    Failed(String),
}

fn main() {
    // PKCE: a random verifier and its SHA-256 challenge.
    let mut verifier_bytes = [0u8; 32];
    rand::rng().fill_bytes(&mut verifier_bytes);
    let code_verifier = URL_SAFE_NO_PAD.encode(verifier_bytes);
    let code_challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(code_verifier.as_bytes()));

    let authorize_url = format!(
        "https://login.microsoftonline.com/{tenant}/oauth2/authorize\
         ?client_id={client_id}\
         &response_type=code\
         &response_mode=query\
         &redirect_uri={redirect}\
         &resource={resource}\
         &code_challenge={challenge}\
         &code_challenge_method=S256\
         &prompt=select_account",
        tenant = TENANT,
        client_id = TEAMS_CLIENT_ID,
        redirect = urlencoding::encode(REDIRECT_URI),
        resource = urlencoding::encode(RESOURCE),
        challenge = code_challenge,
    );

    let event_loop = EventLoopBuilder::<LoginEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    // WKWebView only receives Cmd+C/V/X when the app has a native Edit menu to route
    // those shortcuts through, so paste into the password field works. Build one.
    #[cfg(target_os = "macos")]
    install_edit_menu();

    let window = WindowBuilder::new()
        .with_title("Sign in to Teams")
        .build(&event_loop)
        .expect("Failed to create login window");

    // The navigation handler watches every URL the webview tries to load. When Microsoft
    // redirects back to the Teams redirect URI we grab the authorization code and stop,
    // so the webview never actually loads the Teams page.
    let nav_proxy = proxy.clone();
    let builder = WebViewBuilder::new()
        .with_url(&authorize_url)
        .with_navigation_handler(move |url: String| {
            if url.starts_with(REDIRECT_URI) {
                match extract_code(&url) {
                    Ok(code) => {
                        let _ = nav_proxy.send_event(LoginEvent::GotCode(code));
                    }
                    Err(e) => {
                        let _ = nav_proxy.send_event(LoginEvent::Failed(e));
                    }
                }
                return false; // don't navigate to the Teams page itself
            }
            true
        });
    let _webview = match build_webview(builder, &window) {
        Ok(webview) => webview,
        Err(e) => {
            // The last stderr line is what Crews shows on its login page
            eprintln!("Couldn't open the sign-in page: {e}");
            std::process::exit(1);
        }
    };

    let (done_tx, _done_rx) = channel::<()>();

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;

        match event {
            Event::UserEvent(LoginEvent::GotCode(code)) => {
                finish(&code, &code_verifier, &done_tx);
                *control_flow = ControlFlow::Exit;
            }
            Event::UserEvent(LoginEvent::Failed(err)) => {
                eprintln!("Login failed: {err}");
                std::process::exit(1);
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                eprintln!("Login window closed before completing sign-in.");
                // Crews reads this as cancelled rather than failed
                std::process::exit(2);
            }
            _ => {}
        }
    });
}

// On Linux the webview goes into the tao window's GTK box. wry's generic build() goes through a
// raw window handle, which it only supports on X11, so it failed on Wayland with
// UnsupportedWindowHandle. build_gtk works on both.
#[cfg(any(
    target_os = "linux",
    target_os = "dragonfly",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd"
))]
fn build_webview(builder: WebViewBuilder, window: &tao::window::Window) -> wry::Result<wry::WebView> {
    use tao::platform::unix::WindowExtUnix;
    use wry::WebViewBuilderExtUnix;

    match window.default_vbox() {
        Some(vbox) => builder.build_gtk(vbox),
        None => builder.build_gtk(window.gtk_window()),
    }
}

#[cfg(not(any(
    target_os = "linux",
    target_os = "dragonfly",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd"
)))]
fn build_webview(builder: WebViewBuilder, window: &tao::window::Window) -> wry::Result<wry::WebView> {
    builder.build(window)
}

// Pulls `code` (or an `error`) out of the redirect URL's query or fragment.
fn extract_code(redirect_url: &str) -> Result<String, String> {
    let parsed = url::Url::parse(redirect_url).map_err(|e| e.to_string())?;

    let mut code = None;
    let mut error = None;
    let mut error_description = None;

    let fragment_pairs = parsed
        .fragment()
        .map(|f| url::form_urlencoded::parse(f.as_bytes()).into_owned().collect::<Vec<_>>())
        .unwrap_or_default();

    for (key, value) in parsed.query_pairs().into_owned().chain(fragment_pairs) {
        match key.as_str() {
            "code" => code = Some(value),
            "error" => error = Some(value),
            "error_description" => error_description = Some(value),
            _ => {}
        }
    }

    if let Some(code) = code {
        Ok(code)
    } else if let Some(error) = error {
        Err(format!(
            "{error}{}",
            error_description.map(|d| format!(": {d}")).unwrap_or_default()
        ))
    } else {
        Err("Redirect did not contain an authorization code".to_string())
    }
}

fn finish(code: &str, code_verifier: &str, _done_tx: &Sender<()>) {
    match exchange_code(code, code_verifier).and_then(save_refresh_token) {
        Ok(()) => println!("Signed in. You can now run Crews."),
        Err(e) => {
            eprintln!("Failed to complete sign-in: {e}");
            std::process::exit(1);
        }
    }
}

// Trades the authorization code for a refresh token. Mirrors
// api::gen_refresh_token_from_code, using the blocking client so the helper needs no runtime.
fn exchange_code(code: &str, code_verifier: &str) -> Result<AccessToken, String> {
    let body = format!(
        "client_id={client_id}\
         &redirect_uri={redirect}\
         &resource={resource}\
         &code={code}\
         &code_verifier={verifier}\
         &grant_type=authorization_code",
        client_id = TEAMS_CLIENT_ID,
        redirect = urlencoding::encode(REDIRECT_URI),
        resource = urlencoding::encode(RESOURCE),
        code = urlencoding::encode(code),
        verifier = urlencoding::encode(code_verifier),
    );

    let client = reqwest::blocking::Client::new();
    let res = client
        .post(format!("https://login.microsoftonline.com/{TENANT}/oauth2/token"))
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(body)
        .send()
        .map_err(|e| e.to_string())?;

    if !res.status().is_success() {
        let status = res.status();
        let text = res.text().unwrap_or_default();
        return Err(format!("token endpoint returned {status}: {text}"));
    }

    let data: HashMap<String, serde_json::Value> = res.json().map_err(|e| e.to_string())?;
    let value = data
        .get("refresh_token")
        .and_then(|v| v.as_str())
        .ok_or("response had no refresh_token")?
        .to_string();
    // The v1 token endpoint returns expires_in as a JSON string; v2 as a number.
    let expires_in = data
        .get("expires_in")
        .and_then(|v| v.as_u64().or_else(|| v.as_str()?.parse().ok()))
        .ok_or("response had no expires_in")?;

    Ok(AccessToken {
        value,
        expires: now() + expires_in,
    })
}

// Writes { "refresh_token": <token> } to access_tokens.json, owner-readable only, where Crews
// looks for it. With CREWS_KEYCHAIN=1 Crews moves it into the keychain and out of the file on its
// next read (at once when it started this helper). The helper doesn't write the keychain itself: on macOS the item would
// then belong to this binary, and Crews would be asked to Allow access to it.
fn save_refresh_token(refresh_token: AccessToken) -> Result<(), String> {
    // Must match utils::project_dirs in the main app
    let project_dirs =
        ProjectDirs::from("", "local", "crews").ok_or("could not locate the cache directory")?;
    let cache_dir = project_dirs.cache_dir().to_path_buf();
    std::fs::create_dir_all(&cache_dir).map_err(|e| e.to_string())?;
    restrict(&cache_dir, 0o700);

    let mut tokens: HashMap<String, AccessToken> = HashMap::new();
    tokens.insert("refresh_token".to_string(), refresh_token);

    let path = cache_dir.join("access_tokens.json");
    // Written to a temp file and renamed into place so a running Crews never reads half a file
    let tmp_path = cache_dir.join(format!(".access_tokens.json.{}.tmp", std::process::id()));
    let json = serde_json::to_string_pretty(&tokens).map_err(|e| e.to_string())?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp_path)
            .map_err(|e| e.to_string())?;
        file.write_all(json.as_bytes()).map_err(|e| e.to_string())?;
    }
    #[cfg(not(unix))]
    std::fs::write(&tmp_path, json).map_err(|e| e.to_string())?;

    restrict(&tmp_path, 0o600);
    std::fs::rename(&tmp_path, &path).map_err(|e| e.to_string())
}

fn restrict(path: &std::path::Path, mode: u32) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
    }
    #[cfg(not(unix))]
    let _ = (path, mode);
}

// Adds a menu bar with standard Edit actions. The predefined items carry their
// native selectors and shortcuts (Cmd+C/V/X/A), which the focused webview responds to.
#[cfg(target_os = "macos")]
fn install_edit_menu() {
    use muda::{Menu, PredefinedMenuItem, Submenu};

    let menu = Menu::new();

    let app_menu = Submenu::new("Crews Login", true);
    let _ = app_menu.append(&PredefinedMenuItem::quit(None));

    let edit_menu = Submenu::new("Edit", true);
    let _ = edit_menu.append_items(&[
        &PredefinedMenuItem::undo(None),
        &PredefinedMenuItem::redo(None),
        &PredefinedMenuItem::separator(),
        &PredefinedMenuItem::cut(None),
        &PredefinedMenuItem::copy(None),
        &PredefinedMenuItem::paste(None),
        &PredefinedMenuItem::select_all(None),
    ]);

    let _ = menu.append(&app_menu);
    let _ = menu.append(&edit_menu);
    menu.init_for_nsapp();

    // The event loop never returns, so keep the menu alive for the process lifetime.
    std::mem::forget(menu);
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
}
