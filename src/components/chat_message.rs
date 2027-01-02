use crate::Message;
use crate::api::{self, Emotion, Profile};
use crate::components::cached_image::c_person_picture;
use crate::components::emoji_picker::c_emoji_picker;
use crate::components::inline_image::c_inline_image;
use crate::components::message_actions::c_message_actions;
use crate::components::picture_and_status::c_picture_and_status;
use crate::components::toooltip::{c_tooltip, c_tooltip_box, tooltip};
use crate::message_kind::MessageKind;
use crate::cards;
use crate::parsing::{has_link, parse_message_html, text_to_html};
use crate::style;
use crate::types::Emoji;
use crate::utils;
use crate::widgets::anchored_overlay::anchored_overlay;
use crate::message_hover::MessageHover;
use crate::org_boundary;
use crate::outside_names;
use crate::websockets::Presence;
use crate::widgets::raised::raised;
use crate::widgets::selectable_rich_text::selectable_rich_text;
use crate::widgets::selectable_text;
use crate::widgets::selectable_text::selectable_text;
use iced::alignment::Vertical;
use iced::widget::tooltip::Position;
use crate::widgets::click_area::click_area;
use iced::widget::{column, container, row, space, span, svg, text};
use iced::{Alignment, Color, Element, Font, Length, Padding, border, font, mouse, padding};
use indexmap::IndexMap;
use std::collections::HashMap;

// The reaction pills and the add reaction button next to them, so they line up
const REACTION_PILL_HEIGHT: f32 = 26.0;

// How far the hover bar sticks out above its message: over the gap when there is one, otherwise
// far enough to keep the message's only line readable
const BAR_RISE: f32 = 14.0;
const GROUPED_BAR_RISE: f32 = 23.0;

// The picture plus the 6 padding on each side that c_picture_and_status adds
const AVATAR_WIDTH: f32 = style::PICTURE_SIZE + 12.0;
// Where the text starts: the avatar, the row spacing and the message's left padding
pub const CONTENT_INDENT: f32 = AVATAR_WIDTH + 6.0 + 3.0;

// Puts the smaller time on the name's baseline, iced only centers them
const TIME_PADDING: Padding = Padding { top: 1.5, right: 0.0, bottom: 0.0, left: 0.0 };

pub const MESSAGE_GAP: f32 = 10.0;
const MAX_GROUP_GAP_MINUTES: i64 = 5;

// Whether the message continues the previous one from the same sender, sent within a few
// minutes on the same day, so it can be shown without the name and time header
pub fn continues_previous_message(previous: &crate::api::Message, message: &crate::api::Message) -> bool {
    let is_user_message = |message: &crate::api::Message| {
        matches!(MessageKind::of(message), MessageKind::Html | MessageKind::Text)
    };
    if !is_user_message(previous) || !is_user_message(message) {
        return false;
    }
    if message.from.is_none() || message.from != previous.from {
        return false;
    }

    match (utils::local_arrival_time(previous), utils::local_arrival_time(message)) {
        (Some(previous_time), Some(time)) => {
            let gap = time - previous_time;
            gap >= chrono::Duration::zero()
                && gap < chrono::Duration::minutes(MAX_GROUP_GAP_MINUTES)
                && time.date_naive() == previous_time.date_naive()
        }
        _ => false,
    }
}


