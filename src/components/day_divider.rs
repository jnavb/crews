use iced::widget::{container, row, space, text};
use iced::{Alignment, Element, Length, padding};

use crate::{Message, style, style::Theme};

// A line across the conversation with the day in the middle, shown before the first message
// of each day
pub fn c_day_divider(theme: &Theme, label: String) -> Element<'_, Message> {
    let line = || {
        container(space().width(Length::Fill).height(1))
            .style(|_| container::Style { background: Some(theme.shades.day_line.into()), ..Default::default() })
    };
    container(
        row![
            line(),
            text(label).size(12).font(style::MEDIUM).color(theme.colors.demo_text),
            line(),
        ]
        .spacing(10)
        .align_y(Alignment::Center),
    )
    .padding(padding::vertical(12))
    .into()
}
