// Slack-style keyboard shortcuts. App-wide ones are handled in the keyboard event handler, the
// composer ones in the message area's key binding, which lets the app-wide ones through.

use std::borrow::Cow;

use iced::keyboard::key::{Code, Named, Physical};
use iced::keyboard::{Key, Modifiers};

use crate::Message;
use crate::types::MessageAreaAction;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shortcut {
    QuickSwitcher,
    Search,           // Messages in the open conversation
    SearchEverywhere, // Messages anywhere
    EditAlias, // Of the selected quick switcher result
    NewChat,
    Activity,
    ToggleMembers,
    ShortcutsHelp,
    Settings,
    Back,
    Forward,
    PreviousConversation,
    NextConversation,
    PreviousUnread,
    NextUnread,
    ZoomIn,
    ZoomOut,
    Chats,
    Team(usize), // Index into the sidebar's teams
}

// Browser-style zoom levels the Cmd+ / Cmd- shortcuts step through
pub const ZOOM_LEVELS: &[f32] = &[0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0];

// Shortcuts are written the macOS way (⌘⇧F) everywhere they're shown, and go through label()
// first: on Linux and Windows, where Modifiers::command() is Ctrl, that spells them Ctrl+Shift+F.
pub fn label(mac: &str) -> Cow<'_, str> {
    if cfg!(target_os = "macos") || !mac.contains(['⌘', '⌃', '⌥', '⇧', '↵', '⌫']) {
        return Cow::Borrowed(mac);
    }

    let mut out = String::new();
    // In the order Linux and Windows write them: Ctrl+Alt+Shift+
    let mut held = [false; 3];
    for c in mac.chars() {
        match c {
            '⌘' | '⌃' => held[0] = true,
            '⌥' => held[1] = true,
            '⇧' => held[2] = true,
            _ => {
                for (name, on) in ["Ctrl", "Alt", "Shift"].into_iter().zip(held) {
                    if on {
                        out.push_str(name);
                        out.push('+');
                    }
                }
                held = [false; 3];
                match c {
                    '↵' => out.push_str("Enter"),
                    '⌫' => out.push_str("Backspace"),
                    _ => out.push(c),
                }
            }
        }
    }
    Cow::Owned(out)
}

// Shown in the Cmd+/ overlay, grouped by section
pub const SHORTCUTS_HELP: &[(&str, &[(&str, &str)])] = &[
    (
        "Navigation",
        &[
            ("⌘K", "Jump to a chat, channel or person"),
            ("⌘E", "In ⌘K: set an alias for the selected result"),
            ("⌘F", "Search messages in this conversation"),
            ("⌘⇧F", "Search all messages"),
            ("⌘N", "New chat"),
            ("⌥↑ / ⌥↓", "Previous / next conversation"),
            ("⌥⇧↑ / ⌥⇧↓", "Previous / next unread chat"),
            ("⌘[ / ⌘]", "Back / forward, also the mouse's side buttons"),
            ("⌘0", "Chats"),
            ("⌘1 … ⌘9", "Jump to a team"),
            ("⌘⇧M", "Activity"),
            ("⌘.", "Toggle chat members"),
            ("⌘/", "Show keyboard shortcuts"),
            ("⌘,", "Settings"),
            ("⌘+ / ⌘-", "Zoom in / out"),
        ],
    ),
    (
        "Message box",
        &[
            ("⌘B", "Bold"),
            ("⌘I", "Italic"),
            ("⌘⇧X", "Strikethrough"),
            ("⌘⇧C", "Code"),
            ("⌘⌥⇧C", "Code block"),
            ("⌘⇧9", "Quote"),
            ("⌘⇧8", "Bulleted list"),
            ("⌘⇧7", "Numbered list"),
            ("⌘⇧U", "Link"),
            ("⌘U", "Attach files"),
            ("⌘V", "Paste text or images"),
            ("⇧↵", "New line"),
            ("```", "Code block, ↓ at its end leaves it"),
            ("⌘↵", "Send, also from a code block"),
        ],
    ),
];

