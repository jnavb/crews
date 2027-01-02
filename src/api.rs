#![deny(clippy::unwrap_used)]

pub use crate::api_types::*; // expose the type
use crate::org_boundary;
use crate::region;
use anyhow::{Context, Result, anyhow};
use bytes::Bytes;
use reqwest::header::{CONTENT_RANGE, HeaderMap, HeaderName, HeaderValue, LOCATION, RETRY_AFTER};
use reqwest::{Client, ClientBuilder, Method, StatusCode};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::Read;
use std::path::Path;
use std::sync::{LazyLock, Mutex, OnceLock, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const LOG_REQUESTS: bool = false;
const TEAMS_CLIENT_ID: &str = "1fec8e78-bce4-4aaf-ab1b-5451cc387264";
// The Teams web platform (1415) and build Crews presents itself as
pub const TEAMS_CLIENT_VERSION: &str = "1415/25040319109";

// Shared by every request so connections and TLS sessions are reused. The timeouts keep a dead
// connection from hanging a request forever, without cutting off long downloads.
pub static CLIENT: LazyLock<Client> = LazyLock::new(|| {
    client_builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .expect("Failed to build the HTTP client")
});
pub static REDIRECTING_CLIENT: LazyLock<Client> =
    LazyLock::new(|| client_builder().build().expect("Failed to build the HTTP client"));

fn client_builder() -> ClientBuilder {
    Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(Duration::from_secs(60))
}

// Parses straight into the type, and only pretty-prints the body when that fails to show the
// line that didn't match
fn parse_json<T: DeserializeOwned>(body: &str) -> Result<T, Box<dyn std::error::Error>> {
    serde_json::from_str(body).map_err(|err| {
        eprintln!("Error occurred while serializing: {}", err);
        let pretty_json = serde_json::from_str::<Value>(body)
            .and_then(|value| serde_json::to_string_pretty(&value));
        if let Ok(pretty_json) = pretty_json
            && let Err(pretty_err) = serde_json::from_str::<T>(&pretty_json)
            && let Some(line) = pretty_json.lines().nth(pretty_err.line().saturating_sub(1))
        {
            eprintln!("Line: {}", line);
        }
        err.into()
    })
}

fn get_epoch_s() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub async fn gen_refresh_token_from_code(
    code: &str,
    code_verifier: &str,
    tenant_id: &str,
) -> Result<AccessToken, Box<dyn std::error::Error>> {
    let url = format!(
        "https://login.microsoftonline.com/{}/oauth2/v2.0/token",
        tenant_id
    );
    if LOG_REQUESTS {
        println!("Log: POST {}", url);
    }

    let mut headers = HeaderMap::new();
    headers.insert(
        HeaderName::from_static("origin"),
        HeaderValue::from_static("https://teams.microsoft.com"),
    );

    let body = format!(
        "client_id={}&\
    redirect_uri=https://teams.microsoft.com/v2&\
    scope=https://ic3.teams.office.com/.default openid profile offline_access&\
    code={}&\
    code_verifier={}&\
    grant_type=authorization_code&\
    claims={{\"access_token\":{{\"xms_cc\":{{\"values\":[\"CP1\"]}}}}}}",
        TEAMS_CLIENT_ID, code, code_verifier
    );

    let client = &*CLIENT;

    let res = client.post(url).headers(headers).body(body).send().await?;

    if !res.status().is_success() {
        let error_message = format!(
            "Status code: {}, Response body: {}",
            res.status(),
            res.text().await?
        );
        return Err(error_message.into());
    }

    let token_data: HashMap<String, Value> = res.json().await?;
    if let (Some(value), Some(expires_in)) = (
        token_data.get("refresh_token").and_then(Value::as_str),
        token_data.get("expires_in").and_then(Value::as_u64),
    ) {
        let refresh_token = AccessToken {
            value: value.to_string(),
            expires: get_epoch_s() + expires_in,
        };

        Ok(refresh_token)
    } else {
        Err("Response does not have a value or a refresh_token.".into())
    }
}

pub async fn renew_refresh_token(
    refresh_token: &AccessToken,
    tenant_id: &str,
) -> Result<AccessToken, String> {
    let url = format!(
        "https://login.microsoftonline.com/{}/oauth2/v2.0/token",
        tenant_id
    );
    if LOG_REQUESTS {
        println!("Log: POST {}", url);
    }
    let mut headers = HeaderMap::new();
    headers.insert(
        HeaderName::from_static("origin"),
        HeaderValue::from_static("https://teams.microsoft.com"),
    );

    let body = format!(
        "client_id={}&\
        scope=openid profile offline_access&\
        grant_type=refresh_token&\
        client_info=1&\
        x-client-SKU=msal.js.browser&\
        x-client-VER=3.7.1&\
        refresh_token={}",
        TEAMS_CLIENT_ID, refresh_token.value
    );

    let client = &*CLIENT;
    let res = client
        .post(url)
        .headers(headers)
        .body(body)
        .send()
        .await
        .map_err(|err| err.to_string())?;

    if !res.status().is_success() {
        let error_message = format!(
            "Status code: {}, Response body: {}",
            res.status(),
            res.text().await.unwrap_or_default()
        );
        return Err(error_message);
    }

    let token_data: HashMap<String, Value> = res.json().await.map_err(|err| err.to_string())?;

    if let (Some(value), Some(expires_in)) = (
        token_data.get("refresh_token").and_then(Value::as_str),
        token_data.get("expires_in").and_then(Value::as_u64),
    ) {
        let refresh_token = AccessToken {
            value: value.to_string(),
            expires: get_epoch_s() + expires_in,
        };

        Ok(refresh_token)
    } else {
        Err("Response does not have a expiration or a refresh_token.".to_string())
    }
}

pub async fn gen_token(
    refresh_token: &AccessToken,
    scope: &str,
    tenant_id: &str,
) -> Result<AccessToken, String> {
    let mut headers = HeaderMap::new();
    headers.insert(
        HeaderName::from_static("origin"),
        HeaderValue::from_static("https://teams.microsoft.com"),
    );

    let body = format!(
        "client_id={}&\
        scope={} openid profile offline_access&\
        grant_type=refresh_token&\
        client_info=1&\
        x-client-SKU=msal.js.browser&\
        x-client-VER=3.7.1&\
        refresh_token={}&\
        claims={{\"access_token\":{{\"xms_cc\":{{\"values\":[\"CP1\"]}}}}}}",
        TEAMS_CLIENT_ID, scope, refresh_token.value
    );

    let client = &*CLIENT;

    let res = client
        .post(format!(
            "https://login.microsoftonline.com/{}/oauth2/v2.0/token",
            tenant_id
        ))
        .headers(headers)
        .body(body)
        .send()
        .await
        .map_err(|err| err.to_string())?;

    if !res.status().is_success() {
        let error_message = format!(
            "Status code: {}, Response body: {}",
            res.status(),
            res.text().await.unwrap_or_default()
        );
        return Err(error_message);
    }

    let token_data: HashMap<String, Value> = res.json().await.map_err(|err| err.to_string())?;
    if let (Some(value), Some(expires_in)) = (
        token_data.get("access_token").and_then(Value::as_str),
        token_data.get("expires_in").and_then(Value::as_u64),
    ) {
        let access_token = AccessToken {
            value: value.to_string(),
            expires: get_epoch_s() + expires_in,
        };

        Ok(access_token)
    } else {
        Err("Response does not have a expiration date or a access_token.".to_string())
    }
}
// Api: Emea v2
// Scope: https://api.spaces.skype.com/Authorization.ReadWrite
async fn user_aggregate_settings(
    token: &AccessToken,
    json_body: &HashMap<String, bool>,
) -> Result<HashMap<String, Value>, anyhow::Error> {
    let url = &format!("{}/beta/users/useraggregatesettings", region::urls().middle_tier);
    if LOG_REQUESTS {
        println!("Log: POST {}", url);
    }

    let access_token = format!("Bearer {}", token.value);

    let mut headers = HeaderMap::new();
    headers.insert(
        HeaderName::from_static("authorization"),
        HeaderValue::from_str(&access_token)?,
    );

    let client = &*REDIRECTING_CLIENT;
    let res = client
        .post(url)
        .headers(headers)
        .json(&json_body)
        .send()
        .await
        .context("Failed to send request to user aggregate settings API")?;

    if res.status().is_success() {
        let json_response: HashMap<String, Value> = res
            .json()
            .await
            .context("Failed to deserialize JSON response")?;
        Ok(json_response)
    } else {
        let status = res.status();
        let body = res
            .text()
            .await
            .context("Failed to read error response body")?;
        Err(anyhow::anyhow!(
            "Request failed with status code {}: {}",
            status,
            body
        ))
    }
}

//async fn gen_web_url(token: &AccessToken) -> Result<(), anyhow::Error> {
//  let mut query = HashMap::new();
// query.insert("tenantSiteUrl".to_string(), true);

//let aggregate_settings = user_aggregate_settings(token, query).await.unwrap();

//let unformatted_web_url = aggregate_settings
//        .get("tenantSiteUrl")
//      .and_then(|tenant_site_url| tenant_site_url.get("value"))
//    .and_then(|value| value.get("webUrl"))
//  .ok_or_else(|| anyhow!("webUrl key is missing"))?;

//let web_url = unformatted_web_url
//  .to_string()
//.replace('\"', "") // Removing any double quotes from the string
//.replace("/_layouts/15/sharepoint.aspx", ""); // Adjusting the URL to the correct format

// let store = Store::new(get_config_path());
// store.set_data("web_url", Value::from(web_url));

//Ok(())
//}

// Api: Sharepoint
// Scope: format!("{}/.default", web_url)
async fn gen_spoidcrl(
    token: &AccessToken,
    section: &str,
    web_url: &Value,
) -> Result<AccessToken, anyhow::Error> {
    let url = format!(
        "{}/sites/{}/_api/SP.OAuth.NativeClient/Authenticate",
        web_url.to_string().replace('\"', ""),
        section
    );

    if LOG_REQUESTS {
        println!("Log: POST {}", url);
    }

    let access_token = format!("Bearer {}", token.value);

    let mut headers = HeaderMap::new();
    headers.insert(
        HeaderName::from_static("authorization"),
        HeaderValue::from_str(&access_token)?,
    );
    headers.insert("Content-Length", HeaderValue::from_static("0"));

    let client = &*REDIRECTING_CLIENT;
    let res = client
        .post(url)
        .headers(headers)
        .send()
        .await
        .context("Failed to send request to user aggregate settings API")?;

    if res.status().is_success() {
        let headers = res.headers();

        if let Some(cookie) = headers.get("set-cookie") {
            let parsed_cookie = cookie
                .to_str()?
                .to_string()
                .replace("SPOIDCRL=", "")
                .replace("; path=/; secure; HttpOnly", "");

            let access_token = AccessToken {
                value: parsed_cookie,
                expires: get_epoch_s() + 2628288, // Doesn't change
            };
            Ok(access_token)
        } else {
            Err(anyhow!("Couldn't get response cookies"))
        }
    } else {
        let status = res.status();
        let body = res
            .text()
            .await
            .context("Failed to read error response body")?;
        Err(anyhow::anyhow!(
            "Request failed with status code {}: {}",
            status,
            body
        ))
    }
}

// Api: Authsvc v1
// Scope: https://api.spaces.skype.com/Authorization.ReadWrite
pub async fn gen_skype_token(
    token: &AccessToken,
) -> Result<AccessToken, Box<dyn std::error::Error>> {
    let url = "https://teams.microsoft.com/api/authsvc/v1.0/authz";
    if LOG_REQUESTS {
        println!("Log: POST {}", url);
    }

    let req_access_token = format!("Bearer {}", token.value);

    let mut headers = HeaderMap::new();
    headers.insert(
        HeaderName::from_static("authorization"),
        HeaderValue::from_str(&req_access_token)?,
    );
    headers.insert("Content-Length", "0".parse()?);

    let client = &*CLIENT;

    let res = client.post(url).headers(headers).send().await?;

    if !res.status().is_success() {
        let error_message = format!(
            "Status code: {}, Response body: {}",
            res.status(),
            res.text().await?
        );
        return Err(error_message.into());
    }

    let token_data: HashMap<String, Value> = res.json().await?;

    remember_authz(&token_data);

    if let Some(tokens) = token_data.get("tokens") {
        if let (Some(value), Some(expires_in)) = (
            tokens.get("skypeToken").and_then(Value::as_str),
            tokens.get("expiresIn").and_then(Value::as_u64),
        ) {
            let refresh_token = AccessToken {
                value: value.to_string(),
                expires: get_epoch_s() + expires_in,
            };

            Ok(refresh_token)
        } else {
            Err("Response does not have a token or a expiration.".into())
        }
    } else {
        Err("Response include tokens".into())
    }
}

// Api: Emea v2
// Scope: https://chatsvcagg.teams.microsoft.com/.default
pub async fn teams_me(token: &AccessToken) -> Result<UserDetails, Box<dyn std::error::Error>> {
    let url = &format!("{}/api/v2/teams/users/me", region::urls().teams_and_channels);
    if LOG_REQUESTS {
        println!("Log: GET {}", url);
    }

    let access_token = format!("Bearer {}", token.value);

    let mut headers = HeaderMap::new();
    headers.insert(
        HeaderName::from_static("authorization"),
        HeaderValue::from_str(&access_token)?,
    );

    let params = [
        ("isPrefetch", "false"),
        ("enableMembershipSummary", "true"),
        ("enableRC2Fetch", "false"),
    ];

    let client = &*CLIENT;

    let res = client
        .get(url)
        .headers(headers)
        .query(&params)
        .send()
        .await?;

    if res.status().is_success() {
        let body = res.text().await?;
        let mut user_details = parse_json::<UserDetails>(&body)?;
        let home = org_boundary::home_tenant(token).ok_or("The access token names no tenant")?;
        org_boundary::retain_internal(&mut user_details, &home);
        Ok(user_details)
    } else {
        let error_message = format!(
            "Status code: {}, Response body: {}",
            res.status(),
            res.text().await?
        );
        Err(error_message.into())
    }
}

// Api: Emea v1
// Scope: TODO
pub async fn properties(token: &AccessToken) -> Result<UserProperties, Box<dyn std::error::Error>> {
    let url = &format!("{}/v1/users/ME/properties", region::urls().chat_service);
    if LOG_REQUESTS {
        println!("Log: GET {}", url);
    }

    let access_token = format!("Bearer {}", token.value);

    let mut headers = HeaderMap::new();
    headers.insert(
        HeaderName::from_static("authorization"),
        HeaderValue::from_str(&access_token)?,
    );

    let client = &*CLIENT;

    let res = client.get(url).headers(headers).send().await?;

    if res.status().is_success() {
        let body = res.text().await?;
        parse_json::<UserProperties>(&body)
    } else {
        let error_message = format!(
            "Status code: {}, Response body: {}",
            res.status(),
            res.text().await?
        );
        Err(error_message.into())
    }
}

// Api: Emea v1
// Scope: https://ic3.teams.office.com/.default
pub async fn conversations(
    token: &AccessToken,
    thread_id: &str,
    message_id: &Option<u64>,
) -> Result<Conversations, Box<dyn std::error::Error>> {
    let thread_part = if let Some(msg_id) = message_id {
        format!("{};messageid={}", thread_id, msg_id)
    } else {
        thread_id.to_string()
    };

    let url = format!(
        "{}/v1/users/ME/conversations/{}/messages?pageSize=200",
        region::urls().chat_service, thread_part
    );

    if LOG_REQUESTS {
        println!("Log: GET {}", url);
    }

    let access_token = format!("Bearer {}", token.value);

    let mut headers = HeaderMap::new();
    headers.insert(
        HeaderName::from_static("authorization"),
        HeaderValue::from_str(&access_token)?,
    );

    let client = &*CLIENT;

    let res = client.get(url).headers(headers).send().await?;

    if res.status().is_success() {
        let body = res.text().await?;
        parse_json::<Conversations>(&body)
    } else {
        let status = res.status();
        let body = res.text().await?;
        let error_message = format!("Status code: {}, Response body: {}", status, body);
        Err(error_message.into())
    }
}

// The conversation's newest message, None in one nothing was written in yet
// Api: Emea v1
// Scope: https://ic3.teams.office.com/.default
pub async fn last_message(
    token: &AccessToken,
    thread_id: &str,
) -> Result<Option<Message>, Box<dyn std::error::Error>> {
    let url = format!("{}/v1/users/ME/conversations/{}", region::urls().chat_service, thread_id);

    if LOG_REQUESTS {
        println!("Log: GET {}", url);
    }

    let res = CLIENT.get(url).bearer_auth(&token.value).send().await?;
    if !res.status().is_success() {
        return Err(format!("Status code: {}", res.status()).into());
    }
    let mut conversation = parse_json::<Value>(&res.text().await?)?;
    Ok(serde_json::from_value(conversation["lastMessage"].take()).ok())
}

// Api: Emea v1
// Scope: https://ic3.teams.office.com/.default
pub async fn message_property(
    token: &AccessToken,
    method: Method,
    property_name: &str,
    thread_id: &str,
    message_id: &str,
    body: String,
) -> Result<(), Box<dyn std::error::Error>> {
    let url = format!(
        "{}/v1/users/ME/conversations/{}/messages/{}/properties?name={}",
        region::urls().chat_service, thread_id, message_id, property_name
    );

    if LOG_REQUESTS {
        println!("Log: {} {}", method.as_str(), url);
    }

    let access_token = format!("Bearer {}", token.value);

    let mut headers = HeaderMap::new();
    headers.insert(
        HeaderName::from_static("authorization"),
        HeaderValue::from_str(&access_token)?,
    );

    let client = &*CLIENT;

    let res = client
        .request(method, url)
        .body(body)
        .headers(headers)
        .send()
        .await?;

    if res.status().is_success() {
        Ok(())
    } else {
        let status = res.status();
        let body = res.text().await?;
        let error_message = format!("Status code: {}, Response body: {}", status, body);
        Err(error_message.into())
    }
}

// Api: Emea v1
// Scope: https://ic3.teams.office.com/.default
pub async fn consumption_horizon(
    token: &AccessToken,
    thread_id: &str,
    body: String,
) -> Result<(), Box<dyn std::error::Error>> {
    let url = format!(
        "{}/v1/users/ME/conversations/{}/properties?name=consumptionhorizon",
        region::urls().chat_service, thread_id
    );

    if LOG_REQUESTS {
        println!("Log: PUT {}", url);
    }

    let access_token = format!("Bearer {}", token.value);

    let mut headers = HeaderMap::new();
    headers.insert(
        HeaderName::from_static("authorization"),
        HeaderValue::from_str(&access_token)?,
    );

    let client = &*CLIENT;

    let res = client.put(url).body(body).headers(headers).send().await?;

    if res.status().is_success() {
        Ok(())
    } else {
        let status = res.status();
        let body = res.text().await?;
        let error_message = format!("Status code: {}, Response body: {}", status, body);
        Err(error_message.into())
    }
}

// How far each member has read a chat
// Scope: https://ic3.teams.office.com/.default
pub async fn read_positions(
    token: &AccessToken,
    thread_id: &str,
) -> Result<crate::read_receipts::ReadUpTo, Box<dyn std::error::Error>> {
    let url = format!("{}/v1/threads/{}/consumptionhorizons", region::urls().chat_service, thread_id);
    if LOG_REQUESTS {
        println!("Log: GET {}", url);
    }

    let res = CLIENT.get(url).bearer_auth(&token.value).send().await?;
    let status = res.status();
    if status.is_success() {
        Ok(crate::read_receipts::parse(&res.json().await?))
    } else {
        Err(format!("Status code: {}, Response body: {}", status, res.text().await?).into())
    }
}

// Api: Emea v2
// Scope: https://chatsvcagg.teams.microsoft.com/.default
pub async fn fetch_short_profile(
    token: &AccessToken,
    user_ids: &Vec<String>,
) -> Result<FetchShortProfile, Box<dyn std::error::Error>> {
    let url = &format!("{}/beta/users/fetchShortProfile", region::urls().middle_tier);
    if LOG_REQUESTS {
        println!("Log: POST {}", url);
    }

    let access_token = format!("Bearer {}", token.value);

    let mut headers = reqwest::header::HeaderMap::new();

    headers.insert(
        HeaderName::from_static("authorization"),
        HeaderValue::from_str(&access_token)?,
    );
    headers.insert(
        reqwest::header::CONTENT_TYPE,
        HeaderValue::from_static("application/json;charset=UTF-8"),
    );

    let client = &*CLIENT;

    let params = [
        ("isMailAddress", "false"),
        ("enableGuest", "true"),
        ("skypeTeamsInfo", "true"),
        ("canBeSmtpAddress", "false"),
        ("includeIBBarredUsers", "true"),
        ("includeDisabledAccounts", "true"),
        ("useSkypeNameIfMissing", "false"),
    ];

    let body = format!("[\"{}\"]", user_ids.join("\",\""));

    let res = client
        .post(url)
        .headers(headers)
        .query(&params)
        .body(body)
        .send()
        .await?;

    if res.status().is_success() {
        let body = res.text().await?;
        parse_json::<FetchShortProfile>(&body)
    } else {
        let error_message = format!(
            "Status code: {}, Response body: {}",
            res.status(),
            res.text().await?
        );
        Err(error_message.into())
    }
}

// People of other organizations, by MRI. Those whose organization doesn't share them are left out.
// Api: Middle tier
// Scope: https://api.spaces.skype.com/Authorization.ReadWrite
pub async fn fetch_federated(
    token: &AccessToken,
    mris: &[String],
) -> Result<Vec<ShortProfile>, Box<dyn std::error::Error>> {
    let url = &format!("{}/beta/users/fetchFederated", region::urls().middle_tier);
    if LOG_REQUESTS {
        println!("Log: POST {}", url);
    }

    let res = CLIENT
        .post(url)
        .bearer_auth(&token.value)
        .query(&[
            ("isMailAddress", "false"),
            ("enableGuest", "true"),
            ("skypeTeamsInfo", "true"),
            ("canBeSmtpAddress", "false"),
        ])
        .json(mris)
        .send()
        .await?;

    let status = res.status();
    // The answer when none of them are shared
    if status == reqwest::StatusCode::FORBIDDEN || status == reqwest::StatusCode::NO_CONTENT {
        return Ok(Vec::new());
    }
    let body = res.text().await?;
    if status.is_success() {
        Ok(parse_json::<FetchShortProfile>(&body)?.value)
    } else {
        Err(format!("Status code: {}, Response body: {}", status, body).into())
    }
}

// Api: Graph
// Scope: https://graph.microsoft.com/.default
pub async fn me(token: &AccessToken) -> Result<Profile, Box<dyn std::error::Error>> {
    let url = "https://graph.microsoft.com/v1.0/me";
    if LOG_REQUESTS {
        println!("Log: GET {}", url);
    }

    let access_token = format!("Bearer {}", token.value);

    let mut headers = reqwest::header::HeaderMap::new();

    headers.insert(
        HeaderName::from_static("authorization"),
        HeaderValue::from_str(&access_token)?,
    );
    headers.insert(
        reqwest::header::CONTENT_TYPE,
        HeaderValue::from_str("application/json;charset=UTF-8")?,
    );

    let client = &*CLIENT;

    let res = client.get(url).headers(headers).send().await?;

    if res.status().is_success() {
        let body = res.text().await?;
        parse_json::<Profile>(&body)
    } else {
        let error_message = format!(
            "Status code: {}, Response body: {}",
            res.status(),
            res.text().await?
        );
        Err(error_message.into())
    }
}

// Api: Graph
// Scope: https://graph.microsoft.com/.default
pub async fn users(
    token: &AccessToken,
    parameters: &str,
) -> Result<Users, Box<dyn std::error::Error>> {
    let url = format!("https://graph.microsoft.com/v1.0/users?{}", parameters);
    if LOG_REQUESTS {
        println!("Log: GET {}", url);
    }

    let access_token = format!("Bearer {}", token.value);

    let mut headers = reqwest::header::HeaderMap::new();

    headers.insert(
        HeaderName::from_static("authorization"),
        HeaderValue::from_str(&access_token)?,
    );
    headers.insert(
        reqwest::header::CONTENT_TYPE,
        HeaderValue::from_str("application/json;charset=UTF-8")?,
    );

    let client = &*CLIENT;

    let res = client.get(url).headers(headers).send().await?;

    if res.status().is_success() {
        let body = res.text().await?;
        parse_json::<Users>(&body)
    } else {
        let error_message = format!(
            "Status code: {}, Response body: {}",
            res.status(),
            res.text().await?
        );
        Err(error_message.into())
    }
}

// Api: Graph
// Scope: https://graph.microsoft.com/.default
// Read only: the token would also allow writing to the calendar, Crews never does
pub async fn calendar_view(
    token: &AccessToken,
    start: &str,
    end: &str,
) -> Result<CalendarView, Box<dyn std::error::Error>> {
    let url = format!(
        "https://graph.microsoft.com/v1.0/me/calendarView?startDateTime={}&endDateTime={}\
         &$select=id,subject,start,end,isAllDay,isCancelled,showAs,responseStatus,onlineMeeting,location\
         &$orderby=start/dateTime&$top=50",
        start, end
    );
    if LOG_REQUESTS {
        println!("Log: GET {}", url);
    }

    let access_token = format!("Bearer {}", token.value);

    let mut headers = reqwest::header::HeaderMap::new();

    headers.insert(
        HeaderName::from_static("authorization"),
        HeaderValue::from_str(&access_token)?,
    );
    // Times come back in UTC, the banner converts them to local time
    headers.insert(
        HeaderName::from_static("prefer"),
        HeaderValue::from_static("outlook.timezone=\"UTC\""),
    );

    let client = &*CLIENT;

    let res = client.get(url).headers(headers).send().await?;

    if res.status().is_success() {
        Ok(res.json::<CalendarView>().await?)
    } else {
        let error_message = format!(
            "Status code: {}, Response body: {}",
            res.status(),
            res.text().await?
        );
        Err(error_message.into())
    }
}

// Api: Graph
// Scope: https://graph.microsoft.com/.default
pub async fn sharepoint_download_file(
    token: &AccessToken,
    url: &str,
) -> Result<String, Box<dyn std::error::Error>> {
    if LOG_REQUESTS {
        println!("Log: GET {}", url);
    }

    let access_token = format!("Bearer {}", token.value);

    let mut headers = reqwest::header::HeaderMap::new();

    headers.insert(
        HeaderName::from_static("authorization"),
        HeaderValue::from_str(&access_token)?,
    );

    let client = &*CLIENT;

    let res = client.get(url).headers(headers).send().await?;

    if res.status() == StatusCode::FOUND {
        if let Some(location) = res.headers().get(LOCATION) {
            Ok(location.to_str()?.to_string())
        } else {
            Err("Couldn't get location header".into())
        }
    } else {
        let error_message = format!(
            "Status code: {}, Response body: {}",
            res.status(),
            res.text().await?
        );
        Err(error_message.into())
    }
}

// Api: Emea v2
// Scope: https://chatsvcagg.teams.microsoft.com/.default
pub async fn team_conversations(
    token: &AccessToken,
    team_id: &str,
    topic_id: &str,
    continuation_token: Option<&str>,
) -> Result<TeamConversations, Box<dyn std::error::Error>> {
    let mut url = format!(
        "{}/api/v2/teams/{}/channels/{}",
        region::urls().teams_and_channels, team_id, topic_id
    );
    // Without it the newest 20 reply chains, with it the 20 before the previous page
    if let Some(token) = continuation_token {
        url.push_str("?continuationToken=");
        url.push_str(&urlencoding::encode(token));
    }
    if LOG_REQUESTS {
        println!("Log: GET {}", url);
    }

    let access_token = format!("Bearer {}", token.value);

    let mut headers = HeaderMap::new();
    headers.insert(
        HeaderName::from_static("authorization"),
        HeaderValue::from_str(&access_token)?,
    );

    let client = &*CLIENT;

    let res = client.get(url).headers(headers).send().await?;

    if res.status().is_success() {
        let body = res.text().await?;
        parse_json::<TeamConversations>(&body)
    } else {
        let error_message = format!(
            "Status code: {}, Response body: {}",
            res.status(),
            res.text().await?
        );
        Err(error_message.into())
    }
}

// Api: Graph
// Scope: https://graph.microsoft.com/.default
async fn team_channel_info(
    token: &AccessToken,
    group_id: &str,
    topic_id: &str,
) -> Result<HashMap<String, Value>, String> {
    let url = format!(
        "https://graph.microsoft.com/beta/teams/{}/channels/{}",
        group_id, topic_id
    );
    if LOG_REQUESTS {
        println!("Log: GET {}", url);
    }

    let access_token = format!("Bearer {}", token.value);

    let mut headers = HeaderMap::new();
    headers.insert(
        HeaderName::from_static("authorization"),
        HeaderValue::from_str(&access_token).map_err(|err| err.to_string())?,
    );

    let client = &*REDIRECTING_CLIENT;
    let res = client
        .get(url)
        .headers(headers)
        .send()
        .await
        .map_err(|err| err.to_string())?;

    if res.status().is_success() {
        let parsed = res
            .json::<HashMap<String, Value>>()
            .await
            .map_err(|err| err.to_string())?;
        Ok(parsed)
    } else {
        let error_message = format!(
            "Status code: {}, Response body: {}",
            res.status(),
            res.text().await.unwrap_or_default()
        );
        Err(error_message)
    }
}

// Api: Emea v2
// Scope: https://api.spaces.skype.com/.default
async fn document_libraries(
    token: &AccessToken,
    skype_token: &AccessToken,
    topic_id: &str,
) -> Result<Vec<Value>, String> {
    let url = format!(
        "{}/beta/channels/{}/documentlibraries",
        region::urls().middle_tier, topic_id
    );
    if LOG_REQUESTS {
        println!("Log: GET {}", url);
    }

    let access_token = format!("Bearer {}", token.value);

    let mut headers = HeaderMap::new();
    headers.insert(
        HeaderName::from_static("authorization"),
        HeaderValue::from_str(&access_token).map_err(|err| err.to_string())?,
    );
    headers.insert(
        "x-skypetoken",
        skype_token
            .value
            .parse::<HeaderValue>()
            .map_err(|err| err.to_string())?,
    );

    let client = &*REDIRECTING_CLIENT;
    let res = client
        .get(url)
        .headers(headers)
        .send()
        .await
        .map_err(|err| err.to_string())?;

    if res.status().is_success() {
        let parsed = res
            .json::<Vec<Value>>()
            .await
            .map_err(|err| err.to_string())?;
        Ok(parsed)
    } else {
        let error_message = format!(
            "Status code: {}, Response body: {}",
            res.status(),
            res.text().await.unwrap_or_default()
        );
        Err(error_message)
    }
}

// Api: Sharepoint
// Scope: SPOIDCRL
async fn render_list_data_as_stream(
    token: &AccessToken,
    web_url: &str,
    section: &str,
    files_relative_path: &str,
) -> Result<HashMap<String, Value>, String> {
    let url = format!(
        "{}/sites/{}/_api/web/GetListUsingPath(DecodedUrl=@a1)/RenderListDataAsStream?@a1='{}'&RootFolder={}&TryNewExperienceSingle=TRUE",
        web_url.to_string().replace('\"', ""),
        section,
        files_relative_path,
        files_relative_path
    );
    if LOG_REQUESTS {
        println!("Log: POST {}", url);
    }

    let mut headers = HeaderMap::new();
    headers.insert(
        HeaderName::from_static("cookie"),
        HeaderValue::from_str(format!("SPOIDCRL={}", token.value).as_str())
            .map_err(|err| err.to_string())?,
    );
    headers.insert("Content-Length", HeaderValue::from_static("0"));

    let mut params = HashMap::new();
    params.insert("RenderOptions".to_string(), Value::from(5723911));
    params.insert(
        "AllowMultipleValueFilterForTaxonomyFields".to_string(),
        Value::from(true),
    );
    params.insert("AddRequiredFields".to_string(), Value::from(true));
    params.insert("ModernListBoot".to_string(), Value::from(true));
    params.insert("RequireFolderColoringFields".to_string(), Value::from(true));

    let client = &*REDIRECTING_CLIENT;
    let res = client
        .post(url)
        .headers(headers)
        .query(&params)
        .send()
        .await
        .map_err(|err| err.to_string())?;

    if res.status().is_success() {
        let parsed = res
            .json::<HashMap<String, Value>>()
            .await
            .map_err(|err| err.to_string())?;
        Ok(parsed)
    } else {
        let error_message = format!(
            "Status code: {}, Response body: {}",
            res.status(),
            res.text().await.unwrap_or_default()
        );
        Err(error_message)
    }
}

// Api: Emea v2
// Scope: https://chatsvcagg.teams.microsoft.com/.default
pub async fn authorize_team_picture(
    token: &AccessToken,
    group_id: &str,
    etag: &str,
    display_name: &str,
) -> Result<Bytes, Box<dyn std::error::Error>> {
    // The path needs a user id, but the picture goes by the token, so any id serves
    let url = format!(
        "{}/beta/users/00000000-0000-0000-0000-000000000000/profilepicturev2/teams/{}",
        region::urls().middle_tier, group_id
    );
    if LOG_REQUESTS {
        println!("Log: GET {}", url);
    }

    let mut headers = HeaderMap::new();
    headers.insert(
        HeaderName::from_static("referer"),
        HeaderValue::from_static("https://teams.microsoft.com/v2/"),
    );
    headers.insert(
        HeaderName::from_static("cookie"),
        HeaderValue::from_str(
            format!(
                "authtoken=Bearer={}&Origin=https://teams.microsoft.com;",
                token.value
            )
            .as_str(),
        )?,
    );

    let params = [("etag", etag), ("displayName", display_name)];

    let client = &*CLIENT;

    let res = client
        .get(url)
        .headers(headers)
        .query(&params)
        .send()
        .await?;

    if res.status().is_success() {
        let bytes = res.bytes().await?;
        Ok(bytes)
    } else {
        let error_message = format!(
            "Status code: {}, Response body: {}",
            res.status(),
            res.text().await?
        );
        Err(error_message.into())
    }
}

// Api: Emea v2
// Scope: https://api.spaces.skype.com/Authorization.ReadWrite
pub async fn authorize_profile_picture(
    token: &AccessToken,
    user_id: &str,
    display_name: &str,
) -> Result<Bytes, Box<dyn std::error::Error>> {
    let url = format!(
        "{}/beta/users/{}/profilepicturev2",
        region::urls().middle_tier, user_id
    );
    if LOG_REQUESTS {
        println!("Log: GET {}", url);
    }

    let mut headers = HeaderMap::new();
    headers.insert(
        HeaderName::from_static("referer"),
        HeaderValue::from_static("https://teams.microsoft.com/_"),
    );
    headers.insert(
        HeaderName::from_static("cookie"),
        HeaderValue::from_str(
            format!(
                "authtoken=Bearer={}&Origin=https://teams.microsoft.com;",
                token.value
            )
            .as_str(),
        )?,
    );

    let params = [("displayname", display_name), ("size", "HR64x64")];

    let client = &*CLIENT;

    let res = client
        .get(url)
        .headers(headers)
        .query(&params)
        .send()
        .await?;

    if res.status().is_success() {
        let bytes = res.bytes().await?;
        Ok(bytes)
    } else {
        let error_message = format!(
            "Status code: {}, Response body: {}",
            res.status(),
            res.text().await?
        );
        Err(error_message.into())
    }
}

// Api: Emea v2
// Scope: Skype
pub fn is_teams_media_url(url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(url) else {
        return false;
    };
    let Some(host) = parsed.host_str() else {
        return false;
    };

    parsed.scheme() == "https"
        && (host.ends_with(".asm.skype.com") || host.ends_with(".asyncgw.teams.microsoft.com"))
}

// The tenant's media service, where inline images live (https://ch-prod.asyncgw.teams.microsoft.com).
// The authz response that hands out the skype token names it, and the tenant's region.
static MEDIA_SERVICE_URL: OnceLock<String> = OnceLock::new();

fn remember_authz(authz: &HashMap<String, Value>) {
    let regions = authz.get("regionGtms");
    if let Some(regions) = regions {
        region::remember(regions);
    }
    let url = regions
        .and_then(|regions| regions.get("amsV2").or_else(|| regions.get("ams")))
        .and_then(Value::as_str)
        .map(|url| url.trim_end_matches('/'));
    if let Some(url) = url
        && is_teams_media_url(url)
    {
        let _ = MEDIA_SERVICE_URL.set(url.to_string());
    }
}

// Api: Authsvc
// Scope: https://api.spaces.skype.com/Authorization.ReadWrite
// Only asks when this run hasn't made a skype token, which also tells it
pub async fn media_service_url(token: &AccessToken) -> Result<String, Box<dyn std::error::Error>> {
    if let Some(url) = MEDIA_SERVICE_URL.get() {
        return Ok(url.clone());
    }

    authz(token).await?;
    MEDIA_SERVICE_URL
        .get()
        .cloned()
        .ok_or_else(|| "The authz response doesn't name a media service".into())
}

// Api: Authsvc
// Scope: https://api.spaces.skype.com/Authorization.ReadWrite
// Learns the tenant's region (see region.rs) when no earlier run has, before the first requests
// that depend on it
pub async fn learn_region(token: &AccessToken) -> Result<(), Box<dyn std::error::Error>> {
    if !region::is_known() {
        authz(token).await?;
    }
    Ok(())
}

async fn authz(token: &AccessToken) -> Result<(), Box<dyn std::error::Error>> {
    let url = "https://teams.microsoft.com/api/authsvc/v1.0/authz";
    if LOG_REQUESTS {
        println!("Log: POST {}", url);
    }

    let res = CLIENT
        .post(url)
        .header("authorization", format!("Bearer {}", token.value))
        .header("Content-Length", "0")
        .send()
        .await?;

    if !res.status().is_success() {
        let error_message = format!(
            "Status code: {}, Response body: {}",
            res.status(),
            res.text().await?
        );
        return Err(error_message.into());
    }

    let authz: HashMap<String, Value> = res.json().await?;
    remember_authz(&authz);
    Ok(())
}

// Api: AMS
// Scope: https://ic3.teams.office.com/.default
// Stores an inline image the conversation's members can read, the way Teams web does on paste, and
// returns its object id. The image is then at {media service}/v1/objects/{id}/views/imgo.
pub async fn upload_image(
    token: &AccessToken,
    media_service_url: &str,
    conversation_id: &str,
    file_name: &str,
    bytes: Bytes,
) -> Result<String, Box<dyn std::error::Error>> {
    let url = format!("{}/v1/objects/", media_service_url);
    if LOG_REQUESTS {
        println!("Log: POST {}", url);
    }

    let mut headers = HeaderMap::new();
    headers.insert(
        HeaderName::from_static("authorization"),
        HeaderValue::from_str(&format!("Bearer {}", token.value))?,
    );
    // The media service needs to know which Teams client platform is calling
    headers.insert("x-ms-client-version", HeaderValue::from_static(TEAMS_CLIENT_VERSION));
    headers.insert("x-ams-post-sharing-mode", HeaderValue::from_static("Inline"));

    let body = json!({
        "type": "pish/image",
        "permissions": { conversation_id: ["read"] },
        "sharingMode": "Inline",
        "filename": file_name,
    });

    let res = CLIENT
        .post(&url)
        .headers(headers.clone())
        .json(&body)
        .send()
        .await?;

    if !res.status().is_success() {
        let error_message = format!(
            "Status code: {}, Response body: {}",
            res.status(),
            res.text().await?
        );
        return Err(error_message.into());
    }

    let created: Value = res.json().await?;
    let object_id = created
        .get("id")
        .and_then(Value::as_str)
        .ok_or("The media service didn't return an object id")?
        .to_string();
    // It goes into a url and the message html
    if object_id.is_empty() || !object_id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err(format!("Unexpected media object id: {}", object_id).into());
    }

    let url = format!("{}/v1/objects/{}/content/imgpsh", media_service_url, object_id);
    if LOG_REQUESTS {
        println!("Log: PUT {}", url);
    }

    let res = CLIENT
        .put(url)
        .headers(headers)
        .header("content-type", "application/octet-stream")
        .body(bytes)
        .send()
        .await?;

    if res.status().is_success() {
        Ok(object_id)
    } else {
        let error_message = format!(
            "Status code: {}, Response body: {}",
            res.status(),
            res.text().await?
        );
        Err(error_message.into())
    }
}

