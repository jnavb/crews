// Tells Teams whether the user is at this device. Without it, a status picked here loses to
// another device's: with the Teams app closed, an idle phone shows the user as away.
//
// The device is registered with "Direct" reporting, so it's Crews that says active or inactive.

use crate::api::{CLIENT, TEAMS_CLIENT_VERSION};
use crate::api_types::AccessToken;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

const SERVICE: &str = "https://presence.teams.microsoft.com/v1";
const IDLE_AFTER: Duration = Duration::from_secs(5 * 60);
// Reports repeat, or the service takes the device for gone
const REPORT_EVERY: Duration = Duration::from_secs(120);

// What was last reported, and when
#[derive(Debug, Default)]
pub struct Reports {
    last: Option<(Instant, bool)>,
}

impl Reports {
    // Whether to report now. Marks it as reported.
    pub fn take_due(&mut self, active: bool, now: Instant) -> bool {
        let due = self
            .last
            .is_none_or(|(at, was_active)| was_active != active || now.duration_since(at) >= REPORT_EVERY);
        if due {
            self.last = Some((now, active));
        }
        due
    }

    // The next check reports whatever the state is
    pub fn reset(&mut self) {
        self.last = None;
    }
}

// Input anywhere on the Mac counts, as in Teams. Elsewhere it's whether Crews has focus.
pub fn is_active(window_focused: bool) -> bool {
    seconds_since_input().map_or(window_focused, |seconds| seconds < IDLE_AFTER.as_secs_f64())
}

#[cfg(target_os = "macos")]
fn seconds_since_input() -> Option<f64> {
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGEventSourceSecondsSinceLastEventType(source_state: i32, event_type: u32) -> f64;
    }
    const COMBINED_SESSION_STATE: i32 = 0;
    const ANY_INPUT_EVENT: u32 = u32::MAX;
    // SAFETY: takes plain values and only reads the session's state
    Some(unsafe { CGEventSourceSecondsSinceLastEventType(COMBINED_SESSION_STATE, ANY_INPUT_EVENT) })
}

#[cfg(not(target_os = "macos"))]
fn seconds_since_input() -> Option<f64> {
    None
}

// Api: Unified presence
// Scope: https://presence.teams.microsoft.com/.default
pub async fn report(token: &AccessToken, endpoint: &str, active: bool) -> Result<(), String> {
    let activity = json!({ "endpointId": endpoint, "isActive": active });
    let status = send(token, endpoint, reqwest::Method::POST, "me/reportmyactivity/", &activity).await?;
    if status != reqwest::StatusCode::NOT_FOUND {
        return check(status);
    }

    // Not registered yet, or the service forgot it (after a sleep, say)
    let device = json!({
        "id": endpoint,
        "availability": "Available",
        "activity": "Available",
        "activityReporting": "Direct",
        "deviceType": "Web",
    });
    check(send(token, endpoint, reqwest::Method::PUT, "me/endpoints/", &device).await?)?;
    check(send(token, endpoint, reqwest::Method::POST, "me/reportmyactivity/", &activity).await?)
}

fn check(status: reqwest::StatusCode) -> Result<(), String> {
    if status.is_success() { Ok(()) } else { Err(format!("Status code: {status}")) }
}

async fn send(
    token: &AccessToken,
    endpoint: &str,
    method: reqwest::Method,
    path: &str,
    body: &Value,
) -> Result<reqwest::StatusCode, String> {
    crate::presence_http::send(&format!("{SERVICE}/{path}"), |url| {
        CLIENT
            .request(method.clone(), url)
            .bearer_auth(&token.value)
            .header("x-ms-client-user-agent", "Teams-V2-Web")
            .header("x-ms-client-version", TEAMS_CLIENT_VERSION)
            .header("x-ms-correlation-id", "1")
            .header("x-ms-endpoint-id", endpoint)
            .json(body)
    })
    .await
    .map(|res| res.status())
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_changes_at_once_and_repeats_the_rest() {
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        let mut reports = Reports::default();
        assert!(reports.take_due(true, at(0)));
        assert!(!reports.take_due(true, at(30)));
        assert!(reports.take_due(false, at(60)));
        assert!(!reports.take_due(false, at(179)));
        assert!(reports.take_due(false, at(180)));
        reports.reset();
        assert!(reports.take_due(false, at(181)));
    }
}