pub fn global_shortcut(key: &Key, physical_key: Physical, modifiers: Modifiers) -> Option<Shortcut> {
    if let Key::Named(named @ (Named::ArrowUp | Named::ArrowDown)) = key {
        if !modifiers.alt() || modifiers.command() {
            return None;
        }

        let up = *named == Named::ArrowUp;
        return Some(match (modifiers.shift(), up) {
            (false, true) => Shortcut::PreviousConversation,
            (false, false) => Shortcut::NextConversation,
            (true, true) => Shortcut::PreviousUnread,
            (true, false) => Shortcut::NextUnread,
        });
    }

    if !modifiers.command() || modifiers.alt() {
        return None;
    }

    match (latin(key, physical_key)?, modifiers.shift()) {
        ('k', false) => Some(Shortcut::QuickSwitcher),
        ('f', false) => Some(Shortcut::Search),
        ('f', true) => Some(Shortcut::SearchEverywhere),
        ('e', false) => Some(Shortcut::EditAlias),
        ('n', false) => Some(Shortcut::NewChat),
        ('m', true) => Some(Shortcut::Activity),
        ('.', _) => Some(Shortcut::ToggleMembers),
        ('/', _) => Some(Shortcut::ShortcutsHelp),
        (',', false) => Some(Shortcut::Settings),
        ('[', false) => Some(Shortcut::Back),
        (']', false) => Some(Shortcut::Forward),
        // "+" is Shift+= on a US keyboard and has its own key on a Spanish one
        ('=' | '+', _) => Some(Shortcut::ZoomIn),
        ('-', _) => Some(Shortcut::ZoomOut),
        ('0', false) => Some(Shortcut::Chats),
        (digit @ '1'..='9', false) => Some(Shortcut::Team(digit as usize - '1' as usize)),
        _ => None,
    }
}

pub fn composer_shortcut(key: &Key, physical_key: Physical, modifiers: Modifiers) -> Option<Message> {
    if !modifiers.command() {
        return None;
    }

    let action = match (latin(key, physical_key)?, modifiers.shift(), modifiers.alt()) {
        ('b', false, false) => MessageAreaAction::Bold,
        ('i', false, false) => MessageAreaAction::Italic,
        ('u', false, false) => return Some(Message::UploadFile),
        // Replaces the text editor's own paste, which only knows text
        ('v', false, false) => return Some(Message::Paste),
        ('x', true, false) => MessageAreaAction::Striketrough,
        ('c', true, false) => MessageAreaAction::Code,
        ('c', true, true) => MessageAreaAction::CodeBlock,
        ('9', true, false) => MessageAreaAction::Blockquote,
        ('8', true, false) => MessageAreaAction::List,
        ('7', true, false) => MessageAreaAction::OrderedList,
        ('u', true, false) => MessageAreaAction::Link,
        _ => return None,
    };

    Some(Message::MessageAreaAction(action))
}

