use crate::Message;
use crate::api::{Emotion, Profile};
use crate::components::emoji_picker::c_emoji_picker;
use crate::components::more_options::c_more_options;
use crate::components::toooltip::c_tooltip;
use crate::style;
use crate::types::Emoji;
use crate::utils;
use crate::widgets::anchored_overlay::anchored_overlay;
use crate::widgets::click_area::click_area;
use iced::widget::{container, row, space, text, tooltip};
use iced::{Alignment, Element, Padding, border, padding};
use indexmap::IndexMap;

// One click away, by their Teams names
const QUICK_REACTIONS: [(&str, &str); 4] =
    [("like", "Like"), ("heart", "Heart"), ("laugh", "Laugh"), ("surprised", "Surprised")];

// My reaction with this emoji, in any skin tone
fn my_reaction<'a>(message: &'a crate::api::Message, key: &str, me: &Profile) -> Option<&'a Emotion> {
    let mri = format!("8:orgid:{}", me.id);
    message.properties.as_ref()?.emotions.as_ref()?.iter().find(|reaction| {
        utils::strip_skin_tone_key(&reaction.key) == key && reaction.users.iter().any(|user| user.mri == mri)
    })
}

// Floating bar (quick reactions, react, edit, reply, more) drawn over the top right of a hovered message
pub fn c_message_actions<'a>(
    theme: &'a style::Theme,
    message: &crate::api::Message,
    // The chat or channel the message lives in
    thread_id: &str,
    // Channels can't reply inside a thread yet
    can_reply: bool,
    me: &Profile,
    emoji_map: &'a IndexMap<String, Emoji>,
    search_emojis_input_value: &String,
    show_message_emoji_picker: bool,
    show_more_options: bool,
    window_size: &(f32, f32),
) -> Element<'a, Message> {
    let message_id = message.id.clone().unwrap();
    let thread_id = thread_id.to_string();

    let mut actions_row = row![].align_y(Alignment::Center);

    for (key, label) in QUICK_REACTIONS {
        let Some(emoji) = emoji_map.get(key) else {
            continue;
        };
        // A second click takes it back
        let mine = my_reaction(message, key, me);
        let pressed = match mine {
            Some(reaction) => Message::EmotionClicked(message_id.clone(), reaction.clone()),
            None => Message::EmojiPickerReaction(
                key.to_string(),
                emoji.unicode.clone(),
                message_id.clone(),
                thread_id.clone(),
            ),
        };
        let mine = mine.is_some();
        actions_row = actions_row.push(
            tooltip(
                click_area(
                    container(text(emoji.unicode.clone()).font(style::EMOJI_FONT).size(17))
                        .padding([0, 4])
                        .style(move |_| container::Style {
                            background: mine.then(|| theme.colors.foreground_button_nobg_selected.into()),
                            border: border::rounded(4),
                            ..Default::default()
                        }),
                )
                .on_press(pressed),
                c_tooltip(theme, label),
                tooltip::Position::Top,
            )
            .gap(3),
        );
    }
    actions_row = actions_row.push(space().width(6));

    actions_row = actions_row.push({
        let content = tooltip(
            click_area(
                style::icon(theme, "smile-plus.svg")
                    .width(21)
                    .height(21),
            )
            .on_press(Message::ToggleMessageEmojiPicker(message_id.clone())),
            c_tooltip(theme, "React"),
            tooltip::Position::Top,
        )
        .gap(3);
        if show_message_emoji_picker {
            let message_id = message_id.clone();
            let thread_id = thread_id.clone();
            container(anchored_overlay(
                content,
                c_emoji_picker(
                    theme,
                    search_emojis_input_value,
                    emoji_map,
                    move |emoji_id, emoji_unicode| {
                        Message::EmojiPickerReaction(
                            emoji_id,
                            emoji_unicode,
                            message_id.clone(),
                            thread_id.clone(),
                        )
                    },
                ),
                crate::widgets::anchored_overlay::Position::Left,
                (5.0, 0.0),
                true,
                *window_size,
            ))
        } else {
            container(content)
        }
    });

    actions_row = actions_row.push(space().width(6));

    if message.from.clone().unwrap_or("none".to_string()) == format!("8:orgid:{}", me.id) {
        actions_row = actions_row.push(
            tooltip(
                click_area(
                    style::icon(theme, "pencil.svg")
                        .width(17)
                        .height(17),
                )
                .on_press(Message::EditMessage(message_id.clone())),
                c_tooltip(theme, "Edit"),
                tooltip::Position::Top,
            )
            .gap(3),
        );
        actions_row = actions_row.push(space().width(6));
    }

    if can_reply {
        actions_row = actions_row.push(
            tooltip(
                click_area(
                    style::icon(theme, "quote.svg")
                        .width(21)
                        .height(21),
                )
                .on_press(Message::Reply(crate::draft::DraftReply::of(&message))),
                c_tooltip(theme, "Reply with quote"),
                tooltip::Position::Top,
            )
            .gap(3),
        );
        actions_row = actions_row.push(space().width(6));
    }

    actions_row = actions_row.push({
        let content = tooltip(
            click_area(
                style::icon(theme, "ellipsis.svg")
                    .width(21)
                    .height(21),
            )
            .on_press(Message::ToggleShowMoreOptions(message_id.clone())),
            c_tooltip(theme, "More"),
            tooltip::Position::Top,
        )
        .gap(3);

        if show_more_options {
            container(anchored_overlay(
                content,
                c_more_options(theme, message.clone(), &thread_id, can_reply, me),
                crate::widgets::anchored_overlay::Position::Left,
                (2.0, 0.0),
                true,
                *window_size,
            ))
        } else {
            container(content)
        }
    });

    container(
        container(
            container(actions_row)
                .padding(Padding {
                    top: 3.0,
                    right: 6.0,
                    bottom: 3.0,
                    left: 6.0,
                })
                .style(|_| container::Style {
                    background: Some(theme.colors.foreground_surface.into()),
                    border: border::rounded(4),
                    ..Default::default()
                }),
        )
        .padding(padding::right(10))
        .align_y(Alignment::Center),
    )
    .align_right(iced::Length::Fill)
    .into()
}