// Api: Graph
// Scope: https://graph.microsoft.com/.default
// What a message's file entry needs, asked for on the upload itself so sending needs no extra request
const UPLOADED_FILE_SELECT: &str = "$select=id,name,webUrl,parentReference,sharepointIds";
// Like Teams web: one request up to 4 MB, chunks above. A chunk must be a multiple of 320 KiB.
const SIMPLE_UPLOAD_LIMIT: u64 = 4 * 1024 * 1024;
const UPLOAD_CHUNK_SIZE: u64 = 32 * 320 * 1024;
const MAX_THROTTLE_RETRIES: u32 = 3;

// Where a file goes before it's sent
#[derive(Debug, Clone, PartialEq)]
pub enum DriveFolder {
    MyChatFiles, // "Microsoft Teams Chat Files" in my OneDrive, where Teams keeps what's sent in chats
    Item { drive_id: String, item_id: String }, // A channel's folder in its team's site
}

static CHANNEL_FOLDERS: LazyLock<Mutex<HashMap<String, DriveFolder>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

// Sends the request again after its Retry-After while Graph throttles it, a few times at most
async fn send_with_retry(
    request: impl Fn() -> reqwest::RequestBuilder,
) -> Result<reqwest::Response, Box<dyn std::error::Error>> {
    let mut retries = 0;
    loop {
        let res = request().send().await?;
        let throttled = matches!(
            res.status(),
            StatusCode::TOO_MANY_REQUESTS | StatusCode::SERVICE_UNAVAILABLE
        );
        if !throttled || retries == MAX_THROTTLE_RETRIES {
            return Ok(res);
        }
        retries += 1;
        let wait = retry_after(&res);
        eprintln!("Throttled ({}), retrying in {}s", res.status(), wait);
        tokio::time::sleep(Duration::from_secs(wait)).await;
    }
}

