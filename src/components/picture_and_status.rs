use chrono::{DateTime, Local, Utc};
use iced::{
    Color, Element,
    widget::{
        column, container, stack,
        svg::{Handle, Svg},
        text,
    },
};

use crate::components::toooltip::{c_tooltip_box, tooltip};
use crate::utils::day_label;
use crate::websockets::{Note, PresenceInfo};
use crate::widgets::circle::{circle, ring};
use crate::{Message, style, style::Theme, websockets::Presence};

fn svg_availible<'a>(theme: &Theme, surround: Color) -> Element<'a, Message> {
    let [r, g, b, a] = theme.colors.status_available.into_rgba8();
    let [r1, g1, b1, a1] = surround.into_rgba8();

    let svg_content = format!(
        r##"
        <svg height="100" width="100" xmlns="http://www.w3.org/2000/svg">
        	<circle r="14" cx="76" cy="76" fill="rgba({},{},{},{})" />

        	<circle r="14" cx="76" cy="76" fill="none" stroke="rgba({},{},{},{})" stroke-width="8" />
        </svg>
    	"##,
        r, g, b, a, r1, g1, b1, a1
    );

    Svg::new(Handle::from_memory(svg_content.into_bytes())).into()
}

fn svg_away<'a>(theme: &Theme, surround: Color) -> Element<'a, Message> {
    let [r, g, b, a] = theme.colors.status_away.into_rgba8();
    let [r1, g1, b1, a1] = surround.into_rgba8();

    let svg_content = format!(
        r##"
        <svg width="100" height="100" xmlns="http://www.w3.org/2000/svg">
          <circle r="14" cx="76" cy="76" fill="rgba({},{},{},{})" />

          <clipPath id="clipBottomCircle">
          	<circle r="14" cx="76" cy="76" />
          </clipPath>
          <circle r="10" cx="68" cy="68" fill="rgba({},{},{},{})" clip-path="url(#clipBottomCircle)" />

          <circle r="14" cx="76" cy="76" fill="none" stroke="rgba({},{},{},{})" stroke-width="8" />
        </svg>
    	"##,
        r, g, b, a, r1, g1, b1, a1, r1, g1, b1, a1
    );

    Svg::new(Handle::from_memory(svg_content.into_bytes())).into()
}

fn svg_busy<'a>(theme: &Theme, surround: Color) -> Element<'a, Message> {
    let [r, g, b, a] = theme.colors.status_busy.into_rgba8();
    let [r1, g1, b1, a1] = surround.into_rgba8();

    let svg_content = format!(
        r##"
        <svg width="100" height="100" xmlns="http://www.w3.org/2000/svg">
          <circle r="14" cx="76" cy="76" fill="rgba({},{},{},{})" />
          <rect x="70" y="73" width="13" height="6" fill="rgba({},{},{},{})" />
          <circle r="14" cx="76" cy="76" fill="none" stroke="rgba({},{},{},{})" stroke-width="8" />
        </svg>
    	"##,
        r, g, b, a, r1, g1, b1, a1, r1, g1, b1, a1
    );

    Svg::new(Handle::from_memory(svg_content.into_bytes())).into()
}

fn svg_offline<'a>(theme: &Theme, surround: Color) -> Element<'a, Message> {
    let [r, g, b, a] = theme.colors.status_offline.into_rgba8();
    let [r1, g1, b1, a1] = surround.into_rgba8();

    let svg_content = format!(
        r##"
        <svg height="100" width="100" xmlns="http://www.w3.org/2000/svg">
        	<circle r="14" cx="76" cy="76" fill="rgba({},{},{},{})" />
         	<circle r="14" cx="76" cy="76" fill="none" stroke="rgba({},{},{},{})" stroke-width="8" />
        </svg>
    	"##,
        r, g, b, a, r1, g1, b1, a1
    );

    Svg::new(Handle::from_memory(svg_content.into_bytes())).into()
}

// Teams' out of office badge: an arrow pointing left
fn svg_out_of_office<'a>(theme: &Theme, surround: Color) -> Element<'a, Message> {
    let [r, g, b, a] = theme.colors.status_out_of_office.into_rgba8();
    let [r1, g1, b1, a1] = surround.into_rgba8();

    let svg_content = format!(
        r##"
        <svg width="100" height="100" xmlns="http://www.w3.org/2000/svg">
          <circle r="14" cx="76" cy="76" fill="rgba({},{},{},{})" />
          <path d="M83 76 H69 M74 70 L68 76 L74 82" fill="none" stroke="rgba({},{},{},{})" stroke-width="3.5" stroke-linecap="round" stroke-linejoin="round" />
          <circle r="14" cx="76" cy="76" fill="none" stroke="rgba({},{},{},{})" stroke-width="8" />
        </svg>
    	"##,
        r, g, b, a, r1, g1, b1, a1, r1, g1, b1, a1
    );

    Svg::new(Handle::from_memory(svg_content.into_bytes())).into()
}

