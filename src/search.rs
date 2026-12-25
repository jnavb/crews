// Message search, the Cmd+F palette: the typed text and its chips ("in: # general",
// "from: John Doe"), the KQL Substrate search takes for them, and the recent answers kept so
// removing a chip or a letter doesn't ask again.

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use chrono::{DateTime, Datelike, Local, NaiveDate};
use iced::advanced::widget::operation::{Operation, Outcome, Scrollable};
use iced::task::Handle;
use iced::widget::Id;
use iced::widget::operation::{AbsoluteOffset, scroll_to};
use iced::{Rectangle, Task, Vector};

use crate::aliases::Aliases;
use crate::api::{Chat, Profile, SearchPage, SearchSource, Team};
use crate::chat_list::ChatList;
use crate::components::quick_switcher::{match_score, switcher_items};
use crate::org_boundary;
use crate::pages::page_chat::get_chat_title;
use crate::{Message, NavTarget};

pub const PAGE_SIZE: usize = 25;
// Past this the query needs narrowing, not more scrolling
pub const MAX_HITS: usize = 200;
pub const DEBOUNCE: Duration = Duration::from_millis(300);
const MAX_SUGGESTIONS: usize = 30;
const CACHE_SIZE: usize = 20;
const CACHE_TTL: Duration = Duration::from_secs(120);
const SNIPPET_CHARS: usize = 180;

#[derive(Debug, Clone, PartialEq)]
pub enum Chip {
    In { thread_id: String, label: String }, // A chat or channel
    From { address: String, name: String },
}

impl Chip {
    pub fn label(&self) -> String {
        match self {
            Chip::In { label, .. } => format!("in: {label}"),
            Chip::From { name, .. } => format!("from: {name}"),
        }
    }