// The seconds a throttled response asks to wait, 10 when it doesn't say, 2 minutes at most
fn retry_after(res: &reqwest::Response) -> u64 {
    res.headers()
        .get(RETRY_AFTER)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(10)
        .min(120)
}

async fn status_error(res: reqwest::Response) -> Box<dyn std::error::Error> {
    let status = res.status();
    let body = res.text().await.unwrap_or_default();
    format!("Status code: {}, Response body: {}", status, body).into()
}

// Percent-encodes each segment, so a file name can't break out of its path
fn graph_url(segments: &[&str], query: &str) -> Result<reqwest::Url, Box<dyn std::error::Error>> {
    let mut url = reqwest::Url::parse("https://graph.microsoft.com/v1.0")?;
    url.path_segments_mut()
        .map_err(|_| "Graph url can't take a path")?
        .extend(segments);
    if !query.is_empty() {
        url.set_query(Some(query));
    }
    Ok(url)
}

// Uploads the file under a free name ("report 1.pdf" when "report.pdf" is taken), reading a big
// one from disk a chunk at a time
pub async fn upload_drive_file(
    token: &AccessToken,
    folder: &DriveFolder,
    name: &str,
    path: &Path,
) -> Result<UploadedFile, Box<dyn std::error::Error>> {
    let size = std::fs::metadata(path)?.len();
    // Addressed by path: root:/{folder}/{name}: or items/{folder id}:/{name}:
    let name_segment = format!("{}:", name);
    let item_segment;
    let mut segments: Vec<&str> = match folder {
        DriveFolder::MyChatFiles => vec!["me", "drive", "root:", "Microsoft Teams Chat Files"],
        DriveFolder::Item { drive_id, item_id } => {
            item_segment = format!("{}:", item_id);
            vec!["drives", drive_id, "items", &item_segment]
        }
    };
    segments.push(&name_segment);

    if size <= SIMPLE_UPLOAD_LIMIT {
        segments.push("content");
        let url = graph_url(
            &segments,
            &format!("@microsoft.graph.conflictBehavior=rename&{}", UPLOADED_FILE_SELECT),
        )?;
        if LOG_REQUESTS {
            println!("Log: PUT {} ({} bytes)", url, size);
        }
        let bytes = Bytes::from(std::fs::read(path)?);
        let res = send_with_retry(|| {
            CLIENT
                .put(url.clone())
                .bearer_auth(&token.value)
                .header("content-type", "application/octet-stream")
                .body(bytes.clone())
        })
        .await?;
        if !res.status().is_success() {
            return Err(status_error(res).await);
        }
        return Ok(res.json().await?);
    }

    segments.push("createUploadSession");
    let url = graph_url(&segments, "")?;
    if LOG_REQUESTS {
        println!("Log: POST {}", url);
    }
    let body = json!({ "item": { "@microsoft.graph.conflictBehavior": "rename" } });
    let res = send_with_retry(|| CLIENT.post(url.clone()).bearer_auth(&token.value).json(&body)).await?;
    if !res.status().is_success() {
        return Err(status_error(res).await);
    }
    let session: Value = res.json().await?;
    let upload_url = session
        .get("uploadUrl")
        .and_then(Value::as_str)
        .ok_or("The upload session has no upload url")?;
    let separator = if upload_url.contains('?') { '&' } else { '?' };
    let upload_url = format!("{}{}{}", upload_url, separator, UPLOADED_FILE_SELECT);

    // The upload url carries its own authorization, so no bearer token on the chunks
    let mut file = std::fs::File::open(path)?;
    let mut start = 0;
    loop {
        let len = UPLOAD_CHUNK_SIZE.min(size - start);
        let mut chunk = vec![0; len as usize];
        file.read_exact(&mut chunk)?;
        let chunk = Bytes::from(chunk);
        let range = format!("bytes {}-{}/{}", start, start + len - 1, size);
        if LOG_REQUESTS {
            println!("Log: PUT upload session chunk {}", range);
        }
        let res = send_with_retry(|| {
            CLIENT
                .put(&upload_url)
                .header(CONTENT_RANGE, &range)
                .body(chunk.clone())
        })
        .await?;
        if !res.status().is_success() {
            return Err(status_error(res).await);
        }
        start += len;
        if start >= size {
            return Ok(res.json().await?);
        }
    }
}

