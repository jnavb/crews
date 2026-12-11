// Where the refresh token lives.
//
// The refresh token is long-lived and mints access tokens for chats, Graph, SharePoint and search,
// so it is kept in the OS credential store (the login keychain on macOS, the Secret Service on
// Linux), under the service "local.crews" and account "refresh_token". The short-lived access
// tokens (about an hour) stay in access_tokens.json in the cache folder, owner-readable only.
//
// access_tokens.json still carries a refresh token in three cases:
// - crews-login hands a new one over through it; the next load moves it into the keychain;
// - versions before the keychain kept it there; the first load moves it the same way;
// - the credential store can't be used (no Secret Service running, access denied): the token is
//   then saved in the file as before, so signing in keeps working.
//
// Several instances (one per worktree) share both the file and the keychain item, so every load
// reads the store again, and the newer token (later expiry) wins over an older one.

use crate::api_types::AccessToken;
use crate::utils::{project_dirs, write_atomic};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

pub const TOKENS_FILE: &str = "access_tokens.json";
const REFRESH_TOKEN: &str = "refresh_token";
const KEYCHAIN_SERVICE: &str = "local.crews";

// Abstracts the credential store so the logic can be tested without touching the real keychain
pub trait Secrets {
    // Ok(None) when the store works but has no token
    fn get(&self) -> Result<Option<String>, String>;
    fn set(&self, secret: &str) -> Result<(), String>;
    fn delete(&self) -> Result<(), String>;
}

pub struct Keychain {
    service: String,
}

impl Keychain {
    pub fn new(service: &str) -> Self {
        Self { service: service.to_string() }
    }

    fn entry(&self) -> Result<keyring::Entry, String> {
        keyring::Entry::new(&self.service, REFRESH_TOKEN).map_err(|e| e.to_string())
    }
}