pub fn c_picture_and_status<'a>(
    theme: &Theme,
    picture: Element<'a, Message>,
    presence: Option<&Presence>, // If presence is unknown
    picture_size: (f32, f32),
    surround: Color, // What is behind the picture, for the gap around the badge
) -> Element<'a, Message> {
    let badge = container(stack![
        container(picture).padding(6),
        container(match status(presence) {
            Status::Available => svg_availible(theme, surround),
            Status::Busy => svg_busy(theme, surround),
            Status::Away => svg_away(theme, surround),
            Status::OutOfOffice => svg_out_of_office(theme, surround),
            Status::Offline => svg_offline(theme, surround),
        })
        .width(picture_size.0 + 12.0)
        .height(picture_size.1 + 12.0)
    ]);
    with_presence_tooltip(theme, badge, presence)
}

#[derive(Debug, PartialEq)]
enum Status {
    Available,
    Busy,
    Away,
    OutOfOffice,
    Offline,
}

fn is_out_of_office(info: &PresenceInfo) -> bool {
    info.activity.as_deref() == Some("OutOfOffice")
        || info.calendar_data.as_ref().is_some_and(|calendar| calendar.is_out_of_office)
}

// Teams' availability is the colour (Busy for InAMeeting, InAConferenceCall and the like), from a
// short fixed list; activity is only the reason, so it's the fallback when availability is missing.
// Out of office goes over it, as in Teams
fn status(presence: Option<&Presence>) -> Status {
    let Some(presence) = presence else {
        return Status::Offline;
    };
    let info = &presence.presence;
    if is_out_of_office(info) {
        return Status::OutOfOffice;
    }
    match info.availability.as_deref().or(info.activity.as_deref()) {
        Some("Available") => Status::Available,
        Some(
            "Busy" | "BusyIdle" | "DoNotDisturb" | "InACall" | "InAConferenceCall" | "InAMeeting"
            | "Presenting" | "UrgentInterruptionsOnly",
        ) => Status::Busy,
        Some("Away" | "BeRightBack" | "AvailableIdle") => Status::Away,
        _ => Status::Offline,
    }
}

// What Teams writes next to the badge: the activity, or the availability for one it doesn't name
fn status_label(info: &PresenceInfo) -> &'static str {
    if is_out_of_office(info) {
        return "Out of office";
    }
    let label = |value: &str| match value {
        "Available" => Some("Available"),
        "AvailableIdle" | "Inactive" | "Away" => Some("Away"),
        "BeRightBack" => Some("Be right back"),
        "Busy" | "BusyIdle" => Some("Busy"),
        "DoNotDisturb" => Some("Do not disturb"),
        "InACall" => Some("In a call"),
        "InAConferenceCall" => Some("In a conference call"),
        "InAMeeting" => Some("In a meeting"),
        "Presenting" => Some("Presenting"),
        "UrgentInterruptionsOnly" => Some("Urgent interruptions only"),
        "OffWork" => Some("Off work"),
        "Offline" => Some("Offline"),
        _ => None,
    };
    info.activity
        .as_deref()
        .and_then(label)
        .or(info.availability.as_deref().and_then(label))
        .unwrap_or("Status unknown")
}

// The status as the profile menu writes it
pub fn presence_label(presence: Option<&Presence>) -> &'static str {
    presence.map_or("Status unknown", |presence| status_label(&presence.presence))
}

// "Last seen" as Teams writes it: minutes and hours for today, otherwise the day and time
fn last_seen(time: DateTime<Utc>, now: DateTime<Utc>) -> String {
    let minutes = (now - time).num_minutes();
    let local = time.with_timezone(&Local);
    let today = now.with_timezone(&Local).date_naive();
    if minutes < 1 {
        "Last seen just now".to_string()
    } else if minutes < 60 {
        format!("Last seen {minutes} min ago")
    } else if local.date_naive() == today {
        format!("Last seen {} h ago", minutes / 60)
    } else {
        format!(
            "Last seen {} {}",
            day_label(local.date_naive(), today),
            local.format("%H:%M")
        )
    }
}

// A note that has expired is no longer shown in Teams
fn current_note(note: &Note, now: DateTime<Utc>) -> Option<String> {
    let expired = DateTime::parse_from_rfc3339(&note.expiry).is_ok_and(|expiry| expiry < now);
    // Out of office replies come with blank lines between every paragraph
    let mut message = String::new();
    for line in note.message.trim().lines().map(str::trim_end) {
        if !(line.is_empty() && (message.is_empty() || message.ends_with("\n\n"))) {
            message.push_str(line);
            message.push('\n');
        }
    }
    let message = message.trim_end().to_string();
    (!expired && !message.is_empty()).then_some(message)
}

