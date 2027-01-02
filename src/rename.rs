//! Renaming a group chat from its title.

use crate::api::Chat;
use crate::posting;

// Teams' own limit
const MAX_LENGTH: usize = 250;

/// The name being typed over a group's title.
#[derive(Debug, Clone)]
pub struct Renaming {
    pub chat_id: String,
    pub name: String,
    pub is_hovered: bool,
    // The click that opened it isn't one outside it
    pub just_opened: bool,
}

/// Groups I can write in. A meeting's chat has the name of the meeting, and a draft isn't on Teams yet.
pub fn can_rename(chat: &Chat) -> bool {
    chat.is_one_on_one == Some(false)
        // The chat with myself
        && chat.id != "48:notes"
        && !matches!(chat.chat_type.as_deref(), Some("draft" | "meeting"))
        && posting::chat_restriction(chat).is_none()
}

/// The name to save, or None if it's empty or still the same.
pub fn new_name(typed: &str, current: Option<&str>) -> Option<String> {
    let name: String = typed.trim().chars().take(MAX_LENGTH).collect();
    (!name.is_empty() && current != Some(name.as_str())).then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_groups_have_a_name_to_change() {
        let chat = |one_on_one: bool, chat_type: &str| -> Chat {
            serde_json::from_value(json!({
                "id": "19:a@thread.v2", "members": [], "isOneOnOne": one_on_one, "chatType": chat_type,
            }))
            .unwrap()
        };
        assert!(can_rename(&chat(false, "chat")));
        assert!(!can_rename(&chat(true, "chat")));
        assert!(!can_rename(&chat(false, "meeting")));
        assert!(!can_rename(&chat(false, "draft")));
        let mut closed = chat(false, "chat");
        closed.is_disabled = Some(true);
        assert!(!can_rename(&closed));
    }

    #[test]
    fn saves_only_a_different_name() {
        assert_eq!(new_name("  Lunch ", Some("Release")).as_deref(), Some("Lunch"));
        assert_eq!(new_name("Lunch", None).as_deref(), Some("Lunch"));
        assert_eq!(new_name("Release ", Some("Release")), None);
        assert_eq!(new_name("   ", Some("Release")), None);
        assert_eq!(new_name(&"é".repeat(300), None).unwrap().chars().count(), 250);
    }
}