// Lets everyone in the organization view the file, the link Teams adds to a file sent in a chat.
// Asking again returns the same link.
pub async fn create_org_view_link(
    token: &AccessToken,
    drive_id: &str,
    item_id: &str,
) -> Result<OrgLink, Box<dyn std::error::Error>> {
    let url = graph_url(&["drives", drive_id, "items", item_id, "createLink"], "")?;
    if LOG_REQUESTS {
        println!("Log: POST {}", url);
    }
    let body = json!({ "type": "view", "scope": "organization" });
    let res = send_with_retry(|| CLIENT.post(url.clone()).bearer_auth(&token.value).json(&body)).await?;
    if !res.status().is_success() {
        return Err(status_error(res).await);
    }
    let permission: Value = res.json().await?;
    match (
        permission.pointer("/link/webUrl").and_then(Value::as_str),
        permission.get("id").and_then(Value::as_str),
    ) {
        (Some(share_url), Some(share_id)) => Ok(OrgLink {
            share_url: share_url.to_string(),
            share_id: share_id.to_string(),
        }),
        _ => Err("The link has no url or id".into()),
    }
}

// The channel's folder in its team's site, looked up once per channel while Crews runs
pub async fn channel_files_folder(
    token: &AccessToken,
    group_id: &str,
    channel_id: &str,
) -> Result<DriveFolder, Box<dyn std::error::Error>> {
    if let Some(folder) = CHANNEL_FOLDERS
        .lock()
        .unwrap_or_else(PoisonError::into_inner).get(channel_id) {
        return Ok(folder.clone());
    }

    let url = graph_url(
        &["teams", group_id, "channels", channel_id, "filesFolder"],
        "$select=id,parentReference",
    )?;
    if LOG_REQUESTS {
        println!("Log: GET {}", url);
    }
    let res = send_with_retry(|| CLIENT.get(url.clone()).bearer_auth(&token.value)).await?;
    if !res.status().is_success() {
        return Err(status_error(res).await);
    }
    let folder: Value = res.json().await?;
    let (Some(item_id), Some(drive_id)) = (
        folder.get("id").and_then(Value::as_str),
        folder.pointer("/parentReference/driveId").and_then(Value::as_str),
    ) else {
        return Err("The channel's folder has no id".into());
    };
    let folder = DriveFolder::Item {
        drive_id: drive_id.to_string(),
        item_id: item_id.to_string(),
    };
    CHANNEL_FOLDERS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(channel_id.to_string(), folder.clone());
    Ok(folder)
}