pub fn c_chat_message<'a>(
    theme: &'a style::Theme,
    message: crate::api::Message,
    // Continues the previous message from the same sender, so the header is left out
    grouped: bool,
    // The chat or channel the message lives in
    chat_thread_id: &str,
    // Channels can't reply inside a thread yet
    can_reply: bool,
    // Whether an author's name opens the chat with them, which in a one-on-one is this chat
    link_authors: bool,
    message_hover: &MessageHover,
    emoji_map: &'a IndexMap<String, Emoji>,
    users: &HashMap<String, Profile>,
    user_presences: &HashMap<String, Presence>,
    backdrop: Color, // What the messages are on
    me: &Profile,
    show_more_options: &bool,
    more_menu_message_id: &Option<String>,
    show_message_emoji_picker: &bool,
    show_plus_emoji_picker: &bool,
    emoji_picker_message_id: &Option<String>,
    highlighted_message_id: &Option<String>, // Opened from search
    search_emojis_input_value: &String,
    window_size: &(f32, f32),
    seen: bool, // My last message that everyone else in the chat has read
) -> Option<Element<'a, Message>> {
    let kind = MessageKind::of(&message);
    if kind == MessageKind::Hidden {
        return None;
    }
    if !kind.is_user_message() {
        return Some(c_system_message(theme, &message, &kind));
    }

    let mut message_row = row![].spacing(6);

    let mut contents_column = column![].spacing(4);

    let id = message.id.clone().unwrap();
    let is_hovered = message_hover.is_on(&id);
    let is_covered = message_hover.is_covered(&id);

    let is_active = (is_hovered && more_menu_message_id.is_none() && emoji_picker_message_id.is_none())
        || *more_menu_message_id == message.id
        || *emoji_picker_message_id == message.id;
    let is_highlighted = message.id.is_some() && *highlighted_message_id == message.id;
    // None is see-through, so it also sits on the activity cards
    let background = if is_highlighted {
        Some(theme.colors.foreground_button_nobg_selected)
    } else {
        is_active.then_some(theme.colors.message_hovered)
    };

    // Message info bar

    let mut message_info = row![].spacing(8).align_y(Alignment::Center);

    // The day is shown by the divider above the day's first message, so only the time here
    let arrival_time = utils::local_arrival_time(&message).map(|time| time.format("%H:%M").to_string());

    // Next to the time, so it never moves the conversation. A message without a name has it under
    // the picture, where only the time or the eye fits. Always there, so the tree keeps its shape
    // when the eye moves on.
    let mut seen: Option<Element<'a, Message>> = Some(if seen && !(grouped && is_active) {
        let color = theme.colors.demo_text;
        let size = if grouped { 12 } else { 14 };
        tooltip(
            style::icon(theme, "eye.svg")
                .width(size)
                .height(size)
                .style(move |_, _| svg::Style { color: Some(color) }),
            c_tooltip(theme, if link_authors { "Seen by everyone" } else { "Seen" }),
            Position::Top,
        )
        .into()
    } else {
        space().into()
    });

    if grouped {
        // Keep the content aligned with the first message of the group, showing the time on hover.
        let time = arrival_time.clone().filter(|_| is_active).unwrap_or_default();
        message_row = message_row.push(
            container(
                row![text(time).size(11).color(theme.colors.demo_text)]
                    .push(seen.take())
                    .align_y(Alignment::Center),
            )
            .width(AVATAR_WIDTH)
            .padding(padding::top(3))
            .align_x(Alignment::Center),
        );
    } else if matches!(kind, MessageKind::Html | MessageKind::Text) {
        if let Some(ref user_id) = message.from {
            let display_name =
                if let Some(profile) = users.get(&user_id.replace("8:orgid:", "")) {
                    profile.display_name.clone().unwrap_or(
                        message
                            .im_display_name
                            .clone()
                            .unwrap_or("Unknown User".to_string()),
                    )
                } else {
                    message
                        .im_display_name
                        .clone()
                        .unwrap_or("Unknown User".to_string())
                };

            let author = users.get(&user_id.replace("8:orgid:", ""));
            let identifier = user_id.clone().replace(":", "");

            let user_picture = c_person_picture(
                identifier.clone(),
                Message::FetchUserImage(identifier, user_id.clone(), display_name.clone()),
                style::PICTURE_SIZE,
            );

            // Only a person in my organization: not me, a bot or a guest I can't chat with
            let person = user_id
                .strip_prefix("8:orgid:")
                .filter(|id| link_authors && *id != me.id)
                .filter(|id| !users.get(*id).is_some_and(org_boundary::is_outside_guest))
                .map(str::to_string);

            // No badge for someone whose status isn't known, like a bot
            let user_picture = match user_presences.get(user_id) {
                Some(presence) => c_picture_and_status(
                    theme,
                    user_picture,
                    Some(presence),
                    (style::PICTURE_SIZE, style::PICTURE_SIZE),
                    background.unwrap_or(backdrop),
                ),
                None => container(user_picture).padding(6).into(),
            };

            // Always the same widgets, a link or not, so the tree keeps its shape
            let mut user_picture = click_area(user_picture);
            let name = span::<(), Font>(display_name).font(style::SEMIBOLD);
            let mut name = selectable_rich_text(vec![if person.is_some() { name.link(()) } else { name }])
                .style(|_| selectable_text::Style {
                    color: None,
                    selection_color: theme.colors.text_selection,
                });
            if let Some(person) = person {
                user_picture = user_picture
                    .on_press(Message::OpenPersonChat(person.clone()))
                    .interaction(mouse::Interaction::Pointer);
                name = name.on_link(move |_| Message::OpenPersonChat(person.clone()));
            }
            message_row = message_row.push(user_picture);
            message_info = message_info.push(name);
            if let Some(profile) = author.filter(|profile| outside_names::is_from_elsewhere(profile)) {
                let color = theme.colors.demo_text;
                let label = match &profile.company_name {
                    Some(company) => format!("Outside your organization: {company}"),
                    None => "Outside your organization".to_string(),
                };
                message_info = message_info.push(tooltip(
                    style::icon(theme, "user-outside.svg")
                        .width(15)
                        .height(15)
                        .style(move |_, _| svg::Style { color: Some(color) }),
                    c_tooltip_box(theme, text(label), 320.0),
                    Position::Top,
                ));
            }
        } else {
            if let Some(display_name) = message.im_display_name.clone() {
                message_info = message_info.push(text(display_name));
            } else {
                message_info = message_info.push(text("Unknown User"));
            }
        }
    } else if kind == MessageKind::Card {
        if let Some(display_name) = message.im_display_name.clone() {
            message_info = message_info.push(text(display_name));
        } else {
            message_info = message_info.push(text("Unknown User"));
        }
    }

    let edited = message
        .properties
        .as_ref()
        .is_some_and(|properties| properties.edittime != 0 && properties.deletetime == 0 && !properties.systemdelete);

    if !grouped {
        if let Some(time) = arrival_time {
            message_info = message_info.push(container(text(time).size(12).color(theme.colors.demo_text)).padding(TIME_PADDING));
        }
        if edited {
            message_info = message_info.push(text("Edited").size(12).color(theme.colors.demo_text));
        }

        message_info = message_info.push(seen.take());

        contents_column = contents_column.push(message_info.wrap());
    }

    // Subject and title, only channel posts have them

    if let Some(properties) = &message.properties {
        let bold = Font {
            weight: font::Weight::Bold,
            ..style::FONT
        };
        if let Some(subject) = properties.subject.as_deref().map(str::trim)
            && !subject.is_empty()
        {
            contents_column = contents_column.push(text(subject.to_string()).font(bold));
        }
        if let Some(title) = properties.title.as_deref().map(str::trim)
            && !title.is_empty()
        {
            contents_column = contents_column.push(text(title.to_string()).size(18).font(bold));
        }
    }

    // Message content

    let deleted = if let Some(properties) = &message.properties {
        properties.deletetime != 0 || properties.systemdelete
    } else {
        false
    };

    if deleted {
        contents_column = contents_column.push(text("Message deleted").font(Font {
            style: font::Style::Italic,
            ..style::FONT
        }));
    } else if let Some(content) = message.content.clone() {
        let parsed = match kind {
            MessageKind::Html => parse_message_html(
                theme,
                content,
                message.properties.as_ref().and_then(|properties| properties.mentions.as_deref()).unwrap_or_default(),
            ),
            MessageKind::Card => Ok(cards::view(theme, &cards::parsed(&content))),
            // Plain text has no markup of its own, so its links are marked up here
            _ if has_link(&content) => parse_message_html(theme, text_to_html(&content), &[]),
            _ => Ok(selectable_text(content)
                .line_height(style::MESSAGE_LINE_HEIGHT)
                .style(|_| selectable_text::Style {
                    color: None,
                    selection_color: theme.colors.text_selection,
                })
                .into()),
        };
        match parsed {
            Ok(result) => contents_column = contents_column.push(result),
            Err(e) => eprintln!("Error: {}", e),
        }
        // A grouped message has no header to say it there
        if edited && grouped {
            contents_column = contents_column.push(text("Edited").size(11).color(theme.colors.demo_text));
        }
    }

    // Files

    if !deleted {
        if let Some(properties) = &message.properties {
            if let Some(files) = &properties.files {
                // Image files show their picture, with the chip below to get the original
                let previews: Vec<_> = files
                    .iter()
                    .filter_map(api::File::image_preview)
                    .map(|preview| c_inline_image(&preview.url, preview.size))
                    .collect();
                if !previews.is_empty() {
                    contents_column = contents_column.push(row(previews).spacing(10).wrap());
                }

                let mut files_row = row![].spacing(10);

                for file in files {
                    let file_container = click_area(
                        container(
                            row![
                                style::icon(theme, "paperclip.svg")
                                    .width(16)
                                    .height(16),
                                text(file.file_name.clone().unwrap_or("File".to_string()))
                                    .color(theme.colors.text_link)
                            ]
                            .align_y(Alignment::Center)
                            .spacing(8),
                        )
                        .style(|_| container::Style {
                            background: Some(theme.colors.foreground_surface.into()),
                            border: border::rounded(6),
                            ..Default::default()
                        })
                        .padding(12),
                    )
                    .on_press(Message::DownloadFile(file.clone()))
                    .interaction(iced::mouse::Interaction::Pointer);
                    files_row = files_row.push(file_container);
                }

                contents_column = contents_column.push(files_row.wrap());
            }
        }
    }

    // Message reactions

    let mut reactions_row = row![].spacing(6);

    let mut are_reactions = false;

    if !deleted {
        if let Some(properties) = &message.properties {
            if let Some(reactions) = &properties.emotions {
                // One pill per emoji shown: skin tone variants ("like-tone2", ...) and aliases that
                // render the same ("like" and "yes" are both 👍) share it, in the default yellow
                let mut grouped: IndexMap<String, (&str, Emotion)> = IndexMap::new();
                for reaction in reactions.iter().filter(|reaction| !reaction.users.is_empty()) {
                    let base_key = utils::strip_skin_tone_key(&reaction.key);
                    let shown = emoji_map
                        .get(base_key)
                        .map_or(base_key.to_string(), |emoji| emoji.unicode.replace('\u{FE0F}', ""));
                    let (_, group) = grouped.entry(shown).or_insert_with(|| {
                        (base_key, Emotion { key: base_key.to_string(), users: Vec::new() })
                    });
                    let is_mine = reaction.users.iter().any(|reactor| {
                        reactor.mri.split(":").nth(2) == Some(me.id.as_str())
                    });
                    // Clicking removes your own reaction, which lives under the key you used
                    if is_mine {
                        group.key = reaction.key.clone();
                    }
                    for user in &reaction.users {
                        if !group.users.iter().any(|existing| existing.mri == user.mri) {
                            group.users.push(user.clone());
                        }
                    }
                }

                for (base_key, reaction) in grouped.values() {
                    let reacters = reaction.users.len();
                    if reacters == 0 {
                        continue;
                    }

                    let mut reaction_text = text("(?)");

                    let reaction_val = emoji_map.get(*base_key);
                    if let Some(reaction_val) = reaction_val {
                        reaction_text = text(reaction_val.unicode.clone()).font(style::EMOJI_FONT).size(16);
                    }

                    let mut self_has_reacted = false;
                    for reactor in &reaction.users {
                        if let Some(reactor_id) = reactor.mri.split(":").nth(2) {
                            if reactor_id == me.id {
                                self_has_reacted = true
                            }
                        }
                    }

                    let reactor_names = reaction
                        .users
                        .iter()
                        .filter_map(|reactor| {
                            if let Some(reactor_id) = reactor.mri.split(":").nth(2) {
                                users.get(reactor_id).map(|profile| {
                                    profile
                                        .display_name
                                        .clone()
                                        .unwrap_or("Unknown User".to_string())
                                })
                            } else {
                                Some("Unknown User".to_string())
                            }
                        })
                        .collect::<Vec<String>>();

                    let reaction_container = tooltip(
                        click_area(
                            container(
                                row![reaction_text, text(reacters).size(12)]
                                    .spacing(5)
                                    .align_y(Alignment::Center),
                            )
                            .style(move |_| style::reaction_pill(theme, self_has_reacted))
                            .padding(Padding::from([0, 9]))
                            .height(REACTION_PILL_HEIGHT)
                            .align_y(Alignment::Center),
                        )
                        .on_press(Message::EmotionClicked(
                            message.id.clone().unwrap(),
                            reaction.clone(),
                        ))
                        .interaction(iced::mouse::Interaction::Pointer),
                        // The emoji, then one reactor per line
                        container(
                            column![
                                text(
                                    reaction_val
                                        .map(|emoji| emoji.unicode.clone())
                                        .unwrap_or("(?)".to_string())
                                )
                                .font(style::EMOJI_FONT)
                                .size(18)
                            ]
                            .extend(reactor_names.into_iter().map(|name| text(name).size(12).into()))
                            .spacing(2),
                        )
                        .padding(10)
                        .max_width(200)
                        .style(|_| container::Style {
                            background: Some(theme.colors.foreground_surface.into()),
                            border: border::rounded(4),
                            ..Default::default()
                        }),
                        tooltip::Position::Top,
                    );

                    reactions_row = reactions_row.push(reaction_container);

                    are_reactions = true;
                }
            }
        }
    }

    let message_id_clone = message.id.clone().unwrap();
    let thread_id_clone = chat_thread_id.to_string();

    if are_reactions {
        reactions_row = reactions_row.push({
            let content = tooltip(
                click_area(
                    container(
                        style::icon(theme, "smile-plus.svg")
                            .width(16)
                            .height(16),
                    )
                    .align_y(Vertical::Center)
                    .style(|_| style::reaction_pill(theme, false))
                    .padding(Padding::from([0, 8]))
                    .height(REACTION_PILL_HEIGHT),
                )
                .interaction(iced::mouse::Interaction::Pointer)
                .on_press(Message::TogglePlusEmojiPicker(message.id.clone().unwrap())),
                c_tooltip(theme, "Add Reaction"),
                Position::Top,
            );

            if *show_plus_emoji_picker && *emoji_picker_message_id == message.id.clone() {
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
                                message_id_clone.clone(),
                                thread_id_clone.clone(),
                            )
                        },
                    ),
                    crate::widgets::anchored_overlay::Position::Right,
                    (5.0, 0.0),
                    true,
                    *window_size,
                ))
            } else {
                container(content)
            }
        });

        contents_column = contents_column.push(reactions_row.wrap());
    }

    message_row = message_row.push(container(contents_column).width(Length::Fill));

    // Actions container

    let action_container = if is_active {
        container(c_message_actions(
            theme,
            &message,
            chat_thread_id,
            can_reply,
            me,
            emoji_map,
            search_emojis_input_value,
            *show_message_emoji_picker,
            *show_more_options,
            window_size,
        ))
    } else {
        container(row![])
    };

    let message_container = container(
        container(message_row).width(Length::Fill),
    );
    // Found by its id to scroll it into view
    let message_container = if is_highlighted {
        message_container.id(crate::search::HIGHLIGHT_ID)
    } else {
        message_container
    };
    let message_stack = click_area(
        raised(
            message_container
                .style(move |_| container::Style {
                    background: background.map(Into::into),
                    border: border::rounded(4),
                    ..Default::default()
                })
                .padding(Padding {
                    top: 4.0,
                    right: 1.0,
                    bottom: 4.0,
                    left: 3.0,
                }),
            action_container,
            if grouped { GROUPED_BAR_RISE } else { BAR_RISE },
            10.0,
        )
    )
    .covered(is_covered)
    .on_overhang(Message::EnterMessageBar(id))
    .on_enter(Message::ShowChatMessageOptions(message.id.clone().unwrap()))
    .on_exit(Message::StopShowChatMessageOptions(
        message.id.clone().unwrap()
    ))
    .on_right_press(move || Message::MessageRightClicked(Box::new(message.clone()), can_reply));

    return Some(message_stack.into());
}

