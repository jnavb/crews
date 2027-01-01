use iced::widget::{column, container, mouse_area, row, space, text, tooltip};
use iced::{Alignment, Border, Element, Length, padding};

use crate::components::horizontal_line::c_horizontal_line;
use crate::components::toooltip::c_tooltip_shortcut;
use crate::shortcuts::Shortcut;
use crate::widgets::click_area::click_area;
use crate::{Message, style, style::Theme};

pub const TOP_BAR_HEIGHT: f32 = 40.0;
pub const SEARCH_WIDTH: f32 = 480.0;
// The macOS window buttons are drawn on top of the bar's left side, the right side gets the same
// room so the search stays centered in the window. macOS doesn't zoom them, so the room shrinks as
// the app zooms in.
const WINDOW_BUTTONS_WIDTH: f32 = 78.0;
const HISTORY_BUTTON_SIZE: f32 = 24.0;
// Both buttons and the gap to the search
const HISTORY_WIDTH: f32 = 2.0 * HISTORY_BUTTON_SIZE + 8.0;

fn history_button<'a>(theme: &'a Theme, back: bool, enabled: bool) -> Element<'a, Message> {
    let (icon, name, keys, shortcut) = if back {
        ("chevron-left.svg", "Back", "⌘[", Shortcut::Back)
    } else {
        ("chevron-right.svg", "Forward", "⌘]", Shortcut::Forward)
    };
    let icon = container(
        style::icon(theme, icon).width(16).height(16).opacity(if enabled { 0.8_f32 } else { 0.25 }),
    )
    .center(HISTORY_BUTTON_SIZE);
    if !enabled {
        return icon.into();
    }

    tooltip(
        click_area(icon)
            .interaction(iced::mouse::Interaction::Pointer)
            .on_press(Message::Shortcut(shortcut)),
        c_tooltip_shortcut(theme, name, keys),
        tooltip::Position::Bottom,
    )
    .into()
}

// Replaces the hidden macOS title bar: dragging its empty parts moves the window and double
// clicking zooms it, like a native title bar. history is whether back and forward lead anywhere,
// None leaves them and the search out.
pub fn c_top_bar<'a>(theme: &'a Theme, history: Option<(bool, bool)>, zoom: f32) -> Element<'a, Message> {
    let content: Element<'a, Message> = if let Some((can_go_back, can_go_forward)) = history {
        let search = click_area(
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
            .width(Length::Fill)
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
        .on_press(Message::Shortcut(Shortcut::QuickSwitcher));

        // The same room on the right keeps the search centered
        container(
            row![
                history_button(theme, true, can_go_back),
                history_button(theme, false, can_go_forward),
                space().width(HISTORY_WIDTH - 2.0 * HISTORY_BUTTON_SIZE),
                search,
                space().width(HISTORY_WIDTH),
            ]
            .align_y(Alignment::Center),
        )
        .max_width(SEARCH_WIDTH + 2.0 * HISTORY_WIDTH)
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
