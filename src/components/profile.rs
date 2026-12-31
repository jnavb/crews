use std::collections::HashMap;

use iced::alignment::Vertical;
use crate::widgets::circle::circle;
use crate::widgets::click_area::click_area;
use iced::widget::{Column, column, container, row, space, text};
use iced::{Border, Color, Element, Padding, border};

use crate::Message;
use crate::api::Profile;
use crate::components::cached_image::c_person_picture;
use crate::components::picture_and_status::{c_picture_and_status, c_presence_dot, presence_label};
use crate::my_status::Choice;
use crate::websockets::Presence;
use crate::style;

fn choice_color(theme: &style::Theme, choice: Choice) -> Option<Color> {
    match choice {
        Choice::Available => Some(theme.colors.status_available),
        Choice::Busy | Choice::DoNotDisturb => Some(theme.colors.status_busy),
        Choice::BeRightBack | Choice::Away => Some(theme.colors.status_away),
        Choice::Offline => Some(theme.colors.status_offline),
        Choice::Reset => None,
    }
}

// The choices under the status row while it's open
fn c_status_choices<'a>(theme: &'a style::Theme) -> Element<'a, Message> {
    let mut choices = Column::new().spacing(2).padding(Padding::from([2, 4]));
    for choice in Choice::ALL {
        let dot: Element<'a, Message> = match choice_color(theme, choice) {
            Some(color) => circle(4.5, color).into(),
            None => space().width(9).into(),
        };
        choices = choices.push(
            click_area(
                container(row![dot, text(choice.label())].spacing(8).align_y(Vertical::Center))
                    .padding(Padding::from([3, 4]))
                    .width(148),
            )
            .on_press(Message::SetStatus(choice))
            .interaction(iced::mouse::Interaction::Pointer),
        );
    }
    choices.into()
}

pub fn c_profile<'a>(
    theme: &'a style::Theme,
    me: &Profile,
    user_presences: &'a HashMap<String, Presence>,
    show_status_menu: bool,
) -> Element<'a, Message> {
    let identifier = me.id.clone().replace(":", "");

    let user_picture_profile = c_person_picture(
        identifier.clone(),
        Message::FetchUserImage(
            identifier,
            me.id.clone(),
            me.display_name.as_ref().unwrap_or(&"".to_string()).clone(),
        ),
        31.0,
    );

    // Presences are keyed by MRI
    let presence = user_presences.get(&format!("8:orgid:{}", me.id));

    click_area(
        container(
            column![
                row![
                    c_picture_and_status(theme, user_picture_profile, presence, (31.0, 31.0), theme.colors.foreground),
                    column![
                        text(me.display_name.clone().unwrap_or("".to_string())).font(style::SEMIBOLD),
                        text(me.job_title.clone().unwrap_or("".to_string()))
                            .size(14)
                            .color(theme.colors.demo_text)
                    ]
                ]
                .align_y(Vertical::Center)
                .spacing(6),
                container(
                    click_area(
                        container(
                            row![
                                c_presence_dot(theme, presence),
                                text(presence_label(presence)),
                                space().width(iced::Length::Fill),
                                style::icon(theme, "chevron-right.svg")
                                    .width(19)
                                    .height(19)
                            ]
                            .spacing(8)
                            .align_y(Vertical::Center)
                            .width(148)
                        )
                        .padding(5)
                        .style(move |_| {
                            container::Style {
                                background: Some(theme.colors.background_button.into()),
                                border: border::rounded(4.0),
                                ..Default::default()
                            }
                        })
                    )
                    .on_press(Message::ToggleStatusMenu)
                    .interaction(iced::mouse::Interaction::Pointer)
                )
                .padding(4),
                if show_status_menu { c_status_choices(theme) } else { space().into() },
                click_area(
                    container(
                        row![
                            style::icon(theme, "settings.svg").width(16).height(16),
                            text("Settings"),
                            space().width(16),
                            text(crate::shortcuts::label("⌘,")).color(theme.colors.demo_text)
                        ]
                        .align_y(Vertical::Center)
                        .spacing(8)
                    )
                    .padding(Padding::from([2, 4]))
                )
                .on_press(Message::ToggleSettings)
                .interaction(iced::mouse::Interaction::Pointer)
            ]
            .spacing(6),
        )
        .padding(Padding {
            top: 6.0,
            bottom: 6.0,
            left: 4.0,
            right: 6.0,
        })
        .style(move |_| container::Style {
            background: Some(theme.colors.background.into()),
            border: Border {
                color: theme.colors.line,
                width: 1.0,
                radius: 8.0.into(),
            },
            ..Default::default()
        }),
    )
    .interaction(iced::mouse::Interaction::Idle)
    // A click outside closes the menu (main.rs); these tell it which clicks are inside, so the
    // status row and its choices can be clicked
    .on_enter(Message::EnterProfile)
    .on_exit(Message::ExitProfile)
    .into()
}
