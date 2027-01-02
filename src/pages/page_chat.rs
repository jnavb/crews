use crate::attachments::DraftAttachments;
use std::collections::HashMap;
use std::str::FromStr;

use crate::Message;
use crate::message_hover::MessageHover;
use crate::api::{self, Channel, Chat, Profile, Team};
use crate::posting;
use crate::self_chat;
use crate::rename::{self, Renaming};
use crate::chat_list::{ChatList, ChatListEntry, chat_list, is_unread_channel};
use crate::components::day_divider::c_day_divider;
use crate::components::new_messages::c_new_messages_below;
use crate::components::horizontal_line::c_horizontal_line;
use crate::components::picture_and_status::{c_picture_and_status, c_presence_dot};
use crate::components::toooltip::{c_tooltip, c_tooltip_shortcut, tooltip};
use crate::chat_window;
use crate::read_receipts::{self, ReadUpTo};
use crate::components::chat_message::{MESSAGE_GAP, continues_previous_message};
use crate::components::{
    cached_image::{c_cached_image, c_person_picture}, chat_message::c_chat_message, message_area::{c_message_area, c_posting_restriction},
};
use crate::types::Emoji;
use crate::utils::{self, truncate_name};
use crate::websockets::Presence;
use crate::{ChatBody, style};

use iced::alignment::Vertical;
use iced::task::Handle;
use crate::completion::CompletionList;
use crate::draft::Draft;
use crate::widgets::click_area::click_area;
use crate::widgets::ellipsis::ellipsis;
use crate::widgets::resize_handle::resize_handle;
use iced::widget::{Id, column, container, hover, row, space, text_input};
use iced::widget::{scrollable, text};
use iced::{Alignment, Color, Element, Font, Length, Padding, border, padding};
use indexmap::IndexMap;

// Gap between messages that start a new header and a group's follow-up messages
// The other person's presence in a one on one chat (yours in a chat with yourself)
fn other_member_presence<'p>(
    chat: &Chat,
    me: &Profile,
    user_presences: &'p HashMap<String, Presence>,
) -> Option<&'p Presence> {
    let my_mri = format!("8:orgid:{}", me.id);

    chat.members
        .iter()
        .find(|member| member.mri != my_mri)
        .or_else(|| chat.members.iter().find(|member| member.mri == my_mri))
        .and_then(|member| user_presences.get(&member.mri))
}

pub fn get_chat_title(chat: &Chat, user_id: &String, users: &HashMap<String, Profile>) -> String {
    if let Some(chat_title) = &chat.title {
        chat_title.clone()
    } else if self_chat::is_self_chat(chat) {
        self_chat::title(users.get(user_id).and_then(|me| me.display_name.as_deref()))
    } else {
        // Filter out the current user
        let other_members: Vec<_> = chat
            .members
            .iter()
            .filter_map(|member| {
                let member_id = member.mri.replace("8:orgid:", "");
                if &member_id != user_id {
                    Some(member_id)
                } else {
                    None
                }
            })
            .collect();

        if other_members.len() == 1 {
            // One-on-one chat
            let member_id = &other_members[0];
            users
                .get(member_id)
                .and_then(|profile| profile.display_name.clone())
                .unwrap_or_else(|| "Unknown User".to_string())
        } else {
            // Group chat
            let mut names: Vec<_> = other_members
                .iter()
                .filter_map(|member_id| users.get(member_id)?.display_name.clone())
                .collect();
            // Another organization may not share everyone's name
            match other_members.len() - names.len() {
                0 => {}
                _ if names.is_empty() => names.push("Unknown User".to_string()),
                unknown => names.push(format!("+{unknown}")),
            }

            names.join(", ")
        }
    }
}

