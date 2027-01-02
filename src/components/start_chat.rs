use std::collections::{HashMap, HashSet};

use crate::org_boundary;
use crate::api::{Chat, Profile, Team};
use crate::pages::page_chat::get_chat_title;
use crate::widgets::click_area::click_area;
use crate::{Message, style::Theme};
use iced::{
    Border, Element, Length, Padding,
    alignment::Vertical,
    border,
    widget::{Id, column, container, row, scrollable, space, text, text_input},
};

const MAX_RESULTS: usize = 50;

#[derive(Debug, Clone)]
pub enum StartChatTarget {
    Chat(String),
    Channel(String, String), // team id, channel id
    User(String),
}

pub struct StartChatResult {
    pub title: String,
    pub detail: String,
    pub target: StartChatTarget,
}

// Lower is better, None means no match
fn match_rank(name: &str, search: &str) -> Option<u8> {
    let name = name.to_lowercase();
    if name.starts_with(search) {
        Some(0)
    } else if name
        .split(|c: char| !c.is_alphanumeric())
        .any(|word| word.starts_with(search))
    {
        Some(1)
    } else if name.contains(search) {
        Some(2)
    } else {
        None
    }
}

// Chats, team channels and people in one list. Chats keep their recency order within a rank.
pub fn start_chat_results(
    chats: &[Chat],
    teams: &[Team],
    users: &HashMap<String, Profile>,
    me: &Profile,
    search: &str,
) -> Vec<StartChatResult> {
    let search = search.trim().to_lowercase();
    let mut ranked: Vec<(u8, StartChatResult)> = vec![];

    let mut one_on_one_user_ids = HashSet::new();

    for chat in chats {
        if chat.is_conversation_deleted.unwrap_or(false) {
            continue;
        }

        let is_one_on_one = chat.is_one_on_one.unwrap_or(false);
        if is_one_on_one {
            for member in &chat.members {
                one_on_one_user_ids.insert(member.mri.replace("8:orgid:", ""));
            }
        }

        let title = get_chat_title(chat, &me.id, users);
        let Some(rank) = match_rank(&title, &search) else {
            continue;
        };

        let detail = if chat.chat_type.as_deref() == Some("draft") {
            "Draft".to_string()
        } else if is_one_on_one {
            "Chat".to_string()
        } else {
            format!("Group chat · {} members", chat.members.len())
        };

        ranked.push((
            rank,
            StartChatResult {
                title,
                detail,
                target: StartChatTarget::Chat(chat.id.clone()),
            },
        ));
    }

    for team in teams {
        let team_rank = match_rank(&team.display_name, &search);

        for channel in &team.channels {
            let channel_rank = match_rank(&channel.display_name, &search);
            let Some(rank) = channel_rank.into_iter().chain(team_rank).min() else {
                continue;
            };

            ranked.push((
                rank,
                StartChatResult {
                    title: channel.display_name.clone(),
                    detail: format!("Channel · {}", team.display_name),
                    target: StartChatTarget::Channel(team.id.clone(), channel.id.clone()),
                },
            ));
        }
    }

    // People without a chat yet, so one can still be started. Listing everyone up front would bury the chats.
    if !search.is_empty() {
        let mut people: Vec<(u8, StartChatResult)> = users
            .iter()
            // Hotfix, this removes all non "human" users
            .filter(|(id, profile)| {
                profile.surname.is_some()
                    && profile.display_name.is_some()
                    && !org_boundary::is_outside_guest(profile)
                    && **id != me.id
                    && !one_on_one_user_ids.contains(*id)
            })
            .filter_map(|(id, profile)| {
                let name = profile.display_name.clone().unwrap();
                let rank = match_rank(&name, &search)?;
                Some((
                    rank,
                    StartChatResult {
                        title: name,
                        detail: "New chat".to_string(),
                        target: StartChatTarget::User(id.clone()),
                    },
                ))
            })
            .collect();
        // HashMap order is random, keep it stable between keystrokes
        people.sort_by(|a, b| a.1.title.cmp(&b.1.title));
        ranked.extend(people);
    }

    ranked.sort_by_key(|(rank, _)| *rank);
    ranked
        .into_iter()
        .take(MAX_RESULTS)
        .map(|(_, result)| result)
        .collect()
}