// Why a picture couldn't be downloaded, so the caller can tell a hiccup worth another try from a
// picture it will never get
#[derive(Debug)]
pub enum ImageError {
    // Not a Teams media url, the token isn't sent anywhere else
    Refused(String),
    // Teams answered with an error; `retry_after` is the seconds a throttled answer asks to wait
    Status { status: StatusCode, retry_after: Option<u64>, body: String },
    // No answer: no connection, a timeout, no token
    Unreachable(String),
}

impl ImageError {
    // A network failure, an expired token, a timeout, throttling or a server error may pass. No
    // access, a missing picture or a refused url won't.
    pub fn is_transient(&self) -> bool {
        match self {
            ImageError::Refused(_) => false,
            ImageError::Status { status, .. } => {
                matches!(status.as_u16(), 401 | 408 | 429) || status.is_server_error()
            }
            ImageError::Unreachable(_) => true,
        }
    }

    pub fn retry_after(&self) -> Option<u64> {
        match self {
            ImageError::Status { retry_after, .. } => *retry_after,
            _ => None,
        }
    }
}

impl std::fmt::Display for ImageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ImageError::Refused(url) => write!(f, "Refusing to send the skype token to {}", url),
            ImageError::Status { status, body, .. } => write!(f, "Status code: {}, Response body: {}", status, body),
            ImageError::Unreachable(e) => write!(f, "{}", e),
        }
    }
}

