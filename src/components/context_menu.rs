use crate::draft::DraftReply;
use crate::parsing::message_plain_text;
use crate::types::MessageAreaAction;
use crate::{Message, shortcuts, style};
use iced::widget::{button, column, container, row, space, text};
use iced::{Alignment, Border, Element, Length, Point, border};

// What a right click was on
#[derive(Debug, Clone)]
pub enum Target {
    Message { message: Box<crate::api::Message>, can_reply: bool, can_edit: bool },
    MessageArea,
}

#[derive(Debug, Clone)]
pub struct ContextMenu {
    pub at: Point,
    pub target: Target,
    pub link: Option<String>, // The one under the click
    pub selected: String,     // In the messages, empty without a selection
}

struct Item {
    label: &'static str,
    keys: &'static str,
    message: Message,
}

fn item(label: &'static str, keys: &'static str, message: Message) -> Item {
    Item { label, keys, message }
}

// Whether the message box has text, and whether some of it is selected
fn items(menu: &ContextMenu, has_text: bool, has_selection: bool) -> Vec<Item> {
    let mut items = Vec::new();
    match &menu.target {
        Target::Message { message, can_reply, can_edit } => {
            if !menu.selected.is_empty() {
                items.push(item("Copy", "⌘C", Message::CopyText(menu.selected.clone())));
            }
            if let Some(link) = &menu.link {
                items.push(item("Copy link", "", Message::CopyText(link.clone())));
            }
            let text = message_plain_text(message);
            if !text.trim().is_empty() {
                items.push(item("Copy message", "", Message::CopyText(text)));
            }
            if *can_reply {
                items.push(item("Reply", "", Message::Reply(DraftReply::of(message))));
            }
            if *can_edit && let Some(id) = &message.id {
                items.push(item("Edit message", "", Message::EditMessage(id.clone())));
            }
        }
        Target::MessageArea => {
            let action = Message::MessageAreaAction;
            if has_selection {
                items.push(item("Cut", "⌘X", action(MessageAreaAction::Cut)));
                items.push(item("Copy", "⌘C", action(MessageAreaAction::Copy)));
            }
            items.push(item("Paste", "⌘V", action(MessageAreaAction::Paste)));
            if has_text {
                items.push(item("Select all", "⌘A", action(MessageAreaAction::SelectAll)));
            }
        }
    }
    items
}

pub fn c_context_menu<'a>(
    theme: &'a style::Theme,
    menu: &ContextMenu,
    has_text: bool,
    has_selection: bool,
) -> Element<'a, Message> {
    let rows = items(menu, has_text, has_selection).into_iter().map(|item| {
        button(
            row![
                text(item.label).size(14),
                space().width(Length::Fill),
                text(shortcuts::label(item.keys)).size(13).color(theme.colors.demo_text),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .padding([5, 8])
        .style(|_, status| button::Style {
            background: matches!(status, button::Status::Hovered | button::Status::Pressed)
                .then(|| theme.colors.foreground_button_nobg_selected.into()),
            text_color: theme.colors.text,
            border: border::rounded(4),
            ..Default::default()
        })
        .on_press(Message::ContextMenuPicked(Box::new(item.message)))
        .into()
    });

    container(column(rows))
        .width(190)
        .padding(4)
        .style(|_| container::Style {
            background: Some(theme.colors.tooltip.into()),
            border: Border { color: theme.colors.line, width: 1.0, radius: 6.into() },
            ..Default::default()
        })
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn labels(menu: &ContextMenu, has_text: bool, has_selection: bool) -> Vec<&'static str> {
        items(menu, has_text, has_selection).iter().map(|item| item.label).collect()
    }

    fn on_message(selected: &str, link: Option<&str>, can_reply: bool, can_edit: bool) -> ContextMenu {
        let message = serde_json::from_value(json!({
            "id": "1", "from": "8:orgid:ann", "messagetype": "Text", "content": "hi there",
        }))
        .unwrap();
        ContextMenu {
            at: Point::ORIGIN,
            target: Target::Message { message: Box::new(message), can_reply, can_edit },
            link: link.map(str::to_string),
            selected: selected.to_string(),
        }
    }

    #[test]
    fn copies_the_selection_first() {
        let menu = on_message("there", None, true, false);
        assert_eq!(labels(&menu, false, false), ["Copy", "Copy message", "Reply"]);
        let first = &items(&menu, false, false)[0].message;
        assert!(matches!(first, Message::CopyText(text) if text == "there"));
    }

    #[test]
    fn offers_only_what_applies() {
        assert_eq!(labels(&on_message("", None, false, false), false, false), ["Copy message"]);
        assert_eq!(
            labels(&on_message("", Some("https://example.com"), true, true), false, false),
            ["Copy link", "Copy message", "Reply", "Edit message"]
        );
    }

    #[test]
    fn the_message_box_cuts_only_a_selection() {
        let menu = ContextMenu { target: Target::MessageArea, ..on_message("", None, false, false) };
        assert_eq!(labels(&menu, false, false), ["Paste"]);
        assert_eq!(labels(&menu, true, false), ["Paste", "Select all"]);
        assert_eq!(labels(&menu, true, true), ["Cut", "Copy", "Paste", "Select all"]);
    }
}
