use crate::api::{AccessToken, gen_skype_token, gen_token, renew_refresh_token};
use crate::token_store;
use crate::utils::get_epoch_s;
use iced::Task;
use serde::{Deserialize, Serialize};
use std::future::Future;
use std::sync::{Arc, LazyLock};
use std::{collections::HashMap, sync::RwLock};
extern crate reqwest;

#[derive(Debug, Clone)]
pub enum AuthError {
    TokenExpired(String),
    Other(String),
}

fn classify_auth_error(err: &str) -> AuthError {
    if err.contains("AADSTS700082")
        || err.contains("AADSTS50173")
        || err.contains("AADSTS70000")
        || err.contains("AADSTS700084")
        || err.contains("invalid_grant")
    {
        AuthError::TokenExpired(err.to_string())
    } else {
        AuthError::Other(err.to_string())
    }
}

#[derive(Serialize, Deserialize, Debug)]
pub struct AuthorizationCode {
    pub code: String,
    pub code_verifier: String,
}

#[derive(Serialize, Deserialize, Debug)]
pub struct Cookie {
    pub name: String,
    pub value: String,
    pub domain: Option<String>,
}

#[derive(Serialize, Deserialize, Debug)]
struct AuthorizationInfo {
    authorization_codes: Option<AuthorizationCode>,
    cookies: Option<Vec<Cookie>>,
    success: bool,
}

pub async fn get_or_gen_token(
    access_tokens: Arc<RwLock<HashMap<String, AccessToken>>>,
    scope: &str,
    tenant: &str,
) -> Result<AccessToken, AuthError> {
    let used = current_refresh_token(&access_tokens);
    match try_get_or_gen_token(access_tokens.clone(), scope, tenant).await {
        // Another request, another instance or crews-login may have stored a newer refresh token
        // than the one that just failed, retry with it before signing everyone out.
        Err(AuthError::TokenExpired(_)) if adopt_other_refresh_token(&access_tokens, used.as_ref()) => {
            let used = current_refresh_token(&access_tokens);
            try_get_or_gen_token(access_tokens.clone(), scope, tenant)
                .await
                .inspect_err(|e| forget_refresh_token(&access_tokens, used.as_ref(), e))
        }
        result => result.inspect_err(|e| forget_refresh_token(&access_tokens, used.as_ref(), e)),
    }
}

fn current_refresh_token(access_tokens: &RwLock<HashMap<String, AccessToken>>) -> Option<AccessToken> {
    access_tokens.read().unwrap().get("refresh_token").cloned()
}

// Makes sure the refresh token in memory isn't the one that failed, taking the stored one when
// that differs. Returns whether there is another token to retry with.
fn adopt_other_refresh_token(
    access_tokens: &RwLock<HashMap<String, AccessToken>>,
    failed: Option<&AccessToken>,
) -> bool {
    let stored = token_store::store().load_refresh_token();
    let mut tokens = access_tokens.write().unwrap();
    if tokens.get("refresh_token").is_some_and(|token| Some(token) != failed) {
        return true;
    }
    match stored {
        Some(stored) if Some(&stored) != failed => {
            tokens.insert("refresh_token".to_string(), stored);
            true
        }
        _ => false,
    }
}

// Drops the refresh token that failed, but not one that replaced it meanwhile, in memory or in
// the shared store, so one request can't sign out a token another request or instance just got.
fn forget_refresh_token(
    access_tokens: &RwLock<HashMap<String, AccessToken>>,
    failed: Option<&AccessToken>,
    err: &AuthError,
) {
    if !matches!(err, AuthError::TokenExpired(_)) {
        return;
    }

    {
        let mut tokens = access_tokens.write().unwrap();
        if tokens.get("refresh_token") == failed {
            tokens.remove("refresh_token");
        }
    }

    token_store::store().forget(failed);
}

// Saves the tokens: the refresh token to the credential store, the access tokens to the cache.
// A newer stored refresh token wins, so an instance started before a re-login doesn't overwrite
// the fresh token with its stale one.
// Works on a copy, so requests needing the map don't wait while the keychain asks to Allow access.
fn save_tokens(access_tokens: &RwLock<HashMap<String, AccessToken>>) {
    let mut tokens = access_tokens.read().unwrap().clone();
    let ours = tokens.get("refresh_token").cloned();
    token_store::store().save_all(&mut tokens);
    if let Some(kept) = tokens.remove("refresh_token")
        && Some(&kept) != ours.as_ref()
    {
        let mut tokens = access_tokens.write().unwrap();
        // Unless this request already replaced it with a newer one meanwhile
        if tokens.get("refresh_token").is_none_or(|token| token.expires < kept.expires) {
            tokens.insert("refresh_token".to_string(), kept);
        }
    }
}

