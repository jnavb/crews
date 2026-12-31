use crate::widgets::click_area::click_area;
use iced::widget::{column, container, text};
use iced::{Element, padding};
use indexmap::IndexMap;

use crate::Message;
use crate::websockets::Presence;
use crate::message_hover::MessageHover;
use crate::types::Emoji;
use crate::{api, style, utils};
use std::collections::HashMap;

use crate::api::Profile;
use crate::components::day_divider::c_day_divider;
use crate::components::chat_message::{
    CONTENT_INDENT, MESSAGE_GAP, c_chat_message, continues_previous_message,
};

// A channel post and its replies, drawn like chat messages. The replies sit under the post's text.
pub fn c_conversation<'a>(
    theme: &'a style::Theme,
    messages: Vec<api::Message>,
    source_thread_id: String,
    conversation_id: String,
    show_replies: bool,
    emoji_map: &'a IndexMap<String, Emoji>,
    search_emojis_input_value: &String,
    users: &HashMap<String, Profile>,
    user_presences: &HashMap<String, Presence>,
    backdrop: iced::Color, // What the messages are on
    me: &Profile,
    message_hover: &MessageHover,
    show_more_options: &bool,
    more_menu_message_id: &Option<String>,
    show_message_emoji_picker: &bool,
    show_plus_emoji_picker: &bool,
    emoji_picker_message_id: &Option<String>,
    highlighted_message_id: &Option<String>,
    window_size: &(f32, f32),
) -> Option<Element<'a, Message>> {
    let chat_message = |message: api::Message, grouped: bool| {
        c_chat_message(
            theme,
            message,
            grouped,
            &source_thread_id,
            false,
            true,
            message_hover,
            emoji_map,
            users,
            user_presences,
            backdrop,
            me,
            show_more_options,
            more_menu_message_id,
            show_message_emoji_picker,
            show_plus_emoji_picker,
            emoji_picker_message_id,
            highlighted_message_id,
            search_emojis_input_value,
            window_size,
            false,
        )
    };

    let mut message_chain = column![];

    let first_message = messages.get(0).unwrap().clone();
    // Replies from a later day get a divider, like in chats
    let thread_day = utils::local_arrival_time(&first_message).map(|time| time.date_naive());
    message_chain = message_chain.push(chat_message(first_message, false)?);

    if messages.len() > 1 {
        message_chain = message_chain.push(
            container(
                click_area(
                    text(if show_replies {
                        "Hide replies"
                    } else {
                        "Show replies"
                    })
                    .color(theme.colors.text_link)
                    .size(14),
                )
                .interaction(iced::mouse::Interaction::Pointer)
                .on_press(Message::ToggleReplyOptions(conversation_id)),
            )
            .padding(padding::left(CONTENT_INDENT).top(2).bottom(2)),
        );
    }

    if show_replies && messages.len() > 1 {
        let mut replies_column = column![];

        // The last reply actually shown, since some (thread activity) are skipped
        let mut previous_message: Option<api::Message> = None;
        let mut previous_day = thread_day;
        let today = chrono::Local::now().date_naive();

        for message in messages.iter().skip(1).cloned() {
            let day = utils::local_arrival_time(&message).map(|time| time.date_naive());
            let new_day = day.is_some() && day != previous_day;
            let grouped = !new_day
                && previous_message
                    .as_ref()
                    .is_some_and(|previous| continues_previous_message(previous, &message));
            let gap = if grouped || new_day || previous_message.is_none() {
                0.0
            } else {
                MESSAGE_GAP
            };

            if let Some(message_element) = chat_message(message.clone(), grouped) {
                if new_day && let Some(day) = day {
                    replies_column =
                        replies_column.push(c_day_divider(theme, utils::day_label(day, today)));
                    previous_day = Some(day);
                }
                replies_column =
                    replies_column.push(container(message_element).padding(padding::top(gap)));
                previous_message = Some(message);
            }
        }

        message_chain =
            message_chain.push(container(replies_column).padding(padding::left(CONTENT_INDENT)));
    }

    Some(message_chain.into())
}