impl Secrets for Keychain {
    fn get(&self) -> Result<Option<String>, String> {
        match self.entry()?.get_password() {
            Ok(secret) => Ok(Some(secret)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    fn set(&self, secret: &str) -> Result<(), String> {
        self.entry()?.set_password(secret).map_err(|e| e.to_string())
    }

    fn delete(&self) -> Result<(), String> {
        match self.entry()?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }
}

// The demo build signs in with a fake token and must never touch the real keychain item
pub struct FileOnly;

impl Secrets for FileOnly {
    fn get(&self) -> Result<Option<String>, String> {
        Err("credential store disabled".to_string())
    }
    fn set(&self, _: &str) -> Result<(), String> {
        Err("credential store disabled".to_string())
    }
    fn delete(&self) -> Result<(), String> {
        Ok(())
    }
}

pub struct TokenStore<S: Secrets> {
    secrets: S,
    file: PathBuf,
}

pub fn store() -> TokenStore<Box<dyn Secrets>> {
    let file = project_dirs()
        .map(|dirs| dirs.cache_dir().join(TOKENS_FILE))
        .unwrap_or_else(|| PathBuf::from(TOKENS_FILE));
    let secrets: Box<dyn Secrets> = if cfg!(feature = "demo") {
        Box::new(FileOnly)
    } else {
        Box::new(Keychain::new(KEYCHAIN_SERVICE))
    };
    TokenStore::new(secrets, file)
}

impl Secrets for Box<dyn Secrets> {
    fn get(&self) -> Result<Option<String>, String> {
        (**self).get()
    }
    fn set(&self, secret: &str) -> Result<(), String> {
        (**self).set(secret)
    }
    fn delete(&self) -> Result<(), String> {
        (**self).delete()
    }
}

impl<S: Secrets> TokenStore<S> {
    pub fn new(secrets: S, file: PathBuf) -> Self {
        Self { secrets, file }
    }

    // The refresh token, moving one found in the file into the credential store
    pub fn load_refresh_token(&self) -> Option<AccessToken> {
        let stored = match self.secrets.get() {
            Ok(secret) => Ok(secret.and_then(|secret| serde_json::from_str::<AccessToken>(&secret).ok())),
            Err(e) => Err(e),
        };
        let in_file = read_tokens(&self.file).and_then(|mut tokens| tokens.remove(REFRESH_TOKEN));

        let Some(in_file) = in_file else {
            return stored.unwrap_or_else(|e| {
                eprintln!("Could not read the refresh token from the credential store: {e}");
                None
            });
        };
        match stored {
            // Already in the store, or the store has a newer one: drop the file's copy
            Ok(Some(stored)) if stored.expires >= in_file.expires => {
                self.remove_from_file(&in_file);
                Some(stored)
            }
            Ok(_) => {
                match self.put(&in_file) {
                    Ok(()) => self.remove_from_file(&in_file),
                    Err(e) => eprintln!("Keeping the refresh token in {TOKENS_FILE}: {e}"),
                }
                Some(in_file)
            }
            // The store can't be read: the file is all there is
            Err(_) => Some(in_file),
        }
    }

    // The access tokens of the file with the refresh token, wherever it is kept
    pub fn load_all(&self) -> HashMap<String, AccessToken> {
        let refresh_token = self.load_refresh_token();
        let mut tokens = read_tokens(&self.file).unwrap_or_default();
        tokens.remove(REFRESH_TOKEN);
        if let Some(refresh_token) = refresh_token {
            tokens.insert(REFRESH_TOKEN.to_string(), refresh_token);
        }
        tokens
    }

    // Saves the tokens, keeping the stored refresh token when it is newer than ours so an instance
    // started before a re-login doesn't overwrite the fresh token with its stale one. Updates
    // `tokens` with the refresh token that was kept.
    pub fn save_all(&self, tokens: &mut HashMap<String, AccessToken>) {
        let stored = self.load_refresh_token();
        if let Some(stored) = &stored {
            let ours_expires = tokens.get(REFRESH_TOKEN).map_or(0, |token| token.expires);
            if stored.expires > ours_expires {
                tokens.insert(REFRESH_TOKEN.to_string(), stored.clone());
            }
        }

        let mut to_file = tokens.clone();
        if let Some(refresh_token) = tokens.get(REFRESH_TOKEN) {
            let in_store = stored.as_ref() == Some(refresh_token) && !self.file_has(refresh_token);
            if in_store || self.put(refresh_token).is_ok() {
                to_file.remove(REFRESH_TOKEN);
            } else {
                eprintln!("Could not save the refresh token in the credential store, keeping it in {TOKENS_FILE}");
            }
        }
        write_tokens(&self.file, &to_file);
    }

    // Drops the refresh token that failed, but not one that replaced it meanwhile, so one request
    // can't sign out a token another request or instance just got.
    pub fn forget(&self, failed: Option<&AccessToken>) {
        let current = self.load_refresh_token();
        if current.is_none() || current.as_ref() == failed {
            if let Err(e) = self.secrets.delete() {
                eprintln!("Could not delete the refresh token from the credential store: {e}");
            }
            let _ = fs::remove_file(&self.file);
        }
    }

    fn put(&self, token: &AccessToken) -> Result<(), String> {
        let secret = serde_json::to_string(token).map_err(|e| e.to_string())?;
        self.secrets.set(&secret)
    }

    fn file_has(&self, token: &AccessToken) -> bool {
        read_tokens(&self.file).is_some_and(|tokens| tokens.get(REFRESH_TOKEN) == Some(token))
    }

    // Removes the refresh token from the file, unless another one was written there meanwhile
    fn remove_from_file(&self, token: &AccessToken) {
        if let Some(mut tokens) = read_tokens(&self.file)
            && tokens.get(REFRESH_TOKEN) == Some(token)
        {
            tokens.remove(REFRESH_TOKEN);
            write_tokens(&self.file, &tokens);
        }
    }
}

fn read_tokens(path: &Path) -> Option<HashMap<String, AccessToken>> {
    serde_json::from_str(&fs::read_to_string(path).ok()?).ok()
}

fn write_tokens(path: &Path, tokens: &HashMap<String, AccessToken>) {
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
        }
    }
    let json = serde_json::to_string_pretty(tokens).expect("Failed to serialize the tokens");
    if let Err(e) = write_atomic(path, json.as_bytes()) {
        eprintln!("Could not write {}: {e}", path.display());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[derive(Default)]
    struct Memory {
        secret: RefCell<Option<String>>,
        broken: bool,
    }

    impl Secrets for &Memory {
        fn get(&self) -> Result<Option<String>, String> {
            if self.broken { Err("no store".into()) } else { Ok(self.secret.borrow().clone()) }
        }
        fn set(&self, secret: &str) -> Result<(), String> {
            if self.broken {
                return Err("no store".into());
            }
            *self.secret.borrow_mut() = Some(secret.to_string());
            Ok(())
        }
        fn delete(&self) -> Result<(), String> {
            *self.secret.borrow_mut() = None;
            Ok(())
        }
    }

    fn token(value: &str, expires: u64) -> AccessToken {
        AccessToken { value: value.to_string(), expires }
    }

    fn temp_file(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("crews-token-store-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir.join(TOKENS_FILE)
    }

    fn stored(memory: &Memory) -> Option<AccessToken> {
        memory.secret.borrow().as_deref().map(|s| serde_json::from_str(s).unwrap())
    }

    #[test]
    fn migrates_a_plain_text_refresh_token() {
        let file = temp_file("migrate");
        let old = HashMap::from([
            (REFRESH_TOKEN.to_string(), token("refresh", 100)),
            ("scope".to_string(), token("access", 50)),
        ]);
        write_tokens(&file, &old);
        let memory = Memory::default();
        let store = TokenStore::new(&memory, file.clone());

        let tokens = store.load_all();

        assert_eq!(tokens, old);
        assert_eq!(stored(&memory), Some(token("refresh", 100)));
        let on_disk = read_tokens(&file).unwrap();
        assert!(!on_disk.contains_key(REFRESH_TOKEN));
        assert_eq!(on_disk.get("scope"), Some(&token("access", 50)));
        assert!(!fs::read_to_string(&file).unwrap().contains("\"refresh\""));
    }

    #[test]
    fn a_handed_over_token_replaces_an_older_stored_one() {
        // crews-login writes the file while the keychain still has the previous login
        let file = temp_file("handover");
        write_tokens(&file, &HashMap::from([(REFRESH_TOKEN.to_string(), token("new", 200))]));
        let memory = Memory::default();
        let store = TokenStore::new(&memory, file.clone());
        store.put(&token("old", 100)).unwrap();

        assert_eq!(store.load_refresh_token(), Some(token("new", 200)));
        assert_eq!(stored(&memory), Some(token("new", 200)));
        assert!(read_tokens(&file).unwrap().is_empty());
    }

    #[test]
    fn a_stale_file_token_does_not_replace_a_newer_stored_one() {
        let file = temp_file("stale");
        write_tokens(&file, &HashMap::from([(REFRESH_TOKEN.to_string(), token("old", 100))]));
        let memory = Memory::default();
        let store = TokenStore::new(&memory, file.clone());
        store.put(&token("new", 200)).unwrap();

        assert_eq!(store.load_refresh_token(), Some(token("new", 200)));
        assert!(read_tokens(&file).unwrap().is_empty());
    }

    #[test]
    fn saves_access_tokens_to_the_file_and_the_refresh_token_to_the_store() {
        let file = temp_file("save");
        let memory = Memory::default();
        let store = TokenStore::new(&memory, file.clone());
        let mut tokens = HashMap::from([
            (REFRESH_TOKEN.to_string(), token("refresh", 100)),
            ("scope".to_string(), token("access", 50)),
        ]);

        store.save_all(&mut tokens);

        assert_eq!(stored(&memory), Some(token("refresh", 100)));
        assert_eq!(read_tokens(&file).unwrap(), HashMap::from([("scope".to_string(), token("access", 50))]));
        assert_eq!(store.load_all(), tokens);
    }

    #[test]
    fn saving_keeps_a_newer_token_another_instance_stored() {
        let file = temp_file("newer");
        let memory = Memory::default();
        let store = TokenStore::new(&memory, file.clone());
        store.put(&token("fresh", 300)).unwrap();
        let mut tokens = HashMap::from([(REFRESH_TOKEN.to_string(), token("stale", 100))]);

        store.save_all(&mut tokens);

        assert_eq!(tokens.get(REFRESH_TOKEN), Some(&token("fresh", 300)));
        assert_eq!(stored(&memory), Some(token("fresh", 300)));
    }

    #[test]
    fn falls_back_to_the_file_without_a_store() {
        let file = temp_file("fallback");
        let memory = Memory { broken: true, ..Default::default() };
        let store = TokenStore::new(&memory, file.clone());
        let mut tokens = HashMap::from([(REFRESH_TOKEN.to_string(), token("refresh", 100))]);

        store.save_all(&mut tokens);

        assert_eq!(read_tokens(&file).unwrap(), tokens);
        assert_eq!(store.load_refresh_token(), Some(token("refresh", 100)));
    }

    #[test]
    fn forgets_only_the_token_that_failed() {
        let file = temp_file("forget");
        let memory = Memory::default();
        let store = TokenStore::new(&memory, file.clone());
        store.put(&token("replaced", 200)).unwrap();

        store.forget(Some(&token("failed", 100)));
        assert_eq!(store.load_refresh_token(), Some(token("replaced", 200)));

        store.forget(Some(&token("replaced", 200)));
        assert_eq!(store.load_refresh_token(), None);
    }

    // Uses the real credential store under a test service name. Ignored by default: on Linux it
    // needs a Secret Service, and on macOS a rebuilt test binary may be asked to Allow access.
    // cargo +nightly test token_store -- --ignored
    #[test]
    #[ignore]
    fn round_trips_through_the_real_keychain() {
        let file = temp_file("keychain");
        let keychain = Keychain::new("local.crews-test");
        let store = TokenStore::new(keychain, file.clone());
        write_tokens(&file, &HashMap::from([(REFRESH_TOKEN.to_string(), token("refresh", 100))]));

        assert_eq!(store.load_refresh_token(), Some(token("refresh", 100)));
        assert!(read_tokens(&file).unwrap().is_empty());
        assert_eq!(store.load_refresh_token(), Some(token("refresh", 100)));

        store.forget(Some(&token("refresh", 100)));
        assert_eq!(Keychain::new("local.crews-test").get(), Ok(None));
    }
}
