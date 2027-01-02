//! How far the others have read a chat, for the eye next to my last message they've all seen.

use std::collections::HashMap;

use serde_json::Value;

use crate::api::{Chat, Message};
use crate::message_kind::MessageKind;

// Teams doesn't show it in bigger groups either
const MAX_MEMBERS: usize = 20;

/// By MRI, the time in ms of the last message each member has read. A message's id is its time.
pub type ReadUpTo = HashMap<String, u64>;

/// {"consumptionhorizons": [{"id": "8:orgid:…", "consumptionhorizon": "<last read message>;<when>;<client id>"}]}
pub fn parse(body: &Value) -> ReadUpTo {
    body["consumptionhorizons"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|member| {
            let time = member["consumptionhorizon"].as_str()?.split(';').next()?.parse().ok()?;
            Some((member["id"].as_str()?.to_string(), time))
        })
        .collect()
}

/// The websocket says so when somebody reads a chat.
pub fn is_update(body: &str) -> bool {
    let Ok(body) = serde_json::from_str::<Value>(body) else {
        return false;
    };
    let names = |value: &Value| value.as_str().is_some_and(|name| name.contains("ConsumptionHorizon"));
    names(&body["resourceType"]) || names(&body["resource"]["messagetype"])
}

fn is_mine(message: &Message, my_mri: &str) -> bool {
    message.from.as_deref() == Some(my_mri) && MessageKind::of(message).is_user_message()
}

fn time(message: &Message) -> Option<u64> {
    message.id.as_deref()?.parse().ok()
}

/// The id of my last message, of these newest first, that everyone else in the chat has read.
pub fn seen<'a>(chat: &Chat, messages: &'a [Message], read: &ReadUpTo, my_mri: &str) -> Option<&'a str> {
    if chat.members.len() > MAX_MEMBERS {
        return None;
    }
    let all_read = chat
        .members
        .iter()
        .filter(|member| member.mri != my_mri)
        .map(|member| read.get(&member.mri).copied().unwrap_or(0))
        .min()?;
    messages
        .iter()
        .find(|message| is_mine(message, my_mri) && time(message).is_some_and(|time| time <= all_read))?
        .id
        .as_deref()
}

/// Whether my newest message may still be waiting to be read.
pub fn is_waiting(chat: &Chat, messages: &[Message], read: &ReadUpTo, my_mri: &str) -> bool {
    let newest = messages.iter().find(|message| is_mine(message, my_mri));
    chat.members.len() <= MAX_MEMBERS
        // Nobody to wait for in the chat with myself
        && chat.members.iter().any(|member| member.mri != my_mri)
        && newest.is_some_and(|newest| newest.id.as_deref() != seen(chat, messages, read, my_mri))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ME: &str = "8:orgid:me";

    fn chat(members: &[&str]) -> Chat {
        let members: Vec<_> = members.iter().map(|id| json!({ "mri": format!("8:orgid:{id}") })).collect();
        serde_json::from_value(json!({ "id": "19:chat", "members": members })).unwrap()
    }

    fn message(id: u64, from: &str) -> Message {
        serde_json::from_value(json!({
            "id": id.to_string(), "from": format!("8:orgid:{from}"), "messagetype": "Text", "content": "hi",
        }))
        .unwrap()
    }

    fn read(times: &[(&str, u64)]) -> ReadUpTo {
        times.iter().map(|(id, time)| (format!("8:orgid:{id}"), *time)).collect()
    }

    #[test]
    fn reads_the_positions() {
        let body = json!({ "id": "19:chat", "consumptionhorizons": [
            { "id": "8:orgid:ann", "consumptionhorizon": "1700000000100;1700000000200;1234567890123456789" },
            { "id": "8:orgid:bob", "consumptionhorizon": "" },
        ]});
        assert_eq!(parse(&body), read(&[("ann", 1700000000100)]));
        assert!(parse(&json!({})).is_empty());
    }

    #[test]
    fn marks_my_last_message_that_was_read() {
        let chat = chat(&["me", "ann"]);
        let messages = [message(40, "me"), message(30, "ann"), message(20, "me"), message(10, "me")];
        assert_eq!(seen(&chat, &messages, &read(&[("ann", 30)]), ME), Some("20"));
        assert_eq!(seen(&chat, &messages, &read(&[("ann", 40)]), ME), Some("40"));
        assert_eq!(seen(&chat, &messages, &read(&[("ann", 5)]), ME), None);
        assert_eq!(seen(&chat, &messages, &read(&[("me", 99)]), ME), None);
        assert!(is_waiting(&chat, &messages, &read(&[("ann", 30)]), ME));
        assert!(!is_waiting(&chat, &messages, &read(&[("ann", 40)]), ME));
        assert!(!is_waiting(&self::chat(&["me"]), &messages, &read(&[]), ME));
    }

    #[test]
    fn a_group_has_seen_it_once_everyone_has() {
        let group = chat(&["me", "ann", "bob"]);
        let messages = [message(20, "me"), message(10, "me")];
        assert_eq!(seen(&group, &messages, &read(&[("ann", 20), ("bob", 10)]), ME), Some("10"));
        assert_eq!(seen(&group, &messages, &read(&[("ann", 20)]), ME), None);
        // Nobody else to read it
        assert_eq!(seen(&chat(&["me"]), &messages, &read(&[]), ME), None);
    }

    #[test]
    fn tells_updates_from_messages() {
        assert!(is_update(r#"{"resource": {"messagetype": "ThreadActivity/MemberConsumptionHorizonUpdate"}}"#));
        assert!(!is_update(r#"{"resource": {"messagetype": "Text", "content": "ConsumptionHorizon"}}"#));
        assert!(!is_update("not json"));
    }
}