// The character a shortcut is named after. Falls back to the key's position when Option or Shift
// turn it into something else (Option+C is "ç", Shift+9 is "("), or the layout puts the symbol
// elsewhere, e.g. "[" on a Spanish keyboard.
fn latin(key: &Key, physical_key: Physical) -> Option<char> {
    if let Some(c) = key.to_latin(physical_key).map(|c| c.to_ascii_lowercase())
        && (c.is_ascii_alphanumeric() || "[]./=+-,".contains(c))
    {
        return Some(c);
    }

    let Physical::Code(code) = physical_key else {
        return None;
    };

    Some(match code {
        Code::KeyB => 'b',
        Code::KeyC => 'c',
        Code::KeyI => 'i',
        Code::KeyK => 'k',
        Code::KeyM => 'm',
        Code::KeyN => 'n',
        Code::KeyU => 'u',
        Code::KeyV => 'v',
        Code::KeyX => 'x',
        Code::Digit1 => '1',
        Code::Digit2 => '2',
        Code::Digit3 => '3',
        Code::Digit4 => '4',
        Code::Digit5 => '5',
        Code::Digit6 => '6',
        Code::Digit7 => '7',
        Code::Digit8 => '8',
        Code::Digit9 => '9',
        Code::Digit0 => '0',
        Code::Equal => '=',
        Code::Minus => '-',
        Code::BracketLeft => '[',
        Code::BracketRight => ']',
        Code::Period => '.',
        Code::Slash => '/',
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::keyboard::key::NativeCode;

    #[test]
    #[cfg(not(target_os = "macos"))]
    fn labels_spell_out_modifiers_off_macos() {
        assert_eq!(label("⌘K"), "Ctrl+K");
        assert_eq!(label("⌘⇧F"), "Ctrl+Shift+F");
        assert_eq!(label("⌘⌥⇧C"), "Ctrl+Alt+Shift+C");
        assert_eq!(label("⌥⇧↑ / ⌥⇧↓"), "Alt+Shift+↑ / Alt+Shift+↓");
        assert_eq!(label("⌘[ / ⌘]"), "Ctrl+[ / Ctrl+]");
        assert_eq!(label("⌘1 … ⌘9"), "Ctrl+1 … Ctrl+9");
        assert_eq!(label("⇧↵"), "Shift+Enter");
        assert_eq!(label("In ⌘K: set an alias"), "In Ctrl+K: set an alias");
        assert_eq!(label("↑↓ navigate · ↵ open · esc close"), "↑↓ navigate · Enter open · esc close");
        assert_eq!(label(" · ⌫ remove filter"), " · Backspace remove filter");
        assert!(matches!(label("esc close"), Cow::Borrowed(_)));
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn labels_keep_the_symbols_on_macos() {
        assert_eq!(label("⌘⌥⇧C"), "⌘⌥⇧C");
    }

    fn press(c: &str, code: Code) -> (Key, Physical) {
        (Key::Character(c.into()), Physical::Code(code))
    }

    #[test]
    fn code_block_survives_option_turning_c_into_cedilla() {
        let (key, physical) = press("ç", Code::KeyC);
        let modifiers = Modifiers::COMMAND | Modifiers::SHIFT | Modifiers::ALT;

        assert!(matches!(
            composer_shortcut(&key, physical, modifiers),
            Some(Message::MessageAreaAction(MessageAreaAction::CodeBlock))
        ));
    }

    #[test]
    fn inline_code_and_lists_use_shift() {
        let (key, physical) = press("c", Code::KeyC);
        assert!(matches!(
            composer_shortcut(&key, physical, Modifiers::COMMAND | Modifiers::SHIFT),
            Some(Message::MessageAreaAction(MessageAreaAction::Code))
        ));

        let (key, physical) = press("(", Code::Digit9);
        assert!(matches!(
            composer_shortcut(&key, physical, Modifiers::COMMAND | Modifiers::SHIFT),
            Some(Message::MessageAreaAction(MessageAreaAction::Blockquote))
        ));

        // Plain Cmd+C stays copy
        let (key, physical) = press("c", Code::KeyC);
        assert!(composer_shortcut(&key, physical, Modifiers::COMMAND).is_none());
    }

    #[test]
    fn brackets_found_by_position_on_other_layouts() {
        // "[" sits on the "`" key of a Spanish keyboard
        let (key, physical) = press("`", Code::BracketLeft);
        assert_eq!(global_shortcut(&key, physical, Modifiers::COMMAND), Some(Shortcut::Back));
    }

    #[test]
    fn zoom_with_plus_and_minus() {
        let (key, physical) = press("=", Code::Equal);
        assert_eq!(global_shortcut(&key, physical, Modifiers::COMMAND), Some(Shortcut::ZoomIn));

        let (key, physical) = press("+", Code::Equal);
        assert_eq!(
            global_shortcut(&key, physical, Modifiers::COMMAND | Modifiers::SHIFT),
            Some(Shortcut::ZoomIn)
        );

        // "+" sits on the "]" key of a Spanish keyboard
        let (key, physical) = press("+", Code::BracketRight);
        assert_eq!(global_shortcut(&key, physical, Modifiers::COMMAND), Some(Shortcut::ZoomIn));

        let (key, physical) = press("-", Code::Minus);
        assert_eq!(global_shortcut(&key, physical, Modifiers::COMMAND), Some(Shortcut::ZoomOut));

    }

    #[test]
    fn comma_opens_settings() {
        let (key, physical) = press(",", Code::Comma);
        assert_eq!(global_shortcut(&key, physical, Modifiers::COMMAND), Some(Shortcut::Settings));
    }

    #[test]
    fn digits_jump_to_chats_and_teams() {
        let (key, physical) = press("0", Code::Digit0);
        assert_eq!(global_shortcut(&key, physical, Modifiers::COMMAND), Some(Shortcut::Chats));

        let (key, physical) = press("1", Code::Digit1);
        assert_eq!(global_shortcut(&key, physical, Modifiers::COMMAND), Some(Shortcut::Team(0)));

        // A French keyboard types "&" on the 1 key without Shift
        let (key, physical) = press("&", Code::Digit1);
        assert_eq!(global_shortcut(&key, physical, Modifiers::COMMAND), Some(Shortcut::Team(0)));

        let (key, physical) = press("9", Code::Digit9);
        assert_eq!(global_shortcut(&key, physical, Modifiers::COMMAND), Some(Shortcut::Team(8)));

        // Cmd+Shift+digit stays with the composer's lists and quote
        let (key, physical) = press("(", Code::Digit9);
        assert_eq!(global_shortcut(&key, physical, Modifiers::COMMAND | Modifiers::SHIFT), None);
    }

    #[test]
    fn option_arrows_move_between_conversations() {
        let up = Key::Named(Named::ArrowUp);
        let physical = Physical::Unidentified(NativeCode::Unidentified);

        assert_eq!(
            global_shortcut(&up, physical, Modifiers::ALT),
            Some(Shortcut::PreviousConversation)
        );
        assert_eq!(
            global_shortcut(&up, physical, Modifiers::ALT | Modifiers::SHIFT),
            Some(Shortcut::PreviousUnread)
        );
        assert_eq!(global_shortcut(&up, physical, Modifiers::empty()), None);
    }
}
