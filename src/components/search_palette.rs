use std::collections::HashMap;

use crate::api::{Chat, Profile, Team};
use crate::components::quick_switcher::{c_palette, c_palette_row};
use crate::search::{self, ChipKind, SearchState, Suggestion};
use crate::widgets::click_area::click_area;
use crate::{Message, style, style::Theme};
use iced::{
    Alignment, Border, Color, Element, Font, Length, Padding,
    widget::{column, container, rich_text, row, span, text, text_input},
};

const BOLD: Font = style::SEMIBOLD;

pub fn c_search_palette<'a>(
    theme: &'a Theme,
    state: &SearchState,
    // Listed instead of the hits while "in:" or "from:" is typed
    suggestions: Option<(ChipKind, Vec<Suggestion>)>,
    chats: &[Chat],
    teams: &[Team],
    me: &Profile,
    users: &HashMap<String, Profile>,
) -> Element<'a, Message> {
    // The chips sit in a row of their own, so adding or removing one keeps the input where it is
    // in the widget tree and with it its focus
    let mut chips = row![].spacing(6).align_y(Alignment::Center);
    for chip in &state.chips {
        chips = chips.push(
            container(text(chip.label()).size(13).color(theme.colors.text))
                .padding(Padding {
                    top: 2.0,
                    right: 7.0,
                    bottom: 2.0,
                    left: 7.0,
                })
                .style(|_| container::Style {
                    background: Some(theme.colors.foreground.into()),
                    border: Border {
                        color: theme.colors.text_link,
                        width: 1.0,
                        radius: 4.into(),
                    },
                    ..Default::default()
                }),
        );
    }
    let placeholder = if state.chips.is_empty() {
        "Search messages..."
    } else {
        "Search here..."
    };
    let input_row = row![
        chips,
        text_input(placeholder, &state.text)
            .on_input(Message::SearchInput)
            .on_submit(Message::SearchSubmit)
            .padding(Padding {
                top: 10.0,
                right: 4.0,
                bottom: 10.0,
                left: if state.chips.is_empty() { 4.0 } else { 0.0 },
            })
            .id("search_input")
            // The box around the chips and the input carries the input's look
            .style(|_, _| text_input::Style {
                background: Color::TRANSPARENT.into(),
                border: Border::default(),
                ..theme.stylesheet.input
            }),
    ]
    .spacing(6)
    .align_y(Alignment::Center);
    let input = container(input_row)
        .padding(Padding {
            top: 0.0,
            right: 6.0,
            bottom: 0.0,
            left: 6.0,
        })
        .width(Length::Fill)
        .style(|_| container::Style {
            background: Some(theme.stylesheet.input.background),
            border: theme.stylesheet.input.border,
            ..Default::default()
        });

    let mut list = column![].spacing(2).padding(Padding {
        left: 8.0,
        right: 6.0,
        top: 4.0,
        bottom: 6.0,
    });

    let hint;
    if let Some((kind, suggestions)) = suggestions {
        hint = "↑↓ navigate · ↵ add filter · esc close".to_string();
        if suggestions.is_empty() {
            list = list.push(c_note(
                theme,
                match kind {
                    ChipKind::In => "No chat or channel matches",
                    ChipKind::From => "Type a name",
                },
            ));
        }
        for (index, suggestion) in suggestions.into_iter().enumerate() {
            list = list.push(
                click_area(c_palette_row(
                    theme,
                    row![
                        container(text(suggestion.chip.label())).width(Length::Fill),
                        text(suggestion.detail).size(13).color(theme.colors.demo_text),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                    index == state.selected,
                ))
                .interaction(iced::mouse::Interaction::Pointer)
                .on_move_in(Message::SearchHover(index))
                .on_press(Message::SearchOpen(index)),
            );
        }
    } else {
        let remove = if state.chips.is_empty() {
            ""
        } else {
            " · ⌫ remove filter"
        };
        hint = if state.loading {
            "Searching…".to_string()
        } else if let Some(error) = &state.error {
            format!("Search failed: {error}")
        } else if state.kql.is_some() {
            let count = if state.total == 1 {
                "1 result".to_string()
            } else {
                format!("{} results", state.total)
            };
            format!("{count} · ↑↓ navigate · ↵ open{remove} · esc close")
        } else {
            format!("in: and from: filter · after:2026-10-01 · has:file{remove} · esc close")
        };

        if state.kql.is_some() && state.hits.is_empty() && !state.loading {
            let scope = state
                .chips
                .iter()
                .find_map(|chip| match chip {
                    search::Chip::In { label, .. } => Some(format!(" in {label} · ⌫ to search everywhere")),
                    _ => None,
                })
                .unwrap_or_default();
            list = list.push(c_note(theme, &format!("No results{scope}")));
        }

        // Within one conversation every hit has the same place: the sender leads instead
        let scope = state.chips.iter().find_map(|chip| match chip {
            search::Chip::In { label, .. } => Some(label.clone()),
            _ => None,
        });
        if state.kql.is_none() && state.text.trim().is_empty() {
            if let Some(scope) = &scope {
                list = list.push(c_note(theme, &format!("Type to search in {scope}")));
            }
        }

        let terms = search::highlight_terms(&state.text);
        let today = chrono::Local::now().date_naive();
        for (index, (hit, snippet)) in state.hits.iter().zip(&state.snippets).enumerate() {
            let snippet = search::highlight(snippet, &terms)
                .into_iter()
                .map(|(run, matched)| {
                    let run = span::<(), Font>(run);
                    if matched {
                        run.font(BOLD).color(theme.colors.text)
                    } else {
                        run.color(theme.colors.demo_text)
                    }
                })
                .collect::<Vec<_>>();

            let sender = search::sender(hit, me);
            let when = search::when(hit, today);
            let (title, mut detail) = if scope.is_some() {
                (sender, when)
            } else {
                (search::place(hit, chats, me, users), format!("{sender} · {when}"))
            };
            // Crews doesn't list its chat or channel, Enter opens it in Teams
            if search::target(hit, chats, teams).is_none() {
                detail.push_str(" · ↗ Teams");
            }

            list = list.push(
                click_area(c_palette_row(
                    theme,
                    column![
                        // A long channel and team wraps, the sender and time stay on one line
                        row![
                            container(text(title).font(BOLD)).width(Length::Fill),
                            text(detail)
                                .size(12)
                                .color(theme.colors.demo_text)
                                .wrapping(text::Wrapping::None),
                        ]
                        .spacing(8)
                        .align_y(Alignment::Start),
                        rich_text(snippet).size(13),
                    ]
                    .spacing(3),
                    index == state.selected,
                ))
                .interaction(iced::mouse::Interaction::Pointer)
                .on_move_in(Message::SearchHover(index))
                .on_press(Message::SearchOpen(index)),
            );
        }
    }

    c_palette(
        theme,
        input.into(),
        list.into(),
        "search_list",
        Some(Message::SearchScrolled),
        hint,
    )
}

fn c_note<'a>(theme: &'a Theme, note: &str) -> Element<'a, Message> {
    container(text(note.to_string()).color(theme.colors.demo_text))
        .padding(Padding {
            top: 9.0,
            right: 6.0,
            bottom: 9.0,
            left: 6.0,
        })
        .into()
}
