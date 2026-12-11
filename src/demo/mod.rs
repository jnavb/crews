// Demo mode (cargo feature "demo"): Crews signed in to a made-up organization, for screenshots,
// trying the app without an account, and working on the UI offline.
//
// - api.rs takes the place of src/api.rs and answers from demo/org.json (fixtures.rs).
// - The demo keeps its own cache and settings folders (see utils::project_dirs), emptied at
//   every start, so it never touches a real account's tokens, chats or settings.
// - shoot.rs takes the README screenshots when CREWS_SHOOT is set.

pub mod fixtures;
pub mod shoot;

use crate::api::AccessToken;
use crate::settings::Settings;
use crate::utils::{project_dirs, save_to_cache};
use fixtures::FIXTURES;
use std::collections::HashMap;

// Starts every run from the same state: signed in, with the organization's lists in the cache
// as if it had been opened before, and default settings without notifications.
pub fn prepare() {
    if let Some(dirs) = project_dirs() {
        let _ = std::fs::remove_dir_all(dirs.cache_dir());
        let _ = std::fs::remove_dir_all(dirs.data_dir());
    }

    let refresh_token = AccessToken { value: "demo".to_string(), expires: u64::MAX };
    save_to_cache(crate::token_store::TOKENS_FILE, &HashMap::from([("refresh_token".to_string(), refresh_token)]));
    save_to_cache("teams.json", &FIXTURES.details.teams);
    save_to_cache("chats.json", &FIXTURES.details.chats);
    save_to_cache("users.json", &FIXTURES.users);
    save_to_cache("me.json", &FIXTURES.me);

    let mut settings = Settings::default();
    settings.notifications = false;
    settings.save();
}

pub fn presences() -> crate::websockets::Presences {
    FIXTURES.presences.clone()
}
