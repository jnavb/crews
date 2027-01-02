use std::collections::{HashMap, HashSet};

use crate::aliases::Aliases;
use crate::api::{Profile, Team};
use crate::chat_list::{ChatList, ChatListEntry};
use crate::org_boundary;
use crate::pages::page_chat::get_chat_title;
use crate::widgets::click_area::click_area;
use crate::{Message, NavTarget, style, style::Theme};
use iced::{
    Alignment, Border, Element, Length, Padding,
    alignment::Vertical,
    border,
    widget::{Id, column, container, row, scrollable, text, text_input},
};

const MAX_ITEMS: usize = 50;

#[derive(Debug, Clone)]
pub struct SwitcherItem {
    pub title: String,
    pub detail: String,
    pub target: NavTarget,
    pub is_unread: bool,
    pub alias_key: String,
    pub alias: Option<String>,
}

// An alias being typed for the selected result, in an input on its row
#[derive(Debug, Clone)]
pub struct AliasEdit {
    pub key: String,
    pub value: String,
}

// Unread chats and channels come first, so Enter goes to the next unread one, then the rest of the
// Chats list, then the other channels, then people without a one-on-one chat yet. A query keeps
// that order within each match quality, after an exact alias match. Channels open in the Chats
// page, like they do in its list.
pub fn switcher_items(
    query: &str,
    chat_list: &ChatList,
    open_id: Option<&str>,
    teams: &[Team],
    users: &HashMap<String, Profile>,
    me: &Profile,
    aliases: &Aliases,
) -> Vec<SwitcherItem> {
    let query = query.trim().to_lowercase();
    let my_mri = format!("8:orgid:{}", me.id);
    let mut chatted_with = HashSet::new();
    let mut candidates = vec![];

    let mut listed = HashSet::new();

    // The open conversation stays with the unread ones in the list, and a chat is only marked read
    // once Teams confirms it, so it is left out of the unread ones here by id
    let is_next_unread = |entry: &ChatListEntry| entry.is_unread() && Some(entry.id()) != open_id;
    let entries = chat_list
        .entries()
        .filter(|entry| is_next_unread(entry))
        .chain(chat_list.entries().filter(|entry| !is_next_unread(entry)));

    for entry in entries {
        listed.insert(entry.id());

        let (title, detail, alias_key) = match entry {
            ChatListEntry::Chat(chat) => {
                let mut alias_key = format!("chat:{}", chat.id);
                if chat.members.len() == 2 {
                    if let Some(member) = chat.members.iter().find(|member| member.mri != my_mri) {
                        let id = member.mri.replace("8:orgid:", "");
                        // Named and meeting chats can have two members too, they keep their own
                        if chat.is_one_on_one == Some(true) {
                            alias_key = format!("person:{id}");
                        }
                        chatted_with.insert(id);
                    }
                }
                (
                    get_chat_title(chat, &me.id, users),
                    "Chat".to_string(),
                    alias_key,
                )
            }
            ChatListEntry::Channel(team, channel) => (
                format!("# {}", channel.display_name),
                team.display_name.clone(),
                format!("channel:{}", channel.id),
            ),
        };

        candidates.push(SwitcherItem {
            title,
            detail,
            target: entry.target(),
            is_unread: is_next_unread(entry),
            alias: aliases.get(&alias_key).cloned(),
            alias_key,
        });
    }

    for team in teams {
        for channel in &team.channels {
            if listed.contains(channel.id.as_str()) {
                continue;
            }
            let alias_key = format!("channel:{}", channel.id);
            candidates.push(SwitcherItem {
                title: format!("# {}", channel.display_name),
                detail: team.display_name.clone(),
                target: NavTarget::ChannelInChats(team.id.clone(), channel.id.clone()),
                is_unread: false,
                alias: aliases.get(&alias_key).cloned(),
                alias_key,
            });
        }
    }

    // Everyone in the tenant is too much to list without a query
    if !query.is_empty() {
        let mut people: Vec<_> = users
            .iter()
            // Same filter as the start chat list, which drops the non "human" users
            .filter(|(id, profile)| {
                profile.surname.is_some()
                    && !org_boundary::is_outside_guest(profile)
                    && **id != me.id
                    && !chatted_with.contains(*id)
            })
            .filter_map(|(id, profile)| Some((id, profile.display_name.clone()?)))
            .collect();
        people.sort_by(|a, b| a.1.cmp(&b.1));

        for (id, display_name) in people {
            let alias_key = format!("person:{id}");
            candidates.push(SwitcherItem {
                title: display_name,
                detail: "New chat".to_string(),
                target: NavTarget::Person(id.clone()),
                is_unread: false,
                alias: aliases.get(&alias_key).cloned(),
                alias_key,
            });
        }
    }

    let mut scored: Vec<_> = candidates
        .into_iter()
        .filter_map(|item| {
            let alias_score = item
                .alias
                .as_deref()
                .and_then(|alias| alias_score(&query, alias));
            Some((match_score(&query, &item.title).max(alias_score)?, item))
        })
        .collect();
    // Stable, so equal scores keep the order above
    scored.sort_by(|a, b| b.0.cmp(&a.0));

    scored
        .into_iter()
        .take(MAX_ITEMS)
        .map(|(_, item)| item)
        .collect()
}

