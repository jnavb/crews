use crate::attachments::DraftAttachments;
use crate::chat_list::is_followed_channel;
use crate::Message;
use crate::websockets::Presence;
use crate::message_hover::MessageHover;
use crate::api::{Channel, Profile, Team, TeamConversations};
use crate::components::chat_message::MESSAGE_GAP;
use crate::components::horizontal_line::c_horizontal_line;
use crate::posting;
use crate::components::{conversation::c_conversation, message_area::{c_message_area, c_posting_restriction}};
use crate::style;
use crate::types::Emoji;
use crate::components::day_divider::c_day_divider;
use crate::components::new_messages::c_new_messages_below;
use crate::pages::page_chat::{list_item_style, name_font};
use crate::utils::{self, truncate_name};
use crate::widgets::ellipsis::ellipsis;
use iced::alignment::{Horizontal, Vertical};
use crate::completion::CompletionList;
use crate::draft::Draft;
use crate::widgets::click_area::click_area;
use iced::widget::{Column, Id, column, container, row, scrollable, space, text};
use iced::{Element, Length, Padding, border, padding};
use indexmap::IndexMap;
use std::collections::HashMap;

pub fn team<'a>(
    theme: &'a style::Theme,
    team: &mut Team,
    page_channel: &Channel,
    conversations: &Option<&TeamConversations>,
    loading_older: bool,
    reply_options: &HashMap<String, bool>,
    channel_list_options: &'a HashMap<String, bool>,
    search_emojis_input_value: &String,
    emoji_map: &'a IndexMap<String, Emoji>,
    users: &HashMap<String, Profile>,
    user_presences: &HashMap<String, Presence>,
    me: &Profile,
    message_hover: &MessageHover,
    show_more_options: &bool,
    more_menu_message_id: &Option<String>,
    show_message_emoji_picker: &bool,
    subject_input_content: &Option<String>,
    message_area_content: &'a Draft,
    draft_attachments: &'a DraftAttachments,
    send_error: Option<&'a str>,
    editing: bool,
    completion: Option<CompletionList>,
    show_formatting: bool,
    posting_restriction: Option<&'static str>,
    message_area_height: &f32,
    show_message_area_emoji_picker: &bool,
    show_plus_emoji_picker: &bool,
    emoji_picker_message_id: &Option<String>,
    highlighted_message_id: &Option<String>,
    new_messages_below: usize,
    window_size: &(f32, f32),
) -> Element<'a, Message> {
    let content_page = c_channel_body(
        theme,
        page_channel,
        conversations,
        loading_older,
        reply_options,
        search_emojis_input_value,
        emoji_map,
        users,
        user_presences,
        me,
        message_hover,
        show_more_options,
        more_menu_message_id,
        show_message_emoji_picker,
        subject_input_content,
        message_area_content,
        draft_attachments,
        send_error,
        editing,
        completion,
        show_formatting,
        posting_restriction,
        message_area_height,
        show_message_area_emoji_picker,
        show_plus_emoji_picker,
        emoji_picker_message_id,
        highlighted_message_id,
        new_messages_below,
        window_size,
    );

    let team_info = column![
        container(
            text!("{}", truncate_name(team.display_name.clone(), 24)).size(16).font(style::SEMIBOLD)
        )
        .padding(padding::left(14))
        .height(48)
        .align_y(Vertical::Center),
        c_horizontal_line(theme, 230.into())
    ];
    let additionals = column![
        container(column![
            container(text!("Files"))
                .width(190)
                .padding(Padding {
                    top: 4.0,
                    bottom: 4.0,
                    left: 8.0,
                    right: 8.0,
                })
                .style(move |_| {
                    container::Style {
                        background: Some(theme.colors.foreground.into()),
                        border: border::rounded(6),
                        ..Default::default()
                    }
                })
        ])
        .padding(Padding {
            top: 8.0,
            bottom: 14.0,
            left: 10.0,
            right: 0.0,
        }),
        container(c_horizontal_line(theme, 210.into()))
            .width(Length::Fill)
            .align_x(Horizontal::Center),
        container(text("Channels").size(12).font(style::MEDIUM).color(theme.colors.demo_text)).padding(Padding {
            top: 10.0,
            bottom: 2.0,
            right: 0.0,
            left: 8.0
        })
    ]
    .width(200);

    let mut channels_coloumn: Column<Message> = column![additionals].spacing(2).padding(Padding {
        right: 4.0,
        left: 6.0,
        top: 6.0,
        bottom: 6.0,
    });

    team.channels.sort_by_key(|item| item.id != team.id);
    for channel in team.channels.clone() {
        let is_selected = channel.id == page_channel.id;
        let is_hovered = channel_list_options.get(&channel.id).copied().unwrap_or(false);
        // Muted and hidden channels stay grey like in Slack
        let is_unread = !channel.is_message_read.unwrap_or(true) && is_followed_channel(&channel);
        let name_color = if is_unread || is_selected {
            theme.colors.text
        } else {
            theme.colors.demo_text
        };
        channels_coloumn = channels_coloumn.push(
            click_area(
                container(
                    row![
                        text("#").size(15).color(name_color),
                        ellipsis(channel.display_name).color(name_color).font(name_font(is_unread, is_selected)),
                    ]
                    .spacing(8)
                    .align_y(Vertical::Center),
                )
                    .style(move |_| list_item_style(theme, is_selected, is_hovered))
                    .padding(Padding::from([0, 10]))
                    .align_y(Vertical::Center)
                    .height(30)
                    .width(216),
            )
            .on_enter(Message::PrefetchTeam(team.id.clone(), channel.id.clone()))
            .on_exit(Message::StopShowChannelListOptions(channel.id.clone()))
            .on_press(Message::OpenTeam(team.id.clone(), channel.id))
            .interaction(iced::mouse::Interaction::Pointer),
        );
    }

    let team_scrollbar = scrollable(channels_coloumn)
        .direction(style::scrollbar())
        .style(|_, status| theme.scrollable(status));

    let team_info_column = container(column![team_info, team_scrollbar])
        .style(|_| container::Style {
            background: Some(theme.colors.foreground.into()),
            ..Default::default()
        })
        .height(Length::Fill);

    row![team_info_column, content_page].spacing(0).into()
}

