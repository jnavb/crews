use crate::completion;
use crate::emoji_usage;
use crate::components::horizontal_line::c_horizontal_line;
use crate::components::toooltip::c_tooltip;
use crate::style::{self, Theme};
use crate::types::Emoji;
use crate::Message;
use crate::widgets::click_area::click_area;
use iced::widget::{Id, column, container, row, scrollable, text, text_input, tooltip};
use iced::{Border, Element, Length, Padding};
use indexmap::IndexMap;
use std::time::Duration;

const PICKER_WIDTH: f32 = 420.0;
// An emoji is 38 wide with 2 padding around, and the scrollbar takes 4 off the width
const EMOJI_CELL: f32 = 42.0;
const EMOJIS_PER_ROW: usize = ((PICKER_WIDTH - 4.0) / EMOJI_CELL) as usize;
const SECTION_TITLE_HEIGHT: f32 = 24.0;
// Two rows of the emoji you use most
const RECENT_COUNT: usize = 2 * EMOJIS_PER_ROW;

// Teams has several emoji for some glyphs, such as "laughdog", all drawn as the same one here. The
// picker offers the first of them, or the one listed here, as that's what others see in Teams.
const PLAIN: [&str; 13] = [
    "smile",
    "expressionless",
    "unamused",
    "relieved",
    "party",
    "smilerobot",
    "smilecat",
    "heart",
    "oldwoman",
    "smiledog",
    "koala",
    "soccerball",
    "recycle",
];

// Each glyph once
fn distinct(emoji_map: &IndexMap<String, Emoji>) -> IndexMap<&str, (&str, &Emoji)> {
    let mut shown = IndexMap::with_capacity(emoji_map.len());
    for (id, emoji) in emoji_map {
        let glyph = emoji.unicode.trim_end_matches('\u{FE0F}');
        if !shown.contains_key(glyph) || PLAIN.contains(&id.as_str()) {
            shown.insert(glyph, (id.as_str(), emoji));
        }
    }
    shown
}

// Hovering shows the :code: that typing in the draft completes to
fn emoji_button<'a, F>(
    theme: &'a Theme,
    emoji_id: &'a str,
    emoji: &'a Emoji,
    on_pick: &F,
) -> Element<'a, Message>
where
    F: Fn(String, String) -> Message + 'a,
{
    tooltip(
        click_area(
            container(
                container(text(emoji.unicode.clone()).font(style::EMOJI_FONT).size(34))
                    .width(38)
                    .height(38),
            )
            .padding(2),
        )
        .interaction(iced::mouse::Interaction::Pointer)
        .on_press(on_pick(emoji_id.to_string(), emoji.unicode.clone())),
        c_tooltip(theme, format!(":{}:", completion::emoji_name(emoji_id))),
        tooltip::Position::Top,
    )
    .delay(Duration::from_millis(400))
    .into()
}