// The text input types the "e" of Cmd+E before the shortcut reaches the switcher, this spots that
// change so it can be dropped
pub fn is_inserted_e(old: &str, new: &str) -> bool {
    let index = old
        .chars()
        .zip(new.chars())
        .position(|(a, b)| a != b)
        .unwrap_or(old.chars().count());
    let mut chars: Vec<char> = new.chars().collect();
    if index >= chars.len() || !matches!(chars[index], 'e' | 'E') {
        return false;
    }
    chars.remove(index);
    chars.into_iter().collect::<String>() == old
}

// An exact alias beats any name match, an alias prefix counts like a name prefix. Short aliases
// would match almost anything with the looser matches, so those are left to the name.
fn alias_score(query: &str, alias: &str) -> Option<u8> {
    if query.is_empty() {
        None
    } else if alias == query {
        Some(5)
    } else {
        alias.starts_with(query).then_some(3)
    }
}

// Prefix beats word start beats substring beats the query's letters appearing in order
pub(crate) fn match_score(query: &str, candidate: &str) -> Option<u8> {
    if query.is_empty() {
        return Some(0);
    }

    let candidate = candidate.trim_start_matches("# ").to_lowercase();

    if candidate.starts_with(query) {
        Some(3)
    } else if candidate
        .split(|c: char| !c.is_alphanumeric())
        .any(|word| word.starts_with(query))
    {
        Some(2)
    } else if candidate.contains(query) {
        Some(1)
    } else {
        let mut chars = candidate.chars();
        query
            .chars()
            .filter(|c| !c.is_whitespace())
            .all(|q| chars.any(|c| c == q))
            .then_some(0)
    }
}