// Supports: https://eu-prod.asyncgw.teams.microsoft.com/v1/objects/, https://eu-api.asm.skype.com/v1/objects/
pub async fn authorize_image(token: &AccessToken, url: &str) -> Result<Bytes, ImageError> {
    if LOG_REQUESTS {
        println!("Log: GET {}", url);
    }

    // The url comes from message HTML, which other users control. Only send the token to Teams media hosts.
    if !is_teams_media_url(url) {
        return Err(ImageError::Refused(url.to_string()));
    }

    let access_token = format!("skype_token {}", token.value);
    let unreachable = |e: reqwest::Error| ImageError::Unreachable(e.to_string());

    let res = CLIENT
        .get(url)
        .header(reqwest::header::AUTHORIZATION, access_token)
        .send()
        .await
        .map_err(unreachable)?;

    let status = res.status();
    if status.is_success() {
        res.bytes().await.map_err(unreachable)
    } else {
        let retry_after = (status == StatusCode::TOO_MANY_REQUESTS).then(|| retry_after(&res));
        let body = res.text().await.unwrap_or_default();
        Err(ImageError::Status { status, retry_after, body })
    }
}

// Api: Emea v2
// Scope: Skype
pub async fn authorize_merged_profile_picture(
    token: &AccessToken,
    users: &Vec<(String, String)>,
    user_id: &str,
) -> Result<Bytes, Box<dyn std::error::Error>> {
    let url = format!(
        "{}/beta/users/{user_id}/mergedProfilePicturev2",
        region::urls().middle_tier
    );
    if LOG_REQUESTS {
        println!("Log: GET {}", url);
    }

    let mut headers = HeaderMap::new();
    headers.insert(
        HeaderName::from_static("cookie"),
        format!(
            "authtoken=Bearer={}&origin=https://teams.microsoft.com;",
            token.value
        )
        .parse()?,
    );

    headers.insert("Referer", "https://teams.microsoft.com/v2/".parse()?);

    let json_array: Vec<Value> = users
        .iter()
        .map(|(user_id, display_name)| json!({"userId": user_id, "displayName": display_name}))
        .collect();

    let params = [
        ("usersInfo", serde_json::to_string(&json_array)?),
        ("size", "HR64x64".to_string()),
    ];

    let client = &*CLIENT;

    let res = client
        .get(url)
        .headers(headers)
        .query(&params)
        .send()
        .await?;

    if res.status().is_success() {
        let bytes = res.bytes().await?;
        Ok(bytes)
    } else {
        let error_message = format!(
            "Status code: {}, Response body: {}",
            res.status(),
            res.text().await?
        );
        Err(error_message.into())
    }
}