fn get_chat_picture<'a>(
    chat: &'a Chat,
    user_id: &'a String,
    users: &'a HashMap<String, Profile>,
) -> Element<'a, Message> {
    if let Some(chat_picture) = &chat.picture {
        let url = chat_picture.strip_prefix("URL@").unwrap_or(chat_picture);
        let identifier = url.replace("https:", "").replace("/", "").replace(":", "");

        c_cached_image(
            identifier.clone(),
            Message::AuthorizeImage(url.to_string(), identifier),
            style::PICTURE_SIZE,
            style::PICTURE_SIZE,
            4.0,
        )
    } else {
        let member_profiles: Vec<_> = chat
            .members
            .iter()
            .filter_map(|member| {
                let member_id = member.mri.strip_prefix("8:orgid:").unwrap_or(&member.mri);
                // Mine only in the chat with myself
                if member_id != user_id || self_chat::is_self_chat(chat) {
                    users
                        .get(member_id)
                        .and_then(|profile| profile.display_name.clone())
                        .map(|name| (member.mri.clone(), name))
                } else {
                    None
                }
            })
            .collect();

        let identifier = member_profiles
            .iter()
            .take(3)
            .map(|(mri, _)| mri)
            .cloned()
            .collect::<Vec<_>>()
            .join("-")
            .replace(":", "");

        // The person I chat with, not a group's members side by side
        if member_profiles.len() == 1 {
            c_person_picture(
                identifier.clone(),
                Message::FetchMergedProfilePicture(identifier, member_profiles),
                style::PICTURE_SIZE,
            )
        } else if identifier != "" {
            c_cached_image(
                identifier.clone(),
                Message::FetchMergedProfilePicture(identifier, member_profiles),
                style::PICTURE_SIZE,
                style::PICTURE_SIZE,
                4.0,
            )
        } else {
            container(container(space()))
                .style(|_| container::Style {
                    background: Some(
                        Color::from_str("#b8b4b4")
                            .expect("Background color is invalid.")
                            .into(),
                    ),

                    ..Default::default()
                })
                .width(style::PICTURE_SIZE)
                .height(style::PICTURE_SIZE)
                .into()
        }
    }
}

// The rounded box with the number of other members that Slack shows for group DMs. Quiet unless the
// chat is unread, so it isn't taken for a number of messages.
fn c_member_count<'a>(theme: &'a style::Theme, count: usize, is_unread: bool) -> Element<'a, Message> {
    let (color, number_color) = if is_unread {
        (theme.colors.text, theme.colors.foreground)
    } else {
        (theme.shades.badge, theme.shades.badge_text)
    };
    container(
        text(count.to_string())
            .size(11)
            .color(number_color)
            .font(style::SEMIBOLD),
    )
    .center(16)
    .style(move |_| container::Style {
        background: Some(color.into()),
        border: border::rounded(4),
        ..Default::default()
    })
    .into()
}

// Small grey heading above a part of the chat list, like "Channels" in the team list
fn c_section_heading<'a>(theme: &'a style::Theme, heading: &'a str) -> Element<'a, Message> {
    container(text(heading).size(12).font(style::MEDIUM).color(theme.colors.demo_text))
        .padding(Padding {
            top: 10.0,
            bottom: 4.0,
            right: 0.0,
            left: 8.0,
        })
        .into()
}

pub fn list_item_style(
    theme: &style::Theme,
    is_selected: bool,
    is_hovered: bool,
) -> container::Style {
    let background = if is_selected {
        theme.shades.row_selected
    } else if is_hovered {
        theme.shades.row_hovered
    } else {
        theme.colors.foreground
    };

    container::Style {
        background: Some(background.into()),
        border: border::rounded(6),
        ..Default::default()
    }
}

pub fn name_font(is_unread: bool, is_selected: bool) -> Font {
    if is_unread {
        style::SEMIBOLD
    } else if is_selected {
        style::MEDIUM
    } else {
        style::FONT
    }
}

// Default, narrowest and widest chat list, dragged by its right edge
pub const CHAT_LIST_WIDTH: f32 = 230.0;
pub const CHAT_LIST_MIN_WIDTH: f32 = 180.0;
pub const CHAT_LIST_MAX_WIDTH: f32 = 480.0;