pub fn c_quick_switcher<'a>(
    theme: &'a Theme,
    query: &str,
    items: Vec<SwitcherItem>,
    selected: usize,
    alias_edit: Option<&AliasEdit>,
    alias_taken: bool,
) -> Element<'a, Message> {
    let mut item_column = column![].spacing(2).padding(Padding {
        left: 8.0,
        right: 6.0,
        top: 4.0,
        bottom: 6.0,
    });

    if items.is_empty() {
        item_column = item_column.push(
            container(text("No matches").color(theme.colors.demo_text)).padding(Padding {
                top: 9.0,
                right: 6.0,
                bottom: 9.0,
                left: 6.0,
            }),
        );
    }

    for (index, item) in items.into_iter().enumerate() {
        let is_selected = index == selected;

        item_column = item_column.push(
            click_area(
                c_palette_row(
                    theme,
                    row![
                        container(text(item.title).font(if item.is_unread {
                            style::SEMIBOLD
                        } else {
                            style::FONT
                        }))
                        .width(Length::Fill),
                    ]
                    .push(alias_edit.filter(|_| is_selected).map(|edit| {
                        // Clicking anywhere else saves the alias, like Enter
                        click_area(
                            text_input("alias", &edit.value)
                                .on_input(Message::QuickSwitcherAliasChanged)
                                .on_submit(Message::QuickSwitcherAliasSubmit)
                                .id("quick_switcher_alias_input")
                                .size(13)
                                .padding(Padding {
                                    top: 2.0,
                                    right: 6.0,
                                    bottom: 2.0,
                                    left: 6.0,
                                })
                                .width(140)
                                .style(|_, _| theme.stylesheet.input),
                        )
                        .on_enter(Message::QuickSwitcherAliasHover(true))
                        .on_exit(Message::QuickSwitcherAliasHover(false))
                    }))
                    .push(
                        item.alias
                            .filter(|_| !(is_selected && alias_edit.is_some()))
                            .map(|alias| {
                                container(text(alias).size(12).color(theme.colors.text))
                                    .padding(Padding {
                                        top: 1.0,
                                        right: 6.0,
                                        bottom: 1.0,
                                        left: 6.0,
                                    })
                                    .style(|_| container::Style {
                                        background: Some(theme.colors.foreground_surface.into()),
                                        border: Border {
                                            color: theme.colors.line,
                                            width: 1.0,
                                            radius: 4.into(),
                                        },
                                        ..Default::default()
                                    })
                            }),
                    )
                    .push(text(item.detail).size(13).color(theme.colors.demo_text))
                    .spacing(8)
                    .align_y(Alignment::Center),
                    is_selected,
                ),
            )
            .interaction(iced::mouse::Interaction::Pointer)
            .on_move_in(Message::QuickSwitcherHover(index))
            .on_press(Message::QuickSwitcherOpen(index)),
        );
    }

    let hint = match alias_edit {
        Some(_) => format!(
            "↵ save alias · empty removes it · esc cancel{}",
            if alias_taken {
                " · moves it from another result"
            } else {
                ""
            }
        ),
        None => "↑↓ navigate · ↵ open · ⌘E alias · esc close · ⌘/ all shortcuts".to_string(),
    };

    c_palette(
        theme,
        text_input("Jump to...", query)
            .on_input(Message::QuickSwitcherQueryChanged)
            .on_submit(Message::QuickSwitcherSubmit)
            .padding(10)
            .id("quick_switcher_input")
            .style(|_, _| theme.stylesheet.input)
            .into(),
        item_column.into(),
        "quick_switcher_list",
        None,
        hint,
    )
}

// The frame of the quick switcher and the search palette: an input row, a scrolling list and a
// hint line, in a bordered box
pub fn c_palette<'a>(
    theme: &'a Theme,
    input: Element<'a, Message>,
    list: Element<'a, Message>,
    list_id: &'static str,
    on_scroll: Option<fn(scrollable::Viewport) -> Message>,
    hint: String,
) -> Element<'a, Message> {
    let mut list = scrollable(list)
        .direction(style::scrollbar())
        .style(|_, status| theme.scrollable(status))
        .id(Id::new(list_id))
        .height(Length::Fill);
    if let Some(on_scroll) = on_scroll {
        list = list.on_scroll(on_scroll);
    }

    click_area(
        container(
            column![
                container(input).padding(Padding {
                    top: 6.0,
                    bottom: 0.0,
                    left: 8.0,
                    right: 8.0
                }),
                list,
                container(text(crate::shortcuts::label(&hint).into_owned()).size(12).color(theme.colors.demo_text)).padding(Padding {
                    top: 0.0,
                    bottom: 8.0,
                    left: 14.0,
                    right: 14.0
                }),
            ]
            .spacing(6),
        )
        .width(560)
        .height(440)
        .padding(1) // Otherwise the border is bugging
        .style(|_| container::Style {
            background: Some(theme.colors.foreground.into()),
            border: Border {
                color: theme.colors.line,
                width: 1.0,
                radius: 8.into(),
            },
            ..Default::default()
        }),
    )
    .on_enter(Message::EnterCenteredOverlay)
    .on_exit(Message::ExitCenteredOverlay)
    .into()
}