// Api: Emea v1
// Scope: https://ic3.teams.office.com/.default
pub async fn send_message(
    token: &AccessToken,
    conversation_id: &str,
    body: String,
) -> Result<String, Box<dyn std::error::Error>> {
    let url = format!(
        "{}/v1/users/ME/conversations/{}/messages",
        region::urls().chat_service, conversation_id
    );
    if LOG_REQUESTS {
        println!("Log: POST {}", url);
    }
    let access_token = format!("Bearer {}", token.value);

    let mut headers = HeaderMap::new();
    headers.insert(
        HeaderName::from_static("authorization"),
        HeaderValue::from_str(&access_token)?,
    );

    let client = &*CLIENT;

    let res = client.post(url).body(body).headers(headers).send().await?;

    if res.status().is_success() {
        let body = res.text().await?;
        Ok(body)
    } else {
        let error_message = format!(
            "Status code: {}, Response body: {}",
            res.status(),
            res.text().await?
        );
        Err(error_message.into())
    }
}

pub async fn delete_message(
    token: &AccessToken,
    conversation_id: &str,
    message_id: &str,
) -> Result<String, Box<dyn std::error::Error>> {
    let url = format!(
        "{}/v1/users/ME/conversations/{}/messages/{}?behavior=softDelete",
        region::urls().chat_service, conversation_id, message_id,
    );
    if LOG_REQUESTS {
        println!("Log: DELETE {}", url);
    }
    let access_token = format!("Bearer {}", token.value);

    let mut headers = HeaderMap::new();
    headers.insert(
        HeaderName::from_static("authorization"),
        HeaderValue::from_str(&access_token)?,
    );

    let client = &*CLIENT;

    let res = client.delete(url).headers(headers).send().await?;

    if res.status().is_success() {
        let body = res.text().await?;
        Ok(body)
    } else {
        let error_message = format!(
            "Status code: {}, Response body: {}",
            res.status(),
            res.text().await?
        );
        Err(error_message.into())
    }
}

// Api: Emea v1
// Scope: https://ic3.teams.office.com/.default
// The whole message again, with its new content, as Teams web sends an edit
pub async fn edit_message(
    token: &AccessToken,
    conversation_id: &str,
    message_id: &str,
    body: String,
) -> Result<(), Box<dyn std::error::Error>> {
    let url = format!(
        "{}/v1/users/ME/conversations/{}/messages/{}",
        region::urls().chat_service, conversation_id, message_id,
    );
    if LOG_REQUESTS {
        println!("Log: PUT {}", url);
    }
    let access_token = format!("Bearer {}", token.value);

    let mut headers = HeaderMap::new();
    headers.insert(
        HeaderName::from_static("authorization"),
        HeaderValue::from_str(&access_token)?,
    );
    headers.insert(reqwest::header::CONTENT_TYPE, HeaderValue::from_static("application/json"));

    let client = &*CLIENT;

    let res = client.put(url).body(body).headers(headers).send().await?;

    if res.status().is_success() {
        Ok(())
    } else {
        let error_message = format!(
            "Status code: {}, Response body: {}",
            res.status(),
            res.text().await?
        );
        Err(error_message.into())
    }
}

// Api: Emea v1
// Scope: https://ic3.teams.office.com/.default
pub async fn start_thread(
    token: &AccessToken,
    body: String,
) -> Result<String, Box<dyn std::error::Error>> {
    let url = &format!("{}/v1/threads", region::urls().chat_service);

    if LOG_REQUESTS {
        println!("Log: POST {}", url);
    }

    let access_token = format!("Bearer {}", token.value);

    let mut headers = HeaderMap::new();
    headers.insert("authorization", access_token.parse()?);

    let client = &*CLIENT;

    let res = client.post(url).body(body).headers(headers).send().await?;

    if res.status().is_success() {
        if let Some(location) = res.headers().get(LOCATION) {
            Ok(location.to_str()?.to_string())
        } else {
            Err("Couldn't get location header".into())
        }
    } else {
        let error_message = format!(
            "Status code: {}, Response body: {}",
            res.status(),
            res.text().await?
        );
        Err(error_message.into())
    }
}

