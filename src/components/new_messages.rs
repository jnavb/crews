use iced::widget::{container, space, stack, text};
use iced::{Border, Element, Length, padding};

use crate::widgets::click_area::click_area;
use crate::{Message, style, style::Theme};

// Lays a "new messages" pill over the bottom of a conversation, for messages that arrived while I
// was scrolled up; a click goes to them. The stack is there either way, so the list keeps its
// scroll position when the pill comes and goes.
pub fn c_new_messages_below<'a>(
    theme: &'a Theme,
    list: impl Into<Element<'a, Message>>,
    count: usize,
) -> Element<'a, Message> {
    let pill: Element<'a, Message> = if count == 0 {
        space().into()
    } else {
        let label = if count == 1 {
            "↓  1 new message".to_string()
        } else {
            format!("↓  {count} new messages")
        };
        click_area(
            container(text(label).size(12).color(theme.colors.foreground).font(style::SEMIBOLD))
            .padding(padding::vertical(5).horizontal(12))
            .style(|_| container::Style {
                background: Some(theme.colors.accent.into()),
                border: Border {
                    radius: 12.into(),
                    ..Default::default()
                },
                ..Default::default()
            }),
        )
        .interaction(iced::mouse::Interaction::Pointer)
        .on_press(Message::JumpToLatest)
        .into()
    };

    stack![
        list.into(),
        container(pill)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_bottom(Length::Fill)
            .center_x(Length::Fill)
            .padding(padding::bottom(10)),
    ]
    .into()
}