pub fn c_emoji_picker<'a, F>(
    theme: &'a Theme,
    search_emojis_input_value: &String,
    emoji_map: &'a IndexMap<String, Emoji>,
    on_pick: F,
) -> Element<'a, Message>
where
    F: Fn(String, String) -> Message + 'a,
{
    let emojis = distinct(emoji_map);
    let mut jumps: Vec<(&str, f32)> = Vec::new();
    let emoji_scrollable = container(
        scrollable(if search_emojis_input_value == "" {
            let mut sections: Vec<(&str, &str, Vec<Element<'a, Message>>)> = vec![
                ("Recent", "clock.svg", Vec::new()),
                ("Smileys & Emotion", "smile.svg", Vec::new()),
                ("People & Body", "user-round.svg", Vec::new()),
                ("Animals & Nature", "leaf.svg", Vec::new()),
                ("Food & Drink", "pizza.svg", Vec::new()),
                ("Activities", "gamepad-2.svg", Vec::new()),
                ("Travel & Places", "bike.svg", Vec::new()),
                ("Objects", "lamp.svg", Vec::new()),
                ("Symbols", "heart.svg", Vec::new()),
            ];

            for unicode in emoji_usage::top(RECENT_COUNT) {
                if let Some((emoji_id, emoji)) = emojis.get(unicode.trim_end_matches('\u{FE0F}')) {
                    sections[0].2.push(emoji_button(theme, emoji_id, emoji, &on_pick));
                }
            }

            for (emoji_id, emoji) in emojis.values() {
                let section = match emoji.category.as_str() {
                    "Smileys & Emotion" => 1,
                    "People & Body" => 2,
                    "Animals & Nature" => 3,
                    "Food & Drink" => 4,
                    "Travel & Places" => 6,
                    "Objects" => 7,
                    "Symbols" => 8,
                    _ => 5,
                };
                sections[section].2.push(emoji_button(theme, emoji_id, emoji, &on_pick));
            }

            // Where each section starts, from the layout, so the icons jump right whatever is above
            let mut column = column![];
            let mut y = 0.0;
            for (title, icon, emojis) in sections {
                jumps.push((icon, y));
                // No recent emoji yet: no title either, the clock goes to the top like the smiley
                if emojis.is_empty() {
                    continue;
                }
                y += SECTION_TITLE_HEIGHT + emojis.len().div_ceil(EMOJIS_PER_ROW) as f32 * EMOJI_CELL;
                column = column
                    .push(container(text(title)).height(SECTION_TITLE_HEIGHT))
                    .push(row(emojis).wrap());
            }
            column
        } else {
            let mut emoji_row = row![];

            for (emoji_id, emoji) in emojis.values() {
                if emoji.keywords.iter().any(|s| {
                    s.to_lowercase()
                        .contains(search_emojis_input_value.to_lowercase().as_str())
                }) {
                    emoji_row = emoji_row.push(emoji_button(theme, emoji_id, emoji, &on_pick));
                }
            }
            column![emoji_row.wrap()]
        })
        .height(400)
        .direction(scrollable::Direction::Vertical(
            scrollable::Scrollbar::new()
                .width(4)
                .spacing(0)
                .scroller_width(4),
        ))
        .width(PICKER_WIDTH)
        .id(Id::new("emoji_column"))
        .style(|_, _| theme.stylesheet.scrollable),
    )
    .padding(5);

    let categories = container(
        column(jumps.into_iter().map(|(icon, y)| {
            click_area(style::icon(theme, icon).width(24).height(24))
                .interaction(iced::mouse::Interaction::Pointer)
                .on_press(Message::EmojiPickerScrollTo(y))
                .into()
        }))
        .height(Length::Fill)
        .spacing(8),
    )
    .padding(Padding {
        top: 5.0,
        right: 9.0,
        left: 9.0,
        bottom: 6.0,
    })
    .style(|_| container::Style {
        background: Some(theme.colors.background.into()),

        ..Default::default()
    });

    let top_part = container(
        text_input("Find your emoji...", search_emojis_input_value)
            .id(Id::new("search_emojis_input"))
            .padding(8)
            .on_input(Message::SearchEmojisContentChanged)
            .style(|_, _| text_input::Style {
                background: theme.colors.background.into(),
                border: Border {
                    color: theme.colors.line,
                    width: 1.0,
                    radius: 6.into(),
                },
                icon: theme.colors.not_set,
                placeholder: theme.colors.demo_text,
                value: theme.colors.text,
                selection: theme.colors.text_selection,
            }),
    )
    .padding(12);

    click_area(
        container(column![
            top_part,
            c_horizontal_line(theme, Length::Fill),
            row![categories, emoji_scrollable]
        ])
        .width(440)
        .height(400)
        .padding(2)
        .style(|_| container::Style {
            background: Some(theme.colors.foreground_alt.into()),
            border: Border {
                color: theme.colors.line,
                width: 1.0,
                radius: 8.0.into(),
            },
            ..Default::default()
        }),
    )
    .on_enter(Message::EnterEmojiPicker)
    .on_exit(Message::ExitEmojiPicker)
    .interaction(iced::mouse::Interaction::Idle)
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn each_glyph_once_as_the_plain_emoji() {
        let emoji_map: IndexMap<String, Emoji> =
            serde_json::from_str(include_str!("../../resources/emojis.json")).unwrap();
        let glyph = |emoji: &Emoji| emoji.unicode.replace('\u{FE0F}', "");
        let shown = distinct(&emoji_map);

        let glyphs: HashSet<String> = shown.values().map(|(_, emoji)| glyph(emoji)).collect();
        assert_eq!(glyphs.len(), shown.len());
        assert_eq!(glyphs, emoji_map.values().map(glyph).collect());

        let ids: HashSet<&str> = shown.values().map(|(id, _)| *id).collect();
        for id in PLAIN.iter().chain(&["like", "handsinair", "clap", "sad", "cool"]) {
            assert!(ids.contains(id), "{id}");
        }
    }
}