// The buttons at the end of the chat's header
const HEADER_BUTTON: (f32, f32) = (30.0, 30.0);

fn c_chat_row<'a>(
    theme: &'a style::Theme,
    chat: &'a Chat,
    chat_title: String,
    is_selected: bool,
    users_typing: &HashMap<String, HashMap<String, Handle>>,
    chat_list_options: &'a HashMap<String, bool>,
    user_presences: &'a HashMap<String, Presence>,
    me: &'a Profile,
) -> Element<'a, Message> {
    let is_unread = !chat.is_read.unwrap_or(true);
    let name_color = if is_unread || is_selected {
        theme.colors.text
    } else {
        theme.colors.demo_text
    };

    // Slack style: a status dot for DMs, a # for named chats and a member count for group DMs
    let icon: Element<'a, Message> = if chat.is_one_on_one.unwrap_or(false) {
        c_presence_dot(theme, other_member_presence(chat, me, user_presences))
    } else if chat.title.is_some() {
        text("#").size(15).color(name_color).into()
    } else {
        c_member_count(theme, chat.members.len().saturating_sub(1), is_unread)
    };

    let mut chat_items = row![
        container(icon).center_x(20),
        ellipsis(chat_title).color(name_color).font(name_font(is_unread, is_selected)),
    ]
    .spacing(8)
    .padding(Padding { right: 10.0, ..padding::left(8) })
    .align_y(Alignment::Center);

    if users_typing.get(&chat.id).map_or(false, |u| !u.is_empty()) {
        chat_items = chat_items.push(text("typing...").size(13).color(theme.colors.demo_text));
    } else if chat.chat_type.clone().unwrap_or("any".to_string()) == "draft" {
        chat_items = chat_items.push(text("Draft").size(13).color(theme.colors.demo_text));
    }

    let is_hovered = chat_list_options.get(&chat.id).copied().unwrap_or(false);

    click_area(
        container(chat_items)
            .style(move |_| list_item_style(theme, is_selected, is_hovered))
            .center_y(30)
            .width(Length::Fill),
    )
    .on_enter(Message::PrefetchChat(chat.id.clone()))
    .on_exit(Message::StopShowChatListOptions(chat.id.clone()))
    .on_press(Message::OpenChat(chat.id.clone()))
    .interaction(iced::mouse::Interaction::Pointer)
    .into()
}

// A team channel with unread posts, with its team's name since it isn't under the team here
fn c_channel_row<'a>(
    theme: &'a style::Theme,
    team: &'a Team,
    channel: &'a Channel,
    is_selected: bool,
    channel_list_options: &'a HashMap<String, bool>,
) -> Element<'a, Message> {
    let is_unread = is_unread_channel(channel);
    let name_color = if is_unread || is_selected {
        theme.colors.text
    } else {
        theme.colors.demo_text
    };
    let is_hovered = channel_list_options.get(&channel.id).copied().unwrap_or(false);

    click_area(
        container(
            row![
                container(text("#").size(15).color(name_color)).center_x(20),
                ellipsis(channel.display_name.as_str()).color(name_color).font(name_font(is_unread, is_selected)),
                text(truncate_name(team.display_name.clone(), 10))
                    .size(12)
                    .color(theme.colors.demo_text)
                    .wrapping(text::Wrapping::None),
            ]
            .spacing(8)
            .padding(Padding { right: 10.0, ..padding::left(8) })
            .align_y(Alignment::Center),
        )
        .style(move |_| list_item_style(theme, is_selected, is_hovered))
        .center_y(30)
        .width(Length::Fill),
    )
    .on_enter(Message::PrefetchTeam(team.id.clone(), channel.id.clone()))
    .on_exit(Message::StopShowChannelListOptions(channel.id.clone()))
    .on_press(Message::OpenChannelInChats(team.id.clone(), channel.id.clone()))
    .interaction(iced::mouse::Interaction::Pointer)
    .into()
}