// Lines of the tooltip: the status, when they were last seen unless they're around, their status
// note and their out of office reply
fn tooltip_lines(info: &PresenceInfo, now: DateTime<Utc>) -> (String, Vec<String>) {
    let mut lines = Vec::new();
    let around = matches!(info.availability.as_deref(), Some("Available" | "Busy" | "DoNotDisturb"));
    if !around
        && let Some(time) = info
            .last_active_time
            .as_deref()
            .and_then(|time| DateTime::parse_from_rfc3339(time).ok())
    {
        lines.push(last_seen(time.with_timezone(&Utc), now));
    }
    if let Some(note) = info.note.as_ref().and_then(|note| current_note(note, now)) {
        lines.push(note);
    }
    if let Some(note) = info
        .calendar_data
        .as_ref()
        .and_then(|calendar| calendar.out_of_office_note.as_ref())
        .and_then(|note| current_note(note, now))
    {
        lines.push(note);
    }
    (status_label(info).to_string(), lines)
}

// Always wrapped, known presence or not, so the tree keeps its shape
fn with_presence_tooltip<'a>(
    theme: &Theme,
    content: impl Into<Element<'a, Message>>,
    presence: Option<&Presence>,
) -> Element<'a, Message> {
    let (title, lines) = match presence {
        Some(presence) => tooltip_lines(&presence.presence, Utc::now()),
        None => ("Status unknown".to_string(), Vec::new()),
    };
    let dimmed = theme.colors.demo_text;
    let body = column![text(title).font(style::SEMIBOLD)]
    .extend(lines.into_iter().map(|line| {
        text(line)
            .wrapping(text::Wrapping::WordOrGlyph)
            .color(dimmed)
            .into()
    }))
    .spacing(4);
    tooltip(content, c_tooltip_box(theme, body, 320.0), tooltip::Position::Bottom)
        .gap(4)
        .into()
}

fn presence_color(theme: &Theme, presence: Option<&Presence>) -> Color {
    match status(presence) {
        Status::Available => theme.colors.status_available,
        Status::Busy => theme.colors.status_busy,
        Status::Away => theme.colors.status_away,
        Status::OutOfOffice => theme.colors.status_out_of_office,
        Status::Offline => theme.colors.status_offline,
    }
}

// Slack style status dot, used in place of a profile picture
pub fn c_presence_dot<'a>(theme: &Theme, presence: Option<&Presence>) -> Element<'a, Message> {
    let color = presence_color(theme, presence);
    // Offline also has another shape, not only another color
    let dot = if status(presence) == Status::Offline { ring(4.5, 1.75, color) } else { circle(4.5, color) };
    with_presence_tooltip(theme, dot, presence)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::websockets::CalendarData;

    fn presence(availability: &str, activity: &str) -> Presence {
        Presence {
            presence: PresenceInfo {
                availability: Some(availability.to_string()),
                activity: Some(activity.to_string()),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    #[test]
    fn the_colour_comes_from_availability() {
        assert_eq!(status(Some(&presence("Busy", "InAMeeting"))), Status::Busy);
        assert_eq!(status(Some(&presence("Busy", "SomethingNew"))), Status::Busy);
        assert_eq!(status(Some(&presence("AvailableIdle", "Inactive"))), Status::Away);
        assert_eq!(status(Some(&presence("Offline", "OffWork"))), Status::Offline);
        assert_eq!(status(None), Status::Offline);
    }

    #[test]
    fn out_of_office_goes_over_availability() {
        assert_eq!(status(Some(&presence("Away", "OutOfOffice"))), Status::OutOfOffice);
        let mut away = presence("Away", "Away");
        away.presence.calendar_data = Some(CalendarData {
            is_out_of_office: true,
            out_of_office_note: None,
        });
        assert_eq!(status(Some(&away)), Status::OutOfOffice);
        assert_eq!(status_label(&away.presence), "Out of office");
        assert_eq!(status_label(&presence("Busy", "InAMeeting").presence), "In a meeting");
    }

    #[test]
    fn notes_drop_blank_runs_and_expire() {
        let now = Utc::now();
        let note = Note {
            message: "\n\nHello,\n\n\n\nI am out.\n\nBest regards,\n".to_string(),
            expiry: "9999-12-31T23:59:59.9999999Z".to_string(),
            ..Default::default()
        };
        assert_eq!(current_note(&note, now).as_deref(), Some("Hello,\n\nI am out.\n\nBest regards,"));
        let expired = Note {
            expiry: "2000-01-01T00:00:00Z".to_string(),
            ..note
        };
        assert_eq!(current_note(&expired, now), None);
    }
}
