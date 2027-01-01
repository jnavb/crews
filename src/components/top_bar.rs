use iced::widget::{column, container, mouse_area, row, space, text};
use iced::{Alignment, Border, Element, Length, padding};

use crate::components::horizontal_line::c_horizontal_line;
use crate::shortcuts::Shortcut;
use crate::widgets::click_area::click_area;
use crate::{Message, style, style::Theme};

pub const TOP_BAR_HEIGHT: f32 = 40.0;
pub const SEARCH_WIDTH: f32 = 480.0;
// The macOS window buttons are drawn on top of the bar's left side, the right side gets the same
// room so the search stays centered in the window. macOS doesn't zoom them, so the room shrinks as
// the app zooms in.
const WINDOW_BUTTONS_WIDTH: f32 = 78.0;

// Replaces the hidden macOS title bar: dragging its empty parts moves the window and double
// clicking zooms it, like a native title bar
pub fn c_top_bar<'a>(theme: &'a Theme, show_search: bool, zoom: f32) -> Element<'a, Message> {
    let content: Element<'a, Message> = if show_search {
        click_area(
            container(
                row![
                    style::icon(theme, "search.svg")
                        .width(14)
                        .height(14)
                        .opacity(0.6_f32),
                    text("Search").size(13).color(theme.colors.demo_text),
                    space().width(Length::Fill),
                    // Drawn like a key
                    container(text(crate::shortcuts::label("⌘K")).size(11).color(theme.colors.demo_text))
                        .padding(padding::horizontal(5))
                        .style(|_| container::Style {
                            background: Some(theme.colors.foreground.into()),
                            border: Border { color: theme.colors.line, width: 1.0, radius: 4.into() },
                            ..Default::default()
                        }),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .width(SEARCH_WIDTH)
            .padding(padding::vertical(4).horizontal(10))
            .style(|_| container::Style {
                background: Some(theme.colors.foreground_button.into()),
                border: Border {
                    color: theme.colors.line,
                    width: 1.0,
                    radius: 6.into(),
                },
                ..Default::default()
            }),
        )
        .interaction(iced::mouse::Interaction::Pointer)
        .on_press(Message::Shortcut(Shortcut::QuickSwitcher))
        .into()
    } else {
        space().into()
    };

    let bar = container(content)
        .width(Length::Fill)
        .height(TOP_BAR_HEIGHT)
        .padding(padding::horizontal(WINDOW_BUTTONS_WIDTH / zoom))
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .style(|_| container::Style {
            background: Some(theme.colors.foreground.into()),
            ..Default::default()
        });

    column![
        mouse_area(bar)
            .on_press(Message::DragWindow)
            .on_double_click(Message::ZoomWindow),
        c_horizontal_line(theme, Length::Fill),
    ]
    .into()
}