// A call, recording or other system event, as one muted line in the avatar's place of a message
fn c_system_message<'a>(
    theme: &'a style::Theme,
    message: &crate::api::Message,
    kind: &MessageKind,
) -> Element<'a, Message> {
    if let MessageKind::Unknown(message_type) = kind {
        log_unknown_message_type(message_type);
    }

    let icon = match kind {
        MessageKind::Call(_) => "phone.svg",
        MessageKind::Recording { .. } => "video.svg",
        MessageKind::Transcript => "text-quote.svg",
        _ => "message-square.svg",
    };
    let icon = style::icon(theme, icon)
        .width(14)
        .height(14)
        .style(move |_, _| svg::Style {
            color: Some(theme.colors.demo_text),
        });

    let mut line = row![
        text(kind.summary().unwrap_or_default())
            .size(13)
            .color(theme.colors.demo_text)
    ]
    .spacing(10)
    .align_y(Alignment::Center);

    if let MessageKind::Recording { url, .. } = kind {
        line = line.push(
            click_area(text("Play").size(13).color(theme.colors.text_link))
                .on_press(Message::LinkClicked(url.clone()))
                .interaction(iced::mouse::Interaction::Pointer),
        );
    }
    if let Some(time) = utils::local_arrival_time(message) {
        line = line.push(text(time.format("%H:%M").to_string()).size(12).color(theme.colors.demo_text));
    }

    container(
        row![
            container(icon).width(AVATAR_WIDTH).align_x(Alignment::Center),
            line.wrap()
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding(Padding {
        top: 4.0,
        right: 1.0,
        bottom: 4.0,
        left: 3.0,
    })
    .into()
}

// Once per type, so a messagetype Teams adds later gets noticed without flooding every redraw
fn log_unknown_message_type(message_type: &str) {
    static LOGGED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    let mut logged = LOGGED.lock().unwrap();
    if !logged.iter().any(|logged| logged == message_type) {
        eprintln!("Unsupported message type: {message_type}");
        logged.push(message_type.to_string());
    }
}