    fn kind(&self) -> ChipKind {
        match self {
            Chip::In { .. } => ChipKind::In,
            Chip::From { .. } => ChipKind::From,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ChipKind {
    In,
    From,
}

// A chat, channel or person to turn into a chip, listed while "in:" or "from:" is typed
#[derive(Debug, Clone)]
pub struct Suggestion {
    pub chip: Chip,
    pub detail: String,
}

#[derive(Debug, Default)]
pub struct SearchState {
    pub text: String,
    pub chips: Vec<Chip>,
    pub selected: usize,
    pub hits: Vec<SearchSource>,
    // Each hit's text without markup, made once per page since the view runs every frame
    pub snippets: Vec<String>,
    pub total: u64,
    pub more: bool,
    pub kql: Option<String>, // What the hits are for
    pub loading: bool,
    pub error: Option<String>,
    // Bumped on every change of the query, answers for an older one are dropped
    pub generation: u64,
    pub debounce: Option<Handle>,
    pub request: Option<Handle>,
    // The arrows moved the list last, with a relative snap that would stay near the end as pages
    // come in, so the selection asks for more instead of the scroll position
    pub keyboard_scrolled: bool,
}

impl SearchState {
    pub fn new(scope: Option<Chip>) -> Self {
        SearchState {
            chips: scope.into_iter().collect(),
            ..Default::default()
        }
    }

    // The KQL to send, None when there is nothing worth asking yet. While suggestions for an
    // "in:" or "from:" are listed, that part is a chip being picked and is left out; with nothing
    // to pick it is searched as typed.
    pub fn query(&self, picking_chip: bool) -> Option<String> {
        let text = match pending_chip(&self.text) {
            Some((_, start, _)) if picking_chip => &self.text[..start],
            _ => &self.text,
        };
        // Chips alone ask nothing, a letter is enough within them, two without
        let typed = text.trim().chars().count();
        let worth_asking = typed >= 2 || (typed == 1 && !self.chips.is_empty());
        worth_asking.then(|| to_kql(text, &self.chips))
    }

    // Replaces the "in:…" or "from:…" being typed with the chip, one chip of each kind
    pub fn add_chip(&mut self, chip: Chip) {
        if let Some((_, start, _)) = pending_chip(&self.text) {
            self.text.truncate(start);
        }
        self.chips.retain(|existing| existing.kind() != chip.kind());
        self.chips.push(chip);
        self.selected = 0;
    }

    pub fn show_page(&mut self, kql: String, offset: usize, page: SearchPage) {
        if offset == 0 {
            self.hits.clear();
            self.snippets.clear();
            self.selected = 0;
        }
        self.snippets.extend(page.hits.iter().map(snippet));
        self.hits.extend(page.hits);
        self.total = page.total;
        self.more = page.more && self.hits.len() < MAX_HITS;
        self.kql = Some(kql);
        self.loading = false;
        self.error = None;
    }

    pub fn clear_hits(&mut self) {
        self.hits.clear();
        self.snippets.clear();
        self.total = 0;
        self.more = false;
        self.kql = None;
        self.loading = false;
        self.error = None;
    }
}

// Recent answers, kept across openings of the palette so searching again asks nothing
#[derive(Debug, Default)]
pub struct SearchCache {
    pages: VecDeque<(String, usize, Instant, SearchPage)>, // KQL, offset, when, page
    // Teams asked to wait (429 or 503), nothing is sent before this
    paused_until: Option<Instant>,
}

impl SearchCache {
    pub fn cached(&self, kql: &str, offset: usize) -> Option<SearchPage> {
        self.pages
            .iter()
            .find(|(q, o, at, _)| q == kql && *o == offset && at.elapsed() < CACHE_TTL)
            .map(|(_, _, _, page)| page.clone())
    }

    pub fn remember(&mut self, kql: String, offset: usize, page: SearchPage) {
        self.pages.retain(|(q, o, _, _)| !(*q == kql && *o == offset));
        self.pages.push_front((kql, offset, Instant::now(), page));
        self.pages.truncate(CACHE_SIZE);
    }

    pub fn pause(&mut self, wait: Duration) {
        self.paused_until = Some(Instant::now() + wait);
    }

    // How long until searching is allowed again, None when it is
    pub fn wait(&self) -> Option<Duration> {
        self.paused_until
            .map(|until| until.saturating_duration_since(Instant::now()))
            .filter(|wait| !wait.is_zero())
    }
}

#[derive(Debug, Clone)]
pub enum SearchFailure {
    Throttled(Duration), // How long Teams asked to wait
    Other(String),
}

// The "in:" or "from:" the text ends with: its kind, where it starts and what follows it so far
pub fn pending_chip(text: &str) -> Option<(ChipKind, usize, &str)> {
    let starts_token = |index: usize| index == 0 || text[..index].ends_with(' ');
    [("in:", ChipKind::In), ("from:", ChipKind::From)]
        .into_iter()
        .filter_map(|(prefix, kind)| {
            let start = text
                .match_indices(prefix)
                .map(|(i, _)| i)
                .filter(|i| starts_token(*i))
                .last()?;
            Some((kind, start, &text[start + prefix.len()..]))
        })
        .max_by_key(|(_, start, _)| *start)
        // A name is a few words at most, anything longer is a query that mentions "in:"
        .filter(|(_, _, partial)| partial.split_whitespace().count() <= 3)
}

pub fn suggestions(
    kind: ChipKind,
    partial: &str,
    chat_list: &ChatList,
    teams: &[Team],
    users: &HashMap<String, Profile>,
    me: &Profile,
    aliases: &Aliases,
) -> Vec<Suggestion> {
    match kind {
        ChipKind::In => switcher_items(partial, chat_list, None, teams, users, me, aliases)
            .into_iter()
            .filter_map(|item| {
                let thread_id = match item.target {
                    NavTarget::Chat(id) => id,
                    NavTarget::Channel(_, id) | NavTarget::ChannelInChats(_, id) => id,
                    // A person with no chat yet has nothing to search
                    NavTarget::Person(_) | NavTarget::Activity => return None,
                };
                Some(Suggestion {
                    chip: Chip::In {
                        thread_id,
                        label: item.title,
                    },
                    detail: item.detail,
                })
            })
            .take(MAX_SUGGESTIONS)
            .collect(),
        ChipKind::From => {
            let query = partial.trim().to_lowercase();
            if query.is_empty() {
                return vec![];
            }
            let mut people: Vec<_> = users
                .values()
                .chain(std::iter::once(me))
                .filter(|profile| {
                    profile.id == me.id
                        || (profile.surname.is_some() && !org_boundary::is_outside_guest(profile))
                })
                .filter_map(|profile| {
                    let name = profile.display_name.clone()?;
                    let address = profile.mail.clone().or(profile.user_principal_name.clone())?;
                    Some((match_score(&query, &name)?, name, address, profile.id == me.id))
                })
                .collect();
            people.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
            people.dedup_by(|a, b| a.2 == b.2);

            people
                .into_iter()
                .take(MAX_SUGGESTIONS)
                .map(|(_, name, address, is_me)| Suggestion {
                    detail: if is_me { "You".to_string() } else { address.clone() },
                    chip: Chip::From { address, name },
                })
                .collect()
        }
    }
}

// The open chat or channel as a chip, what Cmd+F starts with
pub fn scope_chip(
    thread_id: &str,
    chats: &[Chat],
    teams: &[Team],
    me: &Profile,
    users: &HashMap<String, Profile>,
) -> Option<Chip> {
    let label = if let Some(chat) = chats.iter().find(|chat| chat.id == thread_id) {
        get_chat_title(chat, &me.id, users)
    } else {
        let channel = teams
            .iter()
            .flat_map(|team| &team.channels)
            .find(|channel| channel.id == thread_id)?;
        format!("# {}", channel.display_name)
    };
    Some(Chip::In {
        thread_id: thread_id.to_string(),
        label,
    })
}

// Slack's date and attachment modifiers in Substrate's words, the rest as typed
fn translate_term(term: &str) -> String {
    let lower = term.to_lowercase();
    if let Some(date) = lower.strip_prefix("after:") {
        format!("received>={date}")
    } else if let Some(date) = lower.strip_prefix("before:") {
        format!("received<{date}")
    } else if let Some(date) = lower.strip_prefix("on:") {
        format!("received={date}")
    } else if lower == "has:file" || lower == "has:attachment" {
        "hasattachment:true".to_string()
    } else {
        term.to_string()
    }
}

pub fn to_kql(text: &str, chips: &[Chip]) -> String {
    let mut terms: Vec<String> = text.split_whitespace().map(translate_term).collect();
    for chip in chips {
        terms.push(match chip {
            Chip::In { thread_id, .. } => format!("ClientThreadId:\"{}\"", thread_id.replace('"', "")),
            Chip::From { address, .. } => format!("from:{}", address.replace(['"', ' '], "")),
        });
    }
    if terms.is_empty() {
        terms.push("*".to_string());
    }
    terms.join(" ")
}

// The words to bold in the snippets: the typed text without modifiers or operators
pub fn highlight_terms(text: &str) -> Vec<String> {
    text.split_whitespace()
        .filter(|term| !term.contains(':') && !matches!(*term, "AND" | "OR" | "NOT"))
        .map(|term| term.trim_matches(|c: char| c == '"' || c == '*').to_lowercase())
        .filter(|term| term.chars().count() >= 2)
        .collect()
}

// The snippet as runs of plain and matching text
pub fn highlight(snippet: &str, terms: &[String]) -> Vec<(String, bool)> {
    let chars: Vec<char> = snippet.chars().collect();
    let lower: Vec<char> = chars
        .iter()
        .map(|c| c.to_lowercase().next().unwrap_or(*c))
        .collect();
    let terms: Vec<Vec<char>> = terms
        .iter()
        .filter(|term| !term.is_empty())
        .map(|term| term.chars().collect())
        .collect();

    let mut is_match = vec![false; chars.len()];
    for term in &terms {
        for start in 0..chars.len().saturating_sub(term.len() - 1) {
            if lower[start..start + term.len()] == term[..] {
                is_match[start..start + term.len()].fill(true);
            }
        }
    }

    let mut runs: Vec<(String, bool)> = vec![];
    for (c, matched) in chars.into_iter().zip(is_match) {
        match runs.last_mut() {
            Some((run, run_matched)) if *run_matched == matched => run.push(c),
            _ => runs.push((c.to_string(), matched)),
        }
    }
    runs
}

// The hit's text without its markup, on one line and cut short
pub fn snippet(hit: &SearchSource) -> String {
    let preview = hit.preview.as_deref().unwrap_or_default();
    let text = crate::parsing::get_html_preview(preview);
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() > SNIPPET_CHARS {
        format!(
            "{}…",
            text.chars().take(SNIPPET_CHARS).collect::<String>().trim_end()
        )
    } else {
        text
    }
}

pub fn sender(hit: &SearchSource, me: &Profile) -> String {
    let address = hit
        .from
        .as_ref()
        .and_then(|from| from.email_address.address.as_deref());
    // Exchange doesn't keep an address's case
    let is_me = address.is_some_and(|address| {
        [me.mail.as_deref(), me.user_principal_name.as_deref()]
            .into_iter()
            .flatten()
            .any(|mine| mine.eq_ignore_ascii_case(address))
    });
    if is_me {
        return "You".to_string();
    }
    hit.from
        .as_ref()
        .and_then(|from| from.email_address.name.clone())
        .unwrap_or_else(|| "Unknown".to_string())
}

// Where the hit was posted: the chat's title, or the channel and its team
pub fn place(hit: &SearchSource, chats: &[Chat], me: &Profile, users: &HashMap<String, Profile>) -> String {
    if let Some(channel) = &hit.channel_name {
        return match &hit.team_name {
            Some(team) => format!("# {channel} · {team}"),
            None => format!("# {channel}"),
        };
    }
    hit.client_thread_id
        .as_deref()
        .and_then(|id| chats.iter().find(|chat| chat.id == id))
        .map(|chat| get_chat_title(chat, &me.id, users))
        .unwrap_or_else(|| participants(hit, me))
}

// A chat Crews doesn't list, named by who is in it like an untitled chat: everyone but me
fn participants(hit: &SearchSource, me: &Profile) -> String {
    let sender = hit
        .from
        .as_ref()
        .and_then(|from| from.email_address.name.as_deref());
    let mut names: Vec<&str> = vec![];
    for name in hit
        .display_to
        .as_deref()
        .unwrap_or_default()
        .split(';')
        .chain(sender)
    {
        let name = name.trim();
        if !name.is_empty() && Some(name) != me.display_name.as_deref() && !names.contains(&name) {
            names.push(name);
        }
    }
    match names.len() {
        0 => "Chat".to_string(),
        1..=3 => names.join(", "),
        n => format!("{} +{}", names[..3].join(", "), n - 3),
    }
}

// "14:03" today, then "Yesterday", the weekday this week, "27 Oct" this year, "27 Oct 2025"
pub fn when(hit: &SearchSource, today: NaiveDate) -> String {
    let Some(time) = hit
        .date_time_received
        .as_deref()
        .and_then(|time| DateTime::parse_from_rfc3339(time).ok())
        .map(|time| time.with_timezone(&Local))
    else {
        return String::new();
    };
    let day = time.date_naive();
    match (today - day).num_days() {
        0 => time.format("%H:%M").to_string(),
        1 => "Yesterday".to_string(),
        2..=6 => day.format("%A").to_string(),
        _ if day.year() == today.year() => day.format("%-d %b").to_string(),
        _ => day.format("%-d %b %Y").to_string(),
    }
}

// Where Enter on a hit goes, None for a chat or channel Crews doesn't know
pub fn target(hit: &SearchSource, chats: &[Chat], teams: &[Team]) -> Option<NavTarget> {
    let thread_id = hit.client_thread_id.as_deref()?;
    if chats.iter().any(|chat| chat.id == thread_id) {
        return Some(NavTarget::Chat(thread_id.to_string()));
    }
    teams
        .iter()
        .find(|team| team.channels.iter().any(|channel| channel.id == thread_id))
        .map(|team| NavTarget::ChannelInChats(team.id.clone(), thread_id.to_string()))
}

// The hit in Teams itself, for a chat or channel Crews doesn't list: the link Teams' own "Copy
// link" makes. A channel link names its team and channel, and the team's group and tenant when
// Crews knows the team.
pub fn teams_link(hit: &SearchSource, teams: &[Team]) -> Option<String> {
    let thread_id = hit.client_thread_id.as_deref()?;
    let message_id = message_id(hit)?;
    let base = format!("https://teams.microsoft.com/l/message/{thread_id}/{message_id}");
    let Some(channel) = &hit.channel_name else {
        return Some(format!("{base}?context=%7B%22contextType%22%3A%22chat%22%7D"));
    };

    let mut query = vec![
        ("parentMessageId", message_id.clone()),
        ("channelName", channel.clone()),
    ];
    if let Some(team_name) = &hit.team_name {
        query.push(("teamName", team_name.clone()));
    }
    let team = hit
        .extensions
        .as_ref()
        .and_then(|extensions| extensions.team_id.as_deref())
        .and_then(|team_id| teams.iter().find(|team| team.id == team_id));
    if let Some(team) = team {
        query.push(("groupId", team.team_site_information.group_id.clone()));
        if let Some(tenant_id) = &team.tenant_id {
            query.push(("tenantId", tenant_id.clone()));
        }
    }
    let query = query
        .into_iter()
        .map(|(key, value)| format!("{key}={}", urlencoding::encode(&value)))
        .collect::<Vec<_>>()
        .join("&");
    Some(format!("{base}?{query}"))
}

// The message a chat hit is, or the first post of a channel hit's thread
pub fn message_id(hit: &SearchSource) -> Option<String> {
    hit.client_conversation_id
        .as_deref()?
        .split_once(";messageid=")
        .map(|(_, id)| id.to_string())
}

// The message a search result opened carries this id, see c_chat_message
pub const HIGHLIGHT_ID: &str = "search_highlight";
// Both are anchored at the bottom
const CHAT_SCROLLABLE: &str = "conversation_column";
const CHANNEL_SCROLLABLE: &str = "channel_column";

// Scrolls the highlighted message to a third down the conversation, or to the newest messages
// when it isn't loaded. iced has no scrolling to a widget, so an operation measures where it is.
pub fn scroll_to_hit() -> Task<Message> {
    iced::advanced::widget::operate(FindHighlight::default()).then(|found| match found {
        Some((scrollable, offset)) => Task::batch([
            scroll_to(
                Id::new(scrollable),
                AbsoluteOffset {
                    x: None,
                    y: Some(offset),
                },
            ),
            Task::done(Message::SearchHitShown),
        ]),
        None => crate::snap_to_latest(),
    })
}

#[derive(Default)]
struct FindHighlight {
    message: Option<Rectangle>,
    scrollables: Vec<(&'static str, Rectangle, Rectangle)>, // Id, bounds, content bounds
}

impl Operation<Option<(&'static str, f32)>> for FindHighlight {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<Option<(&'static str, f32)>>)) {
        operate(self);
    }

    fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
        if id == Some(&Id::new(HIGHLIGHT_ID)) {
            self.message = Some(bounds);
        }
    }

