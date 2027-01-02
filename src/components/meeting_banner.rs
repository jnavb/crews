use chrono::{DateTime, Local, Utc};
use iced::widget::{container, row, space, text};
use iced::{Alignment, Border, Element, Length, padding};

use crate::api::CalendarEvent;
use crate::calendar::{join_url, location, parse_graph_time, reminder_key};
use crate::widgets::click_area::click_area;
use crate::{Message, style, style::Theme};

pub const MEETING_BANNER_HEIGHT: f32 = 40.0;

// Strip under the top bar for the next meeting: green before it starts, amber once it has started
pub fn c_meeting_banner<'a>(
    theme: &'a Theme,
    event: &'a CalendarEvent,
    more: usize,
    now: DateTime<Utc>,
) -> Element<'a, Message> {
    let start = parse_graph_time(&event.start).unwrap_or(now);
    let end = parse_graph_time(&event.end).unwrap_or(start);
    let started = now >= start;

    let countdown = if started {
        let minutes = (now - start).num_minutes();
        if minutes == 0 {
            "starting now".to_string()
        } else {
            format!("started {} min ago", minutes)
        }
    } else {
        // Rounded up, so it says "in 15 min" when it appears and never "in 0 min"
        let minutes = ((start - now).num_seconds() + 59) / 60;
        format!("in {} min", minutes)
    };
    let mut when = format!(
        "{} · {}–{}",
        countdown,
        start.with_timezone(&Local).format("%H:%M"),
        end.with_timezone(&Local).format("%H:%M"),
    );
    let join = join_url(event);
    if join.is_none() {
        if let Some(location) = location(event) {
            when = format!("{} · {}", when, location);
        }
    }

    let title = event
        .subject
        .as_deref()
        .map(str::trim)
        .filter(|subject| !subject.is_empty())
        .unwrap_or("(No title)");

    let background = if started {
        theme.colors.reminder_now
    } else {
        theme.colors.reminder
    };

    let mut content = row![
        style::icon(theme, "clock.svg")
            .width(16)
            .height(16),
        text(title.to_string()).size(13).font(style::SEMIBOLD),
        text(when).size(13).color(theme.colors.demo_text),
    ]
    .spacing(10)
    .align_y(Alignment::Center);

    if more > 0 {
        content = content.push(
            container(text(format!("+{} more", more)).size(12).color(theme.colors.demo_text))
                .padding(padding::vertical(1).horizontal(8))
                .style(|_| container::Style {
                    border: Border {
                        color: theme.colors.line,
                        width: 1.0,
                        radius: 10.into(),
                    },
                    ..Default::default()
                }),
        );
    }

    content = content.push(space().width(Length::Fill));

    let key = reminder_key(event);

    if let Some(url) = join {
        content = content.push(
            click_area(
                container(text("Join").size(12).color(theme.colors.foreground).font(style::SEMIBOLD))
                .padding(padding::vertical(4).horizontal(12))
                .style(|_| container::Style {
                    background: Some(theme.colors.accent.into()),
                    border: Border {
                        radius: 6.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                }),
            )
            .interaction(iced::mouse::Interaction::Pointer)
            .on_press(Message::JoinMeeting(key.clone(), url.to_string())),
        );
    }

    content = content.push(
        click_area(
            container(text("×").size(18).color(theme.colors.demo_text))
                .width(26)
                .height(26)
                .align_x(Alignment::Center)
                .align_y(Alignment::Center),
        )
        .interaction(iced::mouse::Interaction::Pointer)
        .on_press(Message::DismissMeetingReminder(key)),
    );

    container(content)
        .width(Length::Fill)
        .height(MEETING_BANNER_HEIGHT)
        .padding(padding::left(16).right(10))
        .align_y(Alignment::Center)
        .style(move |_| container::Style {
            background: Some(background.into()),
            ..Default::default()
        })
        .into()
}