// The list next to the Chats page: unread chats and team channels first, then the other chats
pub fn c_chat_list_panel<'a>(
    theme: &'a style::Theme,
    list: ChatList<'a>,
    selected_id: Option<&str>,
    users_typing: &HashMap<String, HashMap<String, Handle>>,
    chat_list_options: &'a HashMap<String, bool>,
    channel_list_options: &'a HashMap<String, bool>,
    users: &'a HashMap<String, Profile>,
    user_presences: &'a HashMap<String, Presence>,
    me: &'a Profile,
    search_chats_input_value: &str,
    width: f32,
) -> Element<'a, Message> {
    let mut chats_column = column![].spacing(2).padding(Padding {
        right: 4.0,
        left: 6.0,
        top: 6.0,
        bottom: 6.0,
    });

    let search = search_chats_input_value.to_lowercase();
    let has_unread = !list.unread.is_empty();

    for (section, heading) in [(list.unread, "Unread"), (list.read, "Recent")] {
        if has_unread && !section.is_empty() {
            chats_column = chats_column.push(c_section_heading(theme, heading));
        }

        for entry in section {
            let is_selected = selected_id == Some(entry.id());

            let row = match entry {
                ChatListEntry::Chat(chat) => {
                    let chat_title = get_chat_title(chat, &me.id, users);
                    if !chat_title.to_lowercase().starts_with(&search) {
                        continue;
                    }
                    c_chat_row(
                        theme,
                        chat,
                        chat_title,
                        is_selected,
                        users_typing,
                        chat_list_options,
                        user_presences,
                        me,
                    )
                }
                ChatListEntry::Channel(team, channel) => {
                    if !channel.display_name.to_lowercase().starts_with(&search) {
                        continue;
                    }
                    c_channel_row(theme, team, channel, is_selected, channel_list_options)
                }
            };

            chats_column = chats_column.push(row);
        }
    }

    let chats_scrollable = scrollable(chats_column)
        .direction(style::scrollbar())
        .style(|_, status| theme.scrollable(status));

    let chat_options = column![
        // Search lives in the top bar, this keeps the header lined up with the chat's header
        container(text("Chats").size(16).font(style::SEMIBOLD))
        .padding(Padding {
            top: 0.0,
            bottom: 0.0,
            left: 14.0,
            right: 12.0
        })
        .height(48)
        .width(Length::Fill)
        .align_y(Vertical::Center),
        c_horizontal_line(theme, Length::Fill),
        container(space().width(Length::Fill).height(2)).style(|_| container::Style {
            background: Some(theme.colors.foreground.into()),
            ..Default::default()
        })
    ];

    let handle = resize_handle(width, CHAT_LIST_MIN_WIDTH, CHAT_LIST_MAX_WIDTH, Message::ResizeChatList)
        .on_release(Message::SaveChatListWidth)
        .on_double_click(Message::ResizeChatList(CHAT_LIST_WIDTH))
        .color(theme.colors.accent);

    container(row![column![chat_options, chats_scrollable].width(Length::Fill), handle])
        .width(width)
        .style(|_| container::Style {
            background: Some(theme.colors.foreground.into()),
            ..Default::default()
        })
        .height(Length::Fill)
        .into()
}