// The posts of a channel and the box to write a new one
pub fn c_channel_body<'a>(
    theme: &'a style::Theme,
    page_channel: &Channel,
    conversations: &Option<&TeamConversations>,
    loading_older: bool,
    reply_options: &HashMap<String, bool>,
    search_emojis_input_value: &String,
    emoji_map: &'a IndexMap<String, Emoji>,
    users: &HashMap<String, Profile>,
    user_presences: &HashMap<String, Presence>,
    me: &Profile,
    message_hover: &MessageHover,
    show_more_options: &bool,
    more_menu_message_id: &Option<String>,
    show_message_emoji_picker: &bool,
    subject_input_content: &Option<String>,
    message_area_content: &'a Draft,
    draft_attachments: &'a DraftAttachments,
    send_error: Option<&'a str>,
    editing: bool,
    completion: Option<CompletionList>,
    show_formatting: bool,
    posting_restriction: Option<&'static str>,
    message_area_height: &f32,
    show_message_area_emoji_picker: &bool,
    show_plus_emoji_picker: &bool,
    emoji_picker_message_id: &Option<String>,
    highlighted_message_id: &Option<String>,
    new_messages_below: usize,
    window_size: &(f32, f32),
) -> Column<'a, Message> {
    // Posts are spaced like separate chat messages
    let mut conversation_column = column![].spacing(MESSAGE_GAP).padding(Padding {
        left: 8.0,
        right: 8.0,
        top: 0.0,
        bottom: 0.0,
    });

    let mut is_empty = true;

    // Scrolling here loads the page before. When the threads are too few to scroll, it's a click.
    let has_older = conversations.is_some_and(|conversations| {
        conversations.has_more != Some(false)
            && conversations.continuation_token.as_ref().is_some_and(|token| !token.is_empty())
    });
    if loading_older {
        conversation_column = conversation_column.push(
            container(text("Loading older posts…").size(12).color(theme.colors.demo_text))
                .width(Length::Fill)
                .align_x(Horizontal::Center)
                .padding(padding::vertical(12)),
        );
    } else if has_older {
        conversation_column = conversation_column.push(
            container(
                click_area(text("Load older posts").size(12).color(theme.colors.demo_text))
                    .on_press(Message::LoadOlderOpenChannel)
                    .interaction(iced::mouse::Interaction::Pointer),
            )
            .width(Length::Fill)
            .align_x(Horizontal::Center)
            .padding(padding::vertical(12)),
        );
    }

    if let Some(conversations) = conversations {
        let ordered_conversations: Vec<_> =
            conversations.reply_chains.iter().rev().cloned().collect();

        let today = chrono::Local::now().date_naive();
        let mut previous_day: Option<chrono::NaiveDate> = None;

        for conversation in ordered_conversations {
            // A thread goes under the day of its post, the oldest message of the chain
            let day = conversation
                .messages
                .last()
                .and_then(utils::local_arrival_time)
                .map(|time| time.date_naive());

            let mut show_replies = false;
            if let Some(option) = reply_options.get(&conversation.id) {
                show_replies = option.clone();
            }

            let conversaton_element = c_conversation(
                theme,
                conversation.messages.iter().rev().cloned().collect(),
                page_channel.id.clone(),
                conversation.id,
                show_replies,
                emoji_map,
                search_emojis_input_value,
                users,
                user_presences,
                theme.colors.background,
                me,
                message_hover,
                show_more_options,
                more_menu_message_id,
                show_message_emoji_picker,
                show_plus_emoji_picker,
                emoji_picker_message_id,
                highlighted_message_id,
                window_size,
            );

            // let ordered_conversation: Vec<_> = c;

            if let Some(conversation_element_un) = conversaton_element {
                if day.is_some() && day != previous_day && let Some(day) = day {
                    conversation_column =
                        conversation_column.push(c_day_divider(theme, utils::day_label(day, today)));
                    previous_day = Some(day);
                }
                conversation_column = conversation_column.push(conversation_element_un);
                is_empty = false;
            }
        }
    } else {
        is_empty = false; // For when the data is still being fetched
    }

    let conversation_scrollbar = container(c_new_messages_below(
        theme,
        scrollable(conversation_column)
            .direction(style::scrollbar())
            .style(|_, status| theme.scrollable(status))
            // Measured from the bottom, so older posts loaded above don't move what I'm reading
            .anchor_bottom()
            .on_scroll(Message::OnChannelScroll)
            .id(Id::new("channel_column")),
        new_messages_below,
    ))
    .padding(padding::top(8).right(3))
    .height(Length::Fill);

    let message_area = container(match posting_restriction {
        Some(restriction) => c_posting_restriction(theme, restriction),
        None => c_message_area(
            theme,
            message_area_content,
            draft_attachments,
            send_error,
            editing,
            completion,
            show_formatting,
            subject_input_content,
            posting::channel_placeholder(page_channel),
            crate::Page::Team(None, None),
            message_area_height,
            show_message_area_emoji_picker,
            search_emojis_input_value,
            emoji_map,
            window_size,
        ),
    })
    .padding(Padding {
        left: 12.0,
        right: 12.0,
        top: 0.0,
        bottom: 12.0,
    });

    let content_page = column![
        if !is_empty {
            conversation_scrollbar
        } else {
            container(text!("👀 Nothing posted here yet..."))
                .height(Length::Fill)
                .padding(28)
        },
        space().height(7),
        message_area
    ]
    .spacing(7);

    content_page
}