// A result row of either palette, highlighted when selected
pub fn c_palette_row<'a>(
    theme: &'a Theme,
    content: impl Into<Element<'a, Message>>,
    is_selected: bool,
) -> container::Container<'a, Message> {
    container(content)
        .width(Length::Fill)
        .align_y(Vertical::Center)
        .style(move |_| container::Style {
            background: Some(if is_selected {
                theme.colors.foreground_button_nobg_selected.into()
            } else {
                theme.colors.foreground.into()
            }),
            border: border::rounded(4),
            ..Default::default()
        })
        .padding(Padding {
            top: 9.0,
            right: 8.0,
            bottom: 9.0,
            left: 8.0,
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::Chat;
    use crate::chat_list::chat_list;

    fn chat(title: &str, is_read: bool, time: &str) -> Chat {
        serde_json::from_value(serde_json::json!({
            "id": title,
            "title": title,
            "members": [],
            "isRead": is_read,
            "lastMessage": { "from": "8:orgid:someone", "originalarrivaltime": time },
        }))
        .unwrap()
    }

    fn titles(items: &[SwitcherItem]) -> Vec<&str> {
        items.iter().map(|item| item.title.as_str()).collect()
    }

    #[test]
    fn enter_goes_to_the_next_unread_not_the_open_one() {
        // "first" is open: kept with the unread ones and not yet confirmed read by Teams
        let chats = vec![
            chat("read", true, "2026-10-29T13:00:00Z"),
            chat("first", false, "2026-10-29T12:00:00Z"),
            chat("second", false, "2026-10-29T11:00:00Z"),
        ];
        let me = Profile::default();
        let users = HashMap::new();

        let list = chat_list(&chats, &[], Some("first"));
        let items = switcher_items("", &list, Some("first"), &[], &users, &me, &Aliases::new());

        assert_eq!(titles(&items), ["second", "first", "read"]);
        assert!(items[0].is_unread);
        assert!(!items[1].is_unread);
    }

    #[test]
    fn exact_alias_beats_name_matches() {
        let chats = vec![
            chat("frontend", true, "2026-10-29T13:00:00Z"),
            chat("fe team", true, "2026-10-29T12:00:00Z"),
        ];
        let me = Profile::default();
        let users = HashMap::new();
        let aliases = Aliases::from([("chat:fe team".to_string(), "f".to_string())]);

        let list = chat_list(&chats, &[], None);
        let items = switcher_items("f", &list, None, &[], &users, &me, &aliases);
        assert_eq!(titles(&items), ["fe team", "frontend"]);
        assert_eq!(items[0].alias.as_deref(), Some("f"));

        // A longer query no longer matches the alias, the names decide again
        let items = switcher_items("fr", &list, None, &[], &users, &me, &aliases);
        assert_eq!(titles(&items), ["frontend"]);
    }

    #[test]
    fn only_one_on_one_chats_share_the_person_alias() {
        let one_on_one: Chat = serde_json::from_value(serde_json::json!({
            "id": "dm",
            "isOneOnOne": true,
            "members": [{ "mri": "8:orgid:me" }, { "mri": "8:orgid:orlando" }],
        }))
        .unwrap();
        let named: Chat = serde_json::from_value(serde_json::json!({
            "id": "named",
            "title": "Design sync",
            "isOneOnOne": false,
            "members": [{ "mri": "8:orgid:me" }, { "mri": "8:orgid:orlando" }],
        }))
        .unwrap();
        let me = Profile {
            id: "me".to_string(),
            ..Profile::default()
        };
        let aliases = Aliases::from([("person:orlando".to_string(), "ita".to_string())]);

        let chats = [one_on_one, named];
        let list = chat_list(&chats, &[], None);
        let items = switcher_items("", &list, None, &[], &HashMap::new(), &me, &aliases);
        let keys: Vec<_> = items
            .iter()
            .map(|item| (item.alias_key.as_str(), item.alias.as_deref()))
            .collect();
        assert_eq!(
            keys,
            [("person:orlando", Some("ita")), ("chat:named", None)]
        );
    }

    #[test]
    fn spots_the_e_of_cmd_e() {
        assert!(is_inserted_e("gen", "gene"));
        assert!(is_inserted_e("gn", "gen"));
        assert!(is_inserted_e("", "E"));
        assert!(!is_inserted_e("gen", "genx"));
        assert!(!is_inserted_e("gen", "genee"));
        assert!(!is_inserted_e("gen", "ge"));
    }

    #[test]
    fn alias_prefix_counts_like_a_name_prefix() {
        assert_eq!(alias_score("fr", "front"), Some(3));
        assert_eq!(alias_score("front", "front"), Some(5));
        assert_eq!(alias_score("ron", "front"), None);
        assert_eq!(alias_score("", "front"), None);
    }

    #[test]
    fn ranks_prefix_then_word_then_substring_then_letters() {
        assert_eq!(match_score("ali", "Alice Smith"), Some(3));
        assert_eq!(match_score("smi", "Alice Smith"), Some(2));
        assert_eq!(match_score("ice", "Alice Smith"), Some(1));
        assert_eq!(match_score("asm", "Alice Smith"), Some(0));
        assert_eq!(match_score("xyz", "Alice Smith"), None);
        assert_eq!(match_score("gen", "# General"), Some(3));
    }
}