// Api: Emea v1
// Scope: https://ic3.teams.office.com/.default
pub async fn add_member(
    token: &AccessToken,
    thread_id: &str,
    body: String,
) -> Result<(), Box<dyn std::error::Error>> {
    let url = format!(
        "{}/v1/threads/{}/members",
        region::urls().chat_service, thread_id
    );

    if LOG_REQUESTS {
        println!("Log: PUT {}", url);
    }

    let access_token = format!("Bearer {}", token.value);

    let mut headers = HeaderMap::new();
    headers.insert("authorization", access_token.parse()?);

    let client = &*CLIENT;

    let res = client.put(url).body(body).headers(headers).send().await?;

    if res.status().is_success() {
        Ok(())
    } else {
        let error_message = format!(
            "Status code: {}, Response body: {}",
            res.status(),
            res.text().await?
        );
        Err(error_message.into())
    }
}

// Names a group chat, for everyone in it
pub async fn rename_chat(token: &AccessToken, thread_id: &str, name: &str) -> Result<(), String> {
    let url = format!("{}/v1/threads/{}/properties?name=topic", region::urls().chat_service, thread_id);

    if LOG_REQUESTS {
        println!("Log: PUT {}", url);
    }

    let res = CLIENT
        .put(url)
        .bearer_auth(&token.value)
        .json(&serde_json::json!({ "topic": name }))
        .send()
        .await
        .map_err(|e| e.to_string())?;

    if res.status().is_success() { Ok(()) } else { Err(status_error(res).await.to_string()) }
}

// Giphy's media servers, the only place a gif in a message is fetched from, so a message can't
// make the app call any other server
fn is_giphy_url(url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(url) else {
        return false;
    };
    let Some(host) = parsed.host_str() else {
        return false;
    };

    parsed.scheme() == "https" && host.ends_with(".giphy.com")
}

// Far above any gif Teams sends
const MAX_GIF_BYTES: usize = 20 * 1024 * 1024;

// Without following redirects, which could lead anywhere
pub async fn download_giphy(url: &str) -> Result<Bytes, Box<dyn std::error::Error>> {
    if !is_giphy_url(url) {
        return Err(format!("Refusing to download a gif from {}", url).into());
    }

    let mut res = CLIENT.get(url).send().await?.error_for_status()?;
    if res.content_length().is_some_and(|length| length > MAX_GIF_BYTES as u64) {
        return Err(format!("The gif at {} is too big", url).into());
    }

    let mut bytes = Vec::new();
    while let Some(chunk) = res.chunk().await? {
        bytes.extend_from_slice(&chunk);
        if bytes.len() > MAX_GIF_BYTES {
            return Err(format!("The gif at {} is too big", url).into());
        }
    }
    Ok(Bytes::from(bytes))
}

// Api: Unified presence
// Scope: https://presence.teams.microsoft.com/.default
// Sets the status picked in the profile menu, as Teams web does. The global presence host serves
// every region. Teams keeps it for a week unless desiredExpirationTime says sooner.
pub async fn set_status(token: &AccessToken, choice: crate::my_status::Choice) -> std::result::Result<(), String> {
    let url = "https://presence.teams.microsoft.com/v1/me/forceavailability/";
    if LOG_REQUESTS {
        println!("Log: PUT {}", url);
    }
    let body = match choice.availability() {
        Some(availability) => json!({ "availability": availability }),
        // DELETE on the same URL is what clearing it would be, but the service refuses it with
        // 401 (substatus 40102) for this token. A status that expires in a few seconds clears it
        // just the same: past it, Teams goes back to the status it works out itself.
        None => json!({
            "availability": "Available",
            "desiredExpirationTime": (chrono::Utc::now() + chrono::Duration::seconds(5))
                .to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        }),
    };

    let res = crate::presence_http::send(url, |url| {
        CLIENT
            .put(url)
            .bearer_auth(&token.value)
            .header("x-ms-client-version", TEAMS_CLIENT_VERSION)
            .json(&body)
    })
    .await
    .map_err(|e| e.to_string())?;
    if res.status().is_success() {
        Ok(())
    } else {
        Err(format!("Status code: {}, Response body: {}", res.status(), res.text().await.unwrap_or_default()))
    }
}

pub const SEARCH_SCOPE: &str = "https://substrate.office.com/search/.default";

// Teams asked to wait this long before searching again
#[derive(Debug)]
pub struct Throttled(pub Duration);

impl std::fmt::Display for Throttled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Throttled for {}s", self.0.as_secs())
    }
}

impl std::error::Error for Throttled {}

// The ids Teams web sends with each query, a random uuid each
fn random_uuid() -> String {
    let n: u128 = rand::random();
    let hex = format!("{n:032x}");
    format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..])
}

// Substrate search, what Teams web's search box calls. The query is KQL, see search.rs. Not retried
// here on throttling: the error says how long to wait, and search waits that before asking again.
// Scope: https://substrate.office.com/search/.default
pub async fn substrate_search(
    token: &AccessToken,
    kql: &str,
    from: usize,
    size: usize,
) -> Result<SearchPage, Box<dyn std::error::Error>> {
    let url = "https://substrate.office.com/search/api/v2/query";
    if LOG_REQUESTS {
        println!("Log: POST {} {}", url, kql);
    }

    let body = json!({
        "entityRequests": [{
            "entityType": "Message",
            "contentSources": ["Teams"],
            "propertySet": "Optimized",
            "fields": [
                "ClientConversationId", "ClientThreadId", "DateTimeReceived", "From",
                "Preview", "ChannelName", "TeamName", "DisplayTo",
                "Extension_SkypeSpaces_ConversationPost_Extension_SkypeGroupId_String"
            ],
            "query": { "queryString": kql, "displayQueryString": kql },
            "from": from,
            "size": size,
            "topResultsCount": 0,
        }],
        "cvid": random_uuid(),
        "logicalId": random_uuid(),
        "scenario": {
            "Dimensions": [
                { "DimensionName": "QueryType", "DimensionValue": "Messages" },
                { "DimensionName": "FormFactor", "DimensionValue": "general.web.reactSearch" }
            ],
            "Name": "powerbar"
        },
    });

    let res = CLIENT
        .post(url)
        .bearer_auth(&token.value)
        .json(&body)
        .send()
        .await?;
    if matches!(
        res.status(),
        StatusCode::TOO_MANY_REQUESTS | StatusCode::SERVICE_UNAVAILABLE
    ) {
        return Err(Throttled(Duration::from_secs(retry_after(&res))).into());
    }
    if !res.status().is_success() {
        return Err(status_error(res).await);
    }

    let response: SearchResponse = parse_json(&res.text().await?)?;
    let result_set = response
        .entity_sets
        .into_iter()
        .next()
        .and_then(|set| set.result_sets.into_iter().next())
        .unwrap_or_default();
    Ok(SearchPage {
        total: result_set.total,
        more: result_set.more_results_available,
        hits: result_set.results.into_iter().map(|result| result.source).collect(),
    })
}


#[cfg(test)]
mod tests {
    use super::{is_giphy_url, is_teams_media_url};

    #[test]
    fn gifs_only_come_from_giphy() {
        assert!(is_giphy_url("https://media4.giphy.com/media/abc/giphy.gif"));

        assert!(!is_giphy_url("http://media4.giphy.com/media/abc/giphy.gif"));
        assert!(!is_giphy_url("https://media4.giphy.com.attacker.example/x.gif"));
        assert!(!is_giphy_url("https://media4.giphy.com@attacker.example/x.gif"));
        assert!(!is_giphy_url("https://notgiphy.com/x.gif"));
        assert!(!is_giphy_url("https://192.168.1.1/x.gif"));
        assert!(!is_giphy_url(""));
    }

    #[test]
    fn only_teams_media_hosts_get_the_skype_token() {
        assert!(is_teams_media_url("https://eu-api.asm.skype.com/v1/objects/0-weu-d1/views/imgo"));
        assert!(is_teams_media_url("https://eu-prod.asyncgw.teams.microsoft.com/v1/objects/x/views/imgo"));

        assert!(!is_teams_media_url("https://attacker.example/x.png"));
        assert!(!is_teams_media_url("http://eu-api.asm.skype.com/v1/objects/x"));
        assert!(!is_teams_media_url("https://eu-api.asm.skype.com@attacker.example/x"));
        assert!(!is_teams_media_url("https://eu-api.asm.skype.com.attacker.example/x"));
        assert!(!is_teams_media_url("https://evilasm.skype.com.example/x"));
        assert!(!is_teams_media_url(""));
    }
}