// A channel opened from the Chats list, next to that list instead of its team's channels
pub fn channel_in_chats<'a>(
    theme: &'a style::Theme,
    chat_list_panel: Element<'a, Message>,
    team: &Team,
    channel: &Channel,
    channel_body: Column<'a, Message>,
) -> Element<'a, Message> {
    let title_row = row![
        text("#").size(19).color(theme.colors.demo_text),
        text(channel.display_name.clone()).size(16).font(style::SEMIBOLD),
        text(team.display_name.clone())
            .size(14)
            .color(theme.colors.demo_text),
        container(
            click_area(text("Open in team").size(14).color(theme.colors.demo_text))
                .on_press(Message::OpenTeam(team.id.clone(), channel.id.clone()))
                .interaction(iced::mouse::Interaction::Pointer),
        )
        .align_right(Length::Fill),
    ]
    .spacing(10)
    .align_y(Vertical::Center)
    .padding(Padding {
        top: 0.0,
        right: 30.0,
        bottom: 0.0,
        left: 16.0,
    });

    let header = column![
        container(title_row)
            .height(48)
            .align_y(Vertical::Center)
            .style(|_| container::Style {
                background: Some(theme.colors.background.into()),
                ..Default::default()
            }),
        c_horizontal_line(theme, Length::Fill),
    ];

    row![chat_list_panel, column![header, channel_body].spacing(7)]
        .spacing(0)
        .into()
}