pub fn c_start_chat<'a>(
    theme: &'a Theme,
    results: Vec<StartChatResult>,
    search_users_input_value: &String,
    selected: usize,
) -> Element<'a, Message> {
    let mut result_column = column![].spacing(4).padding(Padding {
        left: 8.0,
        right: 6.0,
        top: 6.0,
        bottom: 6.0,
    });

    if results.is_empty() {
        result_column = result_column.push(
            container(text("No chats, channels or people found").color(theme.colors.demo_text))
                .padding(6),
        );
    }

    for (index, result) in results.into_iter().enumerate() {
        let result_row = row![
            text(result.title),
            space().width(Length::Fill),
            text(result.detail).size(14).color(theme.colors.demo_text),
        ]
        .spacing(8)
        .align_y(Vertical::Center);

        result_column = result_column.push(
            click_area(
                container(result_row)
                    .width(Length::Fill)
                    .style(move |_| container::Style {
                        background: if index == selected {
                            Some(theme.colors.foreground_button_nobg_selected.into())
                        } else {
                            Some(theme.colors.foreground.into())
                        },
                        border: border::rounded(4),
                        ..Default::default()
                    })
                    .padding(Padding {
                        top: 9.0,
                        right: 6.0,
                        bottom: 9.0,
                        left: 6.0,
                    }),
            )
            .interaction(iced::mouse::Interaction::Pointer)
            .on_move_in(Message::SetStartChatSelected(index))
            .on_press(Message::StartChatOpen(result.target)),
        );
    }

    click_area(
        container(
            column![
                container(
                    text_input("Search chats, channels and people...", &search_users_input_value)
                        .on_input(Message::SearchUsersContentChanged)
                        .padding(10)
                        .id("search_users_input")
                        .style(|_, _| theme.stylesheet.input)
                )
                .align_y(Vertical::Center)
                .padding(Padding {
                    top: 6.0,
                    bottom: 0.0,
                    left: 8.0,
                    right: 8.0
                }),
                scrollable(result_column)
                    .direction(crate::style::scrollbar())
                    .style(|_, status| theme.scrollable(status))
                    .id(Id::new("members_column"))
            ]
            .spacing(6),
        )
        .width(520)
        .height(500)
        .padding(1) // Otherwise the border is bugging
        .style(|_| container::Style {
            background: Some(theme.colors.foreground.into()),
            border: Border {
                color: theme.colors.line,
                width: 1.0,
                radius: 4.into(),
            },
            ..Default::default()
        }),
    )
    .on_enter(Message::EnterCenteredOverlay)
    .on_exit(Message::ExitCenteredOverlay)
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn profile(id: &str, name: &str) -> Profile {
        serde_json::from_value(json!({ "id": id, "displayName": name, "surname": "x" })).unwrap()
    }

    fn chat(id: &str, title: Option<&str>, member_ids: &[&str]) -> Chat {
        let members: Vec<_> = member_ids
            .iter()
            .map(|id| json!({ "mri": format!("8:orgid:{}", id) }))
            .collect();
        serde_json::from_value(json!({
            "id": id,
            "title": title,
            "members": members,
            "isOneOnOne": member_ids.len() == 2,
        }))
        .unwrap()
    }

    fn team(id: &str, name: &str, channels: &[(&str, &str)]) -> Team {
        let channels: Vec<_> = channels
            .iter()
            .map(|(id, name)| json!({ "id": id, "displayName": name }))
            .collect();
        serde_json::from_value(json!({
            "id": id,
            "displayName": name,
            "channels": channels,
            "teamSiteInformation": { "groupId": "g" },
            "pictureETag": "\"e\"",
        }))
        .unwrap()
    }

    fn fixture() -> (Vec<Chat>, Vec<Team>, HashMap<String, Profile>, Profile) {
        let me = profile("me", "Marta Morales");
        let users = HashMap::from([
            ("me".to_string(), me.clone()),
            ("ana".to_string(), profile("ana", "Ana Lopez")),
            ("tijn".to_string(), profile("tijn", "Tijn Vandenberg")),
        ]);
        let chats = vec![
            chat("c1", None, &["me", "ana"]),
            chat("c2", Some("Release crew"), &["me", "ana", "tijn"]),
        ];
        let teams = vec![team("t1", "Engine", &[("ch1", "General"), ("ch2", "Releases")])];
        (chats, teams, users, me)
    }

    fn titles(search: &str) -> Vec<String> {
        let (chats, teams, users, me) = fixture();
        start_chat_results(&chats, &teams, &users, &me, search)
            .into_iter()
            .map(|result| result.title)
            .collect()
    }

    #[test]
    fn finds_group_chats_and_channels_by_any_word() {
        assert_eq!(titles("crew"), vec!["Release crew"]);
        assert_eq!(titles("rel"), vec!["Release crew", "Releases"]);
    }

    #[test]
    fn team_name_matches_all_its_channels() {
        assert_eq!(titles("engine"), vec!["General", "Releases"]);
    }

    #[test]
    fn people_with_a_chat_show_as_that_chat() {
        assert_eq!(titles("ana"), vec!["Ana Lopez"]);
        let (chats, teams, users, me) = fixture();
        let results = start_chat_results(&chats, &teams, &users, &me, "ana");
        assert!(matches!(&results[0].target, StartChatTarget::Chat(id) if id == "c1"));

        let results = start_chat_results(&chats, &teams, &users, &me, "vandenberg");
        assert!(matches!(&results[0].target, StartChatTarget::User(id) if id == "tijn"));
    }

    #[test]
    fn empty_search_lists_chats_and_channels_but_not_people() {
        assert_eq!(titles(""), vec!["Ana Lopez", "Release crew", "General", "Releases"]);
    }
}