pub fn chat<'a>(
    theme: &'a style::Theme,
    current_chat: Option<&'a Chat>,
    users_typing: &HashMap<String, HashMap<String, Handle>>,
    chats: &'a Vec<Chat>,
    teams: &'a Vec<Team>,
    kept_in_chat_list: Option<&str>,
    conversation: &Option<&Vec<api::Message>>,
    message_hover: &'a MessageHover,
    chat_list_options: &'a HashMap<String, bool>,
    channel_list_options: &'a HashMap<String, bool>,
    search_emojis_input_value: &String,
    emoji_map: &'a IndexMap<String, Emoji>,
    users: &'a HashMap<String, Profile>,
    user_presences: &'a HashMap<String, Presence>,
    me: &'a Profile,
    search_chats_input_value: String,
    message_area_content: &'a Draft,
    draft_attachments: &'a DraftAttachments,
    send_error: Option<&'a str>,
    editing: bool,
    completion: Option<CompletionList>,
    show_formatting: bool,
    message_area_height: &f32,
    page_body: &'a ChatBody,
    show_more_options: &'a bool,
    more_menu_message_id: &'a Option<String>,
    show_message_area_emoji_picker: &bool,
    show_message_emoji_picker: &'a bool,
    show_plus_emoji_picker: &'a bool,
    emoji_picker_message_id: &'a Option<String>,
    highlighted_message_id: &'a Option<String>,
    new_messages_below: usize,
    chat_pages: usize, // See chat_window
    read_up_to: Option<&ReadUpTo>,
    window_size: &(f32, f32),
    chat_list_width: f32,
    renaming: Option<&'a Renaming>,
) -> Element<'a, Message> {
    let mut page = row![].spacing(0);

    page = page.push(c_chat_list_panel(
        theme,
        chat_list(chats, teams, kept_in_chat_list),
        current_chat.map(|chat| chat.id.as_str()),
        users_typing,
        chat_list_options,
        channel_list_options,
        users,
        user_presences,
        me,
        &search_chats_input_value,
        chat_list_width,
    ));

    // Chat page body

    if let Some(current_chat) = current_chat {
        let title = truncate_name(get_chat_title(&current_chat, &me.id, &users), 52);
        let picture = get_chat_picture(&current_chat, &me.id, &users);

        // Teams call deep links take UPNs, so members without a loaded profile are left out
        let call_upns: Vec<String> = current_chat
            .members
            .iter()
            .filter_map(|member| {
                let member_id = member.mri.strip_prefix("8:orgid:")?;
                if member_id == me.id {
                    return None;
                }
                let profile = users.get(member_id)?;
                profile
                    .user_principal_name
                    .clone()
                    .or_else(|| profile.mail.clone())
            })
            .collect();
        let call_button = |icon: &str, tooltip_text: &'a str, with_video: bool| {
            let mut button = click_area(style::icon_button(theme, icon, 18.0, HEADER_BUTTON));
            if !call_upns.is_empty() {
                button = button
                    .on_press(Message::LinkClicked(utils::teams_call_link(
                        &call_upns, with_video,
                    )))
                    .interaction(iced::mouse::Interaction::Pointer);
            }
            tooltip(button, c_tooltip(theme, tooltip_text), tooltip::Position::Bottom)
        };

        // Nobody to call, list or add in the chat with myself
        let actions = (!self_chat::is_self_chat(current_chat)).then(|| {
            container(
                row![
                    call_button("phone.svg", "Call in Teams", false),
                    call_button("video.svg", "Video Call in Teams", true),
                    tooltip(
                        click_area(
                            style::icon_button(theme, "users-round.svg", 18.0, HEADER_BUTTON)
                        )
                        .on_press(Message::ToggleShowChatMembers)
                        .interaction(iced::mouse::Interaction::Pointer),
                        c_tooltip_shortcut(theme, "Show Member List", "⌘."),
                        tooltip::Position::Bottom
                    ),
                    tooltip(
                        click_area(
                            style::icon_button(theme, "user-round-plus.svg", 18.0, HEADER_BUTTON)
                        )
                        .on_press(Message::ToggleShowChatAdd)
                        .interaction(iced::mouse::Interaction::Pointer),
                        c_tooltip(theme, "Add Users to DM"),
                        tooltip::Position::Bottom
                    ),
                ]
                .spacing(4)
            )
            .align_right(Length::Fill)
        });

        // Chat page title

        let title: Element<'a, Message> = match renaming {
            Some(renaming) if renaming.chat_id == current_chat.id => click_area(
                text_input("Group name", &renaming.name)
                    .on_input(Message::RenameChanged)
                    .on_submit(Message::SaveRename)
                    .id("rename_input")
                    .size(16)
                    .font(style::SEMIBOLD)
                    .padding(padding::vertical(4).horizontal(8))
                    .width(320)
                    .style(|_, _| theme.stylesheet.input),
            )
            // A click anywhere else leaves the name as it was
            .on_enter(Message::RenameHover(true))
            .on_exit(Message::RenameHover(false))
            .into(),
            _ => {
                let title = text(title).size(16).font(style::SEMIBOLD);
                if rename::can_rename(current_chat) {
                    let pencil = style::icon(theme, "pencil.svg").width(14).height(14);
                    // The room for the pencil is always there, so nothing moves when it shows
                    click_area(hover(
                        container(title).padding(padding::right(22)),
                        container(pencil).align_right(Length::Fill).center_y(Length::Fill),
                    ))
                    .on_press(Message::StartRename)
                    .into()
                } else {
                    title.into()
                }
            }
        };

        let title_row = row![
            picture,
            // The title starts where the messages do
            space().width(12),
            title,
            // Live status of the other person, the messages don't show it
            if current_chat.is_one_on_one.unwrap_or(false) {
                row![
                    space().width(12),
                    c_presence_dot(
                        theme,
                        other_member_presence(current_chat, me, user_presences)
                    ),
                ]
                .align_y(Alignment::Center)
            } else {
                row![]
            },
        ]
        .push(actions)
        .padding(Padding {
            top: 0.0,
            right: 24.0,
            bottom: 0.0,
            left: 17.0,
        })
        .height(48)
        .align_y(Alignment::Center);

        let title_row_container = column![
            container(title_row).style(|_| container::Style {
                background: Some(theme.colors.background.into()),
                ..Default::default()
            }),
            c_horizontal_line(theme, Length::Fill),
        ];

        // Page body content

        let body = match page_body {
            ChatBody::Messages => {
                let mut message_column = column![].padding(Padding {
                    left: 8.0,
                    right: 8.0,
                    top: 0.0,
                    bottom: 0.0,
                });

                if let Some(conversation) = conversation {
                    let seen = read_up_to.and_then(|read| {
                        read_receipts::seen(current_chat, conversation, read, &format!("8:orgid:{}", me.id))
                    });
                    let laid_out =
                        chat_window::len(conversation, chat_pages, window_size.1, highlighted_message_id.as_deref());
                    let ordered_conversation: Vec<_> =
                        conversation[..laid_out].iter().rev().cloned().collect();

                    // The last message actually shown, since some (thread activity) are skipped
                    let mut previous_message: Option<api::Message> = None;
                    let mut previous_day: Option<chrono::NaiveDate> = None;
                    let today = chrono::Local::now().date_naive();

                    for message in ordered_conversation {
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

                        if let Some(message_element) = c_chat_message(
                            theme,
                            message.clone(),
                            grouped,
                            &current_chat.id,
                            posting::chat_restriction(current_chat).is_none(),
                            current_chat.members.len() != 2,
                            message_hover,
                            emoji_map,
                            users,
                            user_presences,
                            theme.colors.background,
                            me,
                            show_more_options,
                            more_menu_message_id,
                            show_message_emoji_picker,
                            show_plus_emoji_picker,
                            emoji_picker_message_id,
                            highlighted_message_id,
                            search_emojis_input_value,
                            window_size,
                            message.id.is_some() && message.id.as_deref() == seen,
                        ) {
                            if new_day && let Some(day) = day {
                                message_column = message_column
                                    .push(c_day_divider(theme, utils::day_label(day, today)));
                                previous_day = Some(day);
                            }
                            message_column = message_column
                                .push(container(message_element).padding(padding::top(gap)));
                            previous_message = Some(message);
                        }
                    }
                } else {
                    if current_chat.chat_type.clone().unwrap_or("any".to_string()) == "draft" {
                        message_column = message_column.push(
                            container(
                                text("Type a message below to start your conversation.")
                                    .color(theme.colors.demo_text),
                            )
                            .width(Length::Fill)
                            .padding(Padding {
                                left: 8.0,
                                top: 6.0,
                                right: 0.0,
                                bottom: 0.0,
                            }),
                        );
                    }
                }
                container(c_new_messages_below(
                    theme,
                    scrollable(message_column)
                        .direction(style::scrollbar())
                        .style(|_, status| theme.scrollable(status))
                        // Measured from the bottom, so older messages laid out above don't move
                        // what I'm reading
                        .anchor_bottom()
                        .id(Id::new("conversation_column"))
                        .on_scroll(Message::OnScroll),
                    new_messages_below,
                ))
                .padding(Padding {
                    top: 8.0,
                    right: 3.0,
                    left: 0.0,
                    bottom: 0.0,
                })
                .height(Length::Fill)
            }
            ChatBody::Members => {
                let mut members_column = column![].spacing(4).padding(Padding {
                    left: 8.0,
                    right: 6.0,
                    top: 6.0,
                    bottom: 6.0,
                });

                for member in &current_chat.members {
                    let member_id = member.mri.strip_prefix("8:orgid:").unwrap_or(&member.mri);

                    let identifier = member_id.replace(":", "");

                    let user = users.get(member_id);

                    let mut message_row = row![].width(Length::Fill).align_y(Alignment::Center);

                    let display_name = if let Some(user) = user {
                        user.display_name
                            .clone()
                            .unwrap_or("Unknown User".to_string())
                    } else {
                        "Unknown User".to_string()
                    };

                    // The Teams api *might still work when the username is wrong
                    let user_picture = c_person_picture(
                        identifier.clone(),
                        Message::FetchUserImage(
                            identifier,
                            member_id.to_string(),
                            display_name.to_string(),
                        ),
                        28.0,
                    );

                    let presence = user_presences.get(&member.mri);

                    message_row = message_row.push(c_picture_and_status(
                        theme,
                        user_picture,
                        presence,
                        (28.0, 28.0),
                        theme.colors.foreground,
                    ));
                    message_row = message_row.push(text(display_name));

                    members_column = members_column.push(
                        container(message_row)
                            .style(|_| container::Style {
                                background: Some(theme.colors.foreground.into()),
                                border: border::rounded(4),
                                ..Default::default()
                            })
                            .padding(Padding {
                                top: 6.0,
                                right: 3.0,
                                bottom: 6.0,
                                left: 3.0,
                            }),
                    );
                }

                container(
                    scrollable(members_column)
                        .direction(style::scrollbar())
                        .style(|_, status| theme.scrollable(status))
                        .id(Id::new("members_column")),
                )
                .padding(padding::right(3))
                .height(Length::Fill)
            }
        };

        // Put together page content

        let mut content_page = column![];

        content_page = content_page.push(title_row_container);

        content_page = content_page.push(body);

        if let Some(chat_typing) = users_typing.get(&current_chat.id) {
            if !chat_typing.is_empty() {
                let typers = chat_typing
                    .keys()
                    .cloned()
                    .map(|item| {
                        format!(
                            "{}",
                            users
                                .get(&item.replace("8:orgid:", ""))
                                .and_then(|profile| profile.display_name.clone())
                                .unwrap_or_else(|| "Unknown User".to_string())
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(", ");

                content_page = content_page.push(
                    container(
                        text!("{} is typing...", typers)
                            .size(14)
                            .color(theme.colors.demo_text),
                    )
                    .padding(Padding {
                        top: 4.0,
                        right: 10.0,
                        bottom: 3.0,
                        left: 10.0,
                    })
                    .height(25),
                );
            } else {
                content_page = content_page.push(space().height(25))
            }
        } else {
            content_page = content_page.push(space().height(25))
        }

        let message_area = container(match posting::chat_restriction(current_chat) {
            Some(restriction) => c_posting_restriction(theme, restriction),
            None => c_message_area(
                theme,
                message_area_content,
                draft_attachments,
                send_error,
                editing,
                completion,
                show_formatting,
                &None,
                posting::chat_placeholder(current_chat, &me.id, users),
                crate::Page::Chat(None, page_body.clone()),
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

        content_page = content_page.push(message_area);

        page = page.push(content_page);
    }

    page.into()
}