// One renewal at a time: twenty pictures on screen when a token expires ask Microsoft for a new
// one once, and the rest take it from the map
static RENEWAL: LazyLock<tokio::sync::Mutex<()>> = LazyLock::new(Default::default);

// Seconds a token must still be valid to be used, so it doesn't expire on the way
const EXPIRY_MARGIN: u64 = 60;

fn still_valid(token: &AccessToken) -> bool {
    token.expires >= get_epoch_s() + EXPIRY_MARGIN
}

async fn try_get_or_gen_token(
    access_tokens: Arc<RwLock<HashMap<String, AccessToken>>>,
    scope: &str,
    tenant: &str,
) -> Result<AccessToken, AuthError> {
    let cached = {
        let tokens = access_tokens.read().unwrap();
        let refresh_valid = tokens.get("refresh_token").is_some_and(|token| token.expires >= get_epoch_s());
        tokens.get(scope).filter(|token| refresh_valid && still_valid(token)).cloned()
    };
    if let Some(token) = cached {
        return Ok(token);
    }

    // Whoever held the lock before may have renewed it already, which renew_token checks first
    let _renewing = RENEWAL.lock().await;
    renew_token(access_tokens, scope, tenant).await
}

async fn renew_token(
    access_tokens: Arc<RwLock<HashMap<String, AccessToken>>>,
    scope: &str,
    tenant: &str,
) -> Result<AccessToken, AuthError> {
    let refresh_token = {
        let tokens = access_tokens.read().unwrap();
        tokens
            .get("refresh_token")
            .cloned()
            .ok_or_else(|| AuthError::TokenExpired("No refresh token found".to_string()))?
    };

    let refresh_token = if refresh_token.expires < get_epoch_s() {
        match renew_refresh_token(&refresh_token, tenant).await {
            Ok(new_token) => {
                let mut tokens = access_tokens.write().unwrap();
                tokens.insert("refresh_token".to_string(), new_token.clone());
                new_token
            }
            Err(e) => return Err(classify_auth_error(&e)),
        }
    } else {
        refresh_token
    };

    let maybe_token = {
        let tokens = access_tokens.read().unwrap();
        tokens.get(scope).cloned()
    };

    if let Some(token) = maybe_token {
        if still_valid(&token) {
            return Ok(token);
        }
    }

    match gen_token(&refresh_token, scope, tenant).await {
        Ok(new_token) => {
            {
                let mut tokens = access_tokens.write().unwrap();
                tokens.insert(scope.to_string(), new_token.clone());
            }
            save_tokens(&access_tokens);
            Ok(new_token)
        }
        Err(e) => Err(classify_auth_error(&e)),
    }
}

pub async fn get_or_gen_skype_token(
    access_tokens: Arc<RwLock<HashMap<String, AccessToken>>>,
    access_token: AccessToken,
) -> Result<AccessToken, AuthError> {
    let cached = || access_tokens.read().unwrap().get("skype_token").filter(|token| still_valid(token)).cloned();
    if let Some(token) = cached() {
        return Ok(token);
    }
    let _renewing = RENEWAL.lock().await;
    if let Some(token) = cached() {
        return Ok(token);
    }
    let new_token = gen_skype_token(&access_token)
        .await
        .map_err(|e| AuthError::Other(e.to_string()))?;

    {
        let mut tokens = access_tokens.write().unwrap();
        tokens.insert("skype_token".to_string(), new_token.clone());
    }

    save_tokens(&access_tokens);

    Ok(new_token)
}

pub fn authenticated_task<T, F, Fut, Msg>(
    access_tokens: Arc<RwLock<HashMap<String, AccessToken>>>,
    scope: &str,
    tenant: &str,
    action: F,
    callback: impl FnOnce(Result<T, AuthError>) -> Msg + Send + 'static,
) -> Task<Msg>
where
    F: FnOnce(AccessToken) -> Fut + Send + 'static,
    Fut: Future<Output = T> + Send,
    T: Send + 'static,
    Msg: Send + 'static,
{
    let scope = scope.to_string();
    let tenant = tenant.to_string();
    Task::perform(
        async move {
            match get_or_gen_token(access_tokens, &scope, &tenant).await {
                Ok(token) => Ok(action(token).await),
                Err(e) => Err(e),
            }
        },
        callback,
    )
}
