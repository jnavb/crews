use std::time::Duration;

use crate::{Message, style::Theme};
use iced::{
    Alignment, Border, Element, Padding,
    widget::{container, row, text},
};

// Long enough not to flash while the mouse just passes over
const DELAY: Duration = Duration::from_millis(250);

pub mod tooltip {
    pub use iced::widget::tooltip::Position;
}

// iced's, after a moment
pub fn tooltip<'a>(
    content: impl Into<Element<'a, Message>>,
    tip: impl Into<Element<'a, Message>>,
    position: tooltip::Position,
) -> iced::widget::Tooltip<'a, Message> {
    iced::widget::tooltip(content, tip, position).delay(DELAY)
}

pub fn c_tooltip<'a>(theme: &'a Theme, message: impl text::IntoFragment<'a>) -> Element<'a, Message> {
    c_tooltip_box(theme, text(message).wrapping(text::Wrapping::WordOrGlyph), 150.0)
}

// The tooltip's box around any content
pub fn c_tooltip_box<'a>(
    theme: &Theme,
    content: impl Into<Element<'a, Message>>,
    max_width: f32,
) -> Element<'a, Message> {
    let background = theme.colors.tooltip;
    let line = theme.colors.line;
    container(content)
        .max_width(max_width)
        .style(move |_| container::Style {
            background: Some(background.into()),
            border: Border {
                color: line,
                width: 1.0,
                radius: 4.0.into(),
            },
            ..Default::default()
        })
        .padding(Padding {
            top: 6.0,
            bottom: 6.0,
            right: 8.0,
            left: 8.0,
        })
        .into()
}

// A tooltip that also shows the button's keyboard shortcut, dimmed
pub fn c_tooltip_shortcut<'a>(
    theme: &'a Theme,
    message: &'a str,
    keys: &'a str,
) -> Element<'a, Message> {
    container(
        row![text(message), text(crate::shortcuts::label(keys)).color(theme.colors.demo_text)]
            .spacing(8)
            .align_y(Alignment::Center),
    )
    .style(|_| container::Style {
        background: Some(theme.colors.tooltip.into()),
        border: Border {
            color: theme.colors.line,
            width: 1.0,
            radius: 4.0.into(),
        },
        ..Default::default()
    })
    .padding(Padding {
        top: 6.0,
        bottom: 6.0,
        right: 8.0,
        left: 8.0,
    })
    .into()
}