    fn scrollable(
        &mut self,
        id: Option<&Id>,
        bounds: Rectangle,
        content_bounds: Rectangle,
        _translation: Vector,
        _state: &mut dyn Scrollable,
    ) {
        for name in [CHAT_SCROLLABLE, CHANNEL_SCROLLABLE] {
            if id == Some(&Id::new(name)) {
                self.scrollables.push((name, bounds, content_bounds));
            }
        }
    }

    fn finish(&self) -> Outcome<Option<(&'static str, f32)>> {
        Outcome::Some(self.message.and_then(|message| {
            let (name, bounds, content) = self
                .scrollables
                .iter()
                .find(|(_, _, content)| message.y >= content.y && message.y <= content.y + content.height)?;
            Some((
                *name,
                hit_offset(
                    message.y - content.y,
                    bounds.height,
                    content.height,
                ),
            ))
        }))
    }
}

// The scroll offset that puts content at `y` a third down the viewport, counted from the bottom
fn hit_offset(y: f32, viewport: f32, content: f32) -> f32 {
    let max = (content - viewport).max(0.0);
    let from_top = (y - viewport / 3.0).clamp(0.0, max);
    max - from_top
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chip_in(id: &str) -> Chip {
        Chip::In {
            thread_id: id.to_string(),
            label: "General".to_string(),
        }
    }

    fn chip_from(address: &str) -> Chip {
        Chip::From {
            address: address.to_string(),
            name: "John Doe".to_string(),
        }
    }

    #[test]
    fn chips_become_kql_next_to_the_text() {
        assert_eq!(to_kql("release notes", &[]), "release notes");
        assert_eq!(
            to_kql(
                "release",
                &[chip_in("19:abc@thread.tacv2"), chip_from("john@example.com")]
            ),
            "release ClientThreadId:\"19:abc@thread.tacv2\" from:john@example.com"
        );
        assert_eq!(
            to_kql("", &[chip_in("19:abc@unq.gbl.spaces")]),
            "ClientThreadId:\"19:abc@unq.gbl.spaces\""
        );
        assert_eq!(to_kql("  ", &[]), "*");
    }

    #[test]
    fn slack_modifiers_are_translated() {
        assert_eq!(
            to_kql("deploy after:2026-10-01 before:2026-10-20 has:file", &[]),
            "deploy received>=2026-10-01 received<2026-10-20 hasattachment:true"
        );
        assert_eq!(
            to_kql("on:2026-10-01 \"exact phrase\"", &[]),
            "received=2026-10-01 \"exact phrase\""
        );
    }

    #[test]
    fn chip_values_cannot_break_out_of_their_term() {
        assert_eq!(to_kql("", &[chip_in("19:a\"b")]), "ClientThreadId:\"19:ab\"");
        assert_eq!(to_kql("", &[chip_from("a b@x.com")]), "from:ab@x.com");
    }

    #[test]
    fn spots_the_chip_being_typed() {
        assert_eq!(pending_chip("in:"), Some((ChipKind::In, 0, "")));
        assert_eq!(pending_chip("release from:jo"), Some((ChipKind::From, 8, "jo")));
        assert_eq!(pending_chip("from:john in:gen"), Some((ChipKind::In, 10, "gen")));
        assert_eq!(
            pending_chip("from:John Doe"),
            Some((ChipKind::From, 0, "John Doe"))
        );
        // Inside a word, or followed by a whole sentence, it's just text
        assert_eq!(pending_chip("login:"), None);
        assert_eq!(pending_chip("in: this case we should ship it"), None);
        assert_eq!(pending_chip("release"), None);
    }

    #[test]
    fn the_chip_being_typed_is_left_out_of_the_query() {
        let mut state = SearchState::new(None);
        state.text = "release from:jo".to_string();
        assert_eq!(state.query(true).as_deref(), Some("release"));

        state.text = "r".to_string();
        assert_eq!(state.query(true), None);

        // A chip alone asks nothing until something is typed, then one letter is enough
        let mut state = SearchState::new(Some(chip_in("19:x")));
        state.text = "  ".to_string();
        assert_eq!(state.query(true), None);
        state.text = "in:".to_string();
        assert_eq!(state.query(true), None);
        state.text = "r".to_string();
        assert_eq!(state.query(true).as_deref(), Some("r ClientThreadId:\"19:x\""));
    }

    #[test]
    fn an_in_or_from_nothing_matches_is_searched_as_typed() {
        let mut state = SearchState::new(None);
        state.text = "release from:someone@partner.com".to_string();
        assert_eq!(
            state.query(false).as_deref(),
            Some("release from:someone@partner.com")
        );
        state.text = "meet in: 5 minutes".to_string();
        assert_eq!(state.query(false).as_deref(), Some("meet in: 5 minutes"));
    }

    #[test]
    fn i_am_you_whatever_the_case_of_my_address() {
        let me = Profile {
            mail: Some("Marta.Morales@Example.com".to_string()),
            ..Profile::default()
        };
        let hit: SearchSource = serde_json::from_value(serde_json::json!({
            "From": { "EmailAddress": { "Name": "Marta Morales", "Address": "marta.morales@example.com" } },
        }))
        .unwrap();
        assert_eq!(sender(&hit, &me), "You");
        assert_eq!(sender(&hit, &Profile::default()), "Marta Morales");
    }

    #[test]
    fn picking_a_suggestion_replaces_the_typed_chip_and_its_kind() {
        let mut state = SearchState::new(Some(chip_in("19:old")));
        state.text = "release in:gen".to_string();
        state.add_chip(chip_in("19:new"));
        assert_eq!(state.text, "release ");
        assert_eq!(state.chips, [chip_in("19:new")]);

        state.text.push_str("from:jo");
        state.add_chip(chip_from("jo@x.com"));
        assert_eq!(state.chips, [chip_in("19:new"), chip_from("jo@x.com")]);
    }

    #[test]
    fn cache_answers_the_same_query_and_offset() {
        let mut cache = SearchCache::default();
        let page = SearchPage {
            total: 3,
            ..Default::default()
        };
        cache.remember("release".to_string(), 0, page.clone());
        assert_eq!(cache.cached("release", 0), Some(page));
        assert_eq!(cache.cached("release", 25), None);
        assert_eq!(cache.cached("releases", 0), None);
    }

    #[test]
    fn a_pause_lasts_as_long_as_teams_asked() {
        let mut cache = SearchCache::default();
        assert_eq!(cache.wait(), None);
        cache.pause(Duration::from_secs(30));
        assert!(cache.wait().is_some_and(|wait| wait > Duration::from_secs(29)));
        cache.pause(Duration::ZERO);
        assert_eq!(cache.wait(), None);
    }

    #[test]
    fn highlights_every_typed_word_case_insensitively() {
        let terms = highlight_terms("Release notes from:x has:file AND");
        assert_eq!(terms, ["release", "notes"]);
        assert_eq!(
            highlight("The release Notes are in", &terms),
            [
                ("The ".to_string(), false),
                ("release".to_string(), true),
                (" ".to_string(), false),
                ("Notes".to_string(), true),
                (" are in".to_string(), false),
            ]
        );
        assert_eq!(highlight("no match", &terms), [("no match".to_string(), false)]);
        assert_eq!(highlight("", &terms), []);
        // An empty term matches nothing instead of panicking
        assert_eq!(highlight("abc", &["".to_string()]), [("abc".to_string(), false)]);
    }

    #[test]
    fn the_hit_lands_a_third_down() {
        // 1000 tall content in a 300 tall viewport, the message 500 down
        assert_eq!(hit_offset(500.0, 300.0, 1000.0), 300.0);
        // Near either end it stops at the edge
        assert_eq!(hit_offset(50.0, 300.0, 1000.0), 700.0);
        assert_eq!(hit_offset(990.0, 300.0, 1000.0), 0.0);
        // Everything fits, nothing to scroll
        assert_eq!(hit_offset(100.0, 300.0, 200.0), 0.0);
    }

    #[test]
    fn an_unknown_chat_is_named_by_its_people_but_me() {
        let me = Profile {
            display_name: Some("Me Myself".to_string()),
            ..Profile::default()
        };
        let hit = |display_to: &str, sender: &str| -> SearchSource {
            serde_json::from_value(serde_json::json!({
                "DisplayTo": display_to,
                "From": { "EmailAddress": { "Name": sender } },
            }))
            .unwrap()
        };
        // One-on-one, either of us wrote it
        assert_eq!(
            place(&hit("Me Myself", "Ana Ruiz"), &[], &me, &HashMap::new()),
            "Ana Ruiz"
        );
        assert_eq!(
            place(&hit("Ana Ruiz", "Me Myself"), &[], &me, &HashMap::new()),
            "Ana Ruiz"
        );
        // A group, the sender counted once
        assert_eq!(
            place(
                &hit("Me Myself; Bo Li; Cy Ng; Di Fox; Ana Ruiz", "Ana Ruiz"),
                &[],
                &me,
                &HashMap::new()
            ),
            "Bo Li, Cy Ng, Di Fox +1"
        );
        assert_eq!(place(&hit("", "Me Myself"), &[], &me, &HashMap::new()), "Chat");
    }

    #[test]
    fn a_hit_crews_cant_open_links_to_teams() {
        let chat_hit: SearchSource = serde_json::from_value(serde_json::json!({
            "ClientConversationId": "19:abc@unq.gbl.spaces;messageid=1761234567890",
            "ClientThreadId": "19:abc@unq.gbl.spaces",
        }))
        .unwrap();
        assert_eq!(
            teams_link(&chat_hit, &[]).as_deref(),
            Some(
                "https://teams.microsoft.com/l/message/19:abc@unq.gbl.spaces/1761234567890\
                 ?context=%7B%22contextType%22%3A%22chat%22%7D"
            )
        );

        let channel_hit = |team_id: &str| -> SearchSource {
            serde_json::from_value(serde_json::json!({
                "ClientConversationId": "19:chan@thread.tacv2;messageid=1700000000000",
                "ClientThreadId": "19:chan@thread.tacv2",
                "ChannelName": "Release & QA",
                "TeamName": "Core",
                "Extensions": { "SkypeSpaces_ConversationPost_Extension_SkypeGroupId": team_id },
            }))
            .unwrap()
        };
        let base = "https://teams.microsoft.com/l/message/19:chan@thread.tacv2/1700000000000\
                    ?parentMessageId=1700000000000&channelName=Release%20%26%20QA&teamName=Core";
        // A team Crews doesn't know: no group or tenant
        assert_eq!(
            teams_link(&channel_hit("19:team@thread.tacv2"), &[]).as_deref(),
            Some(base)
        );

        let team: Team = serde_json::from_value(serde_json::json!({
            "id": "19:team@thread.tacv2",
            "channels": [],
            "teamSiteInformation": { "groupId": "group-guid" },
            "displayName": "Core",
            "pictureETag": null,
            "tenantId": "tenant-guid",
        }))
        .unwrap();
        assert_eq!(
            teams_link(&channel_hit("19:team@thread.tacv2"), &[team]),
            Some(format!("{base}&groupId=group-guid&tenantId=tenant-guid"))
        );

        // No message id, no link
        let no_id: SearchSource =
            serde_json::from_value(serde_json::json!({ "ClientThreadId": "19:abc@unq.gbl.spaces" })).unwrap();
        assert_eq!(teams_link(&no_id, &[]), None);
    }

    #[test]
    fn message_id_comes_from_the_conversation_id() {
        let hit: SearchSource = serde_json::from_value(serde_json::json!({
            "ClientConversationId": "19:abc@unq.gbl.spaces;messageid=1761234567890",
            "ClientThreadId": "19:abc@unq.gbl.spaces",
        }))
        .unwrap();
        assert_eq!(message_id(&hit).as_deref(), Some("1761234567890"));

        let chat: Chat =
            serde_json::from_value(serde_json::json!({ "id": "19:abc@unq.gbl.spaces", "members": [] }))
                .unwrap();
        assert!(
            matches!(target(&hit, &[chat], &[]), Some(NavTarget::Chat(id)) if id == "19:abc@unq.gbl.spaces")
        );
        assert!(target(&hit, &[], &[]).is_none());
    }
}
