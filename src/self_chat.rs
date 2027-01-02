//! The chat with myself, for notes. Teams keeps it as the conversation "48:notes", but leaves it out
//! of the chat list it sends, so it is added here.

use serde_json::json;

use crate::api::{Chat, Message};
use crate::utils::local_arrival_time;

pub const ID: &str = "48:notes";

pub fn is_self_chat(chat: &Chat) -> bool {
    chat.id == ID
}

/// "Sam Ortega (You)", like Teams
pub fn title(my_name: Option<&str>) -> String {
    match my_name {
        Some(name) => format!("{name} (You)"),
        None => "You".to_string(),
    }
}

/// Puts the chat among the others by its last message, at the end while it has none. `last_message`
/// replaces the one it had unless that is newer.
pub fn place(chats: &mut Vec<Chat>, my_id: &str, last_message: Option<Message>) {
    // Before the first sign-in it isn't known who I am
    if my_id.is_empty() {
        return;
    }

    let known = chats.iter().position(is_self_chat).and_then(|at| chats.remove(at).last_message);
    let last_message = known.into_iter().chain(last_message).max_by_key(local_arrival_time);

    let mut chat: Chat = serde_json::from_value(json!({
        "id": ID,
        "members": [{ "mri": format!("8:orgid:{my_id}") }],
        "isRead": true,
        "isOneOnOne": true,
        "chatType": "chat",
    }))
    .expect("a chat only needs an id and members");

    let time = last_message.as_ref().and_then(local_arrival_time);
    let at = time.and_then(|time| {
        chats.iter().position(|other| {
            other.last_message.as_ref().and_then(local_arrival_time).is_some_and(|other| other < time)
        })
    });
    chat.last_message = last_message;
    chats.insert(at.unwrap_or(chats.len()), chat);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(day: u32) -> Message {
        let time = format!("2026-12-{day:02}T10:00:00Z");
        serde_json::from_value(json!({ "from": "8:orgid:me", "originalarrivaltime": time })).unwrap()
    }

    fn chats() -> Vec<Chat> {
        [("draft:1", None), ("a", Some(20)), ("b", Some(10))]
            .into_iter()
            .map(|(id, day)| {
                let mut chat: Chat = serde_json::from_value(json!({ "id": id, "members": [] })).unwrap();
                chat.last_message = day.map(message);
                chat
            })
            .collect()
    }

    fn ids(chats: &[Chat]) -> Vec<&str> {
        chats.iter().map(|chat| chat.id.as_str()).collect()
    }

    #[test]
    fn goes_where_its_last_message_puts_it() {
        for (day, expected) in [
            (Some(25), ["draft:1", ID, "a", "b"]),
            (Some(15), ["draft:1", "a", ID, "b"]),
            (Some(5), ["draft:1", "a", "b", ID]),
            (None, ["draft:1", "a", "b", ID]),
        ] {
            let mut chats = chats();
            place(&mut chats, "me", day.map(message));
            assert_eq!(ids(&chats), expected);
        }
    }

    #[test]
    fn is_there_once_and_keeps_the_newest_message() {
        let mut chats = chats();
        place(&mut chats, "me", Some(message(25)));
        // An answer from before I wrote, and a list without the chat's last message
        place(&mut chats, "me", Some(message(5)));
        place(&mut chats, "me", None);
        assert_eq!(ids(&chats), ["draft:1", ID, "a", "b"]);
    }

    #[test]
    fn waits_until_i_am_known() {
        let mut chats = chats();
        place(&mut chats, "", None);
        assert_eq!(chats.len(), 3);
    }
}
