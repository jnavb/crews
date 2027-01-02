use std::str::FromStr;

use iced::{
    Border, Color, Element, Font, Shadow, border, font,
    widget::{
        Svg, container, hover,
        scrollable::{self, AutoScroll},
        svg,
        text::LineHeight,
        text_input,
    },
};
use serde::{Deserialize, Serialize};

use crate::utils;

// The app's font family (built by scripts/build-font.py). Spread it into bold/italic variants
// (`Font { weight: .., ..style::FONT }`), because `Font::default()` is the generic sans-serif family.
pub const FONT: Font = Font::with_name("Crews Inter");

// Names and headings, and what's slightly stronger than the text around it
pub const SEMIBOLD: Font = Font { weight: font::Weight::Semibold, ..FONT };
pub const MEDIUM: Font = Font { weight: font::Weight::Medium, ..FONT };

// Of anything that doesn't set its own
pub const TEXT_SIZE: f32 = 14.0;
// Messages get a little more room between their lines than the rest
pub const MESSAGE_LINE_HEIGHT: LineHeight = LineHeight::Relative(20.0 / TEXT_SIZE);
// The person's picture next to a message, and the chat's above them
pub const PICTURE_SIZE: f32 = 31.0;

// Emoji go through the color emoji font explicitly: Inter has monochrome glyphs for some of
// them (e.g. U+2764 of the red heart), which would otherwise win and render as a white outline.
#[cfg(target_os = "macos")]
pub const EMOJI_FONT: Font = Font::with_name("Apple Color Emoji");
#[cfg(not(target_os = "macos"))]
pub const EMOJI_FONT: Font = Font::with_name("Noto Color Emoji");

#[derive(Debug)]
pub struct Stylesheet {
    pub input: text_input::Style,
    scrollable: scrollable::Style,
}

#[derive(Debug, Clone, Copy)]
pub struct Colors {
    pub not_set: Color, // To be used as a placeholder for colors that are not yet choosen
    pub background: Color,
    pub background_button: Color,
    pub foreground: Color,
    pub foreground_button: Color,
    pub foreground_button_nobg_hovered: Color,
    pub foreground_button_nobg_selected: Color,
    pub foreground_surface: Color,
    pub foreground_alt: Color,
    pub line: Color,
    pub tooltip: Color,
    pub status_available: Color,
    pub status_offline: Color,
    pub status_busy: Color,
    pub status_away: Color,
    pub status_out_of_office: Color,
    pub message_hovered: Color,
    pub text: Color,
    pub text_link: Color,
    // Code in the message box, which can't draw a background behind it
    pub text_code: Color,
    pub text_code_block: Color,
    pub demo_text: Color,
    pub text_selection: Color,
    // The strongest color on the background: scrollbars, the selected page marker, the Join button
    pub accent: Color,
    pub notification: Color,
    pub emotion_selected: Color,
    pub emotion_selected_line: Color,
    pub reminder: Color,
    pub reminder_now: Color,
    pub error: Color, // Behind a message that couldn't be sent
    // The icons in images/ are drawn white and painted with this
    pub icon: Color,
}

// Quieter versions of the theme's colors, mixed from them so they suit every theme
#[derive(Debug, Clone, Copy)]
pub struct Shades {
    pub icon: Color, // Of a button until it's pointed at
    pub scroller: Color,
    pub scroller_active: Color,
    pub row_hovered: Color,
    pub row_selected: Color,
    pub badge: Color,
    pub badge_text: Color,
    pub day_line: Color,
    pub quote_text: Color,
    pub raised: Color, // What floats over the conversation
}

impl Shades {
    fn new(name: ThemeName, colors: &Colors) -> Shades {
        // High contrast only softens what still stands out afterwards
        let strong = name == ThemeName::HighContrast;
        let pick = |normal: f32, high_contrast: f32| if strong { high_contrast } else { normal };
        let on_background = |amount| mix(colors.text, colors.background, amount);
        let on_foreground = |amount| mix(colors.text, colors.foreground, amount);
        Shades {
            icon: mix(colors.icon, colors.background, pick(if name.is_light() { 0.22 } else { 0.3 }, 0.0)),
            scroller: on_background(pick(0.76, 0.35)),
            scroller_active: on_background(pick(0.58, 0.0)),
            row_hovered: on_foreground(pick(0.94, 0.86)),
            row_selected: on_foreground(pick(0.87, 0.78)),
            badge: on_foreground(pick(0.84, 0.7)),
            badge_text: on_foreground(pick(0.24, 0.0)),
            day_line: mix(colors.line, colors.background, pick(0.55, 0.0)),
            quote_text: on_background(pick(0.2, 0.0)),
            raised: if name.is_light() { Color::WHITE } else { mix(colors.background, Color::WHITE, 0.06) },
        }
    }
}

#[derive(Debug)]
pub struct Theme {
    pub name: ThemeName,
    pub colors: Colors,
    pub shades: Shades,
    pub stylesheet: Stylesheet,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeName {
    CrewsDark,
    Graphite,
    Midnight,
    Nord,
    Ember,
    HighContrast,
    Paper,
    Sand,
}

impl ThemeName {
    pub const ALL: [ThemeName; 8] = [
        ThemeName::CrewsDark,
        ThemeName::Graphite,
        ThemeName::Midnight,
        ThemeName::Nord,
        ThemeName::Ember,
        ThemeName::HighContrast,
        ThemeName::Paper,
        ThemeName::Sand,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ThemeName::CrewsDark => "Crews Dark",
            ThemeName::Graphite => "Graphite",
            ThemeName::Midnight => "Midnight",
            ThemeName::Nord => "Nord",
            ThemeName::Ember => "Ember",
            ThemeName::HighContrast => "High Contrast",
            ThemeName::Paper => "Paper",
            ThemeName::Sand => "Sand",
        }
    }

    pub fn is_light(self) -> bool {
        matches!(self, ThemeName::Paper | ThemeName::Sand)
    }

    pub fn colors(self) -> Colors {
        match self {
            ThemeName::CrewsDark => crews_dark(),
            ThemeName::Graphite => graphite(),
            ThemeName::Midnight => midnight(),
            ThemeName::Nord => nord(),
            ThemeName::Ember => ember(),
            ThemeName::HighContrast => high_contrast(),
            ThemeName::Paper => paper(),
            ThemeName::Sand => sand(),
        }
    }
}

// Recolors links, your reactions and the text selection, on top of any theme
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Accent {
    Indigo,
    Blue,
    Teal,
    Green,
    Amber,
    Rose,
    Violet,
}

impl Accent {
    pub const ALL: [Accent; 7] = [
        Accent::Indigo,
        Accent::Blue,
        Accent::Teal,
        Accent::Green,
        Accent::Amber,
        Accent::Rose,
        Accent::Violet,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Accent::Indigo => "Indigo",
            Accent::Blue => "Blue",
            Accent::Teal => "Teal",
            Accent::Green => "Green",
            Accent::Amber => "Amber",
            Accent::Rose => "Rose",
            Accent::Violet => "Violet",
        }
    }

    // Darkened on light themes, where the bright version is hard to read
    pub fn color(self, light: bool) -> Color {
        let color = hex(match self {
            Accent::Indigo => "#767DF5",
            Accent::Blue => "#4F9BFF",
            Accent::Teal => "#2EC4B6",
            Accent::Green => "#5FBF6F",
            Accent::Amber => "#F2A93B",
            Accent::Rose => "#F06A8E",
            Accent::Violet => "#B07CF7",
        });
        if light { mix(color, Color::BLACK, 0.32) } else { color }
    }
}

pub fn hex(color: &str) -> Color {
    Color::from_str(color).expect("Color is invalid.")
}

fn mix(from: Color, to: Color, amount: f32) -> Color {
    Color {
        r: from.r + (to.r - from.r) * amount,
        g: from.g + (to.g - from.g) * amount,
        b: from.b + (to.b - from.b) * amount,
        a: 1.0,
    }
}

pub fn build_theme(name: ThemeName, accent: Option<Accent>) -> Theme {
    let mut colors = name.colors();

    if let Some(accent) = accent {
        let light = name.is_light();
        let color = accent.color(light);
        colors.text_link = color;
        colors.emotion_selected_line = color;
        colors.emotion_selected = mix(colors.background, color, if light { 0.14 } else { 0.2 });
        colors.text_selection = mix(colors.background, color, if light { 0.3 } else { 0.45 });
    }

    let shades = Shades::new(name, &colors);

    let stylesheet = Stylesheet {
        input: text_input::Style {
            background: colors.foreground_surface.into(),
            border: border::rounded(6),
            icon: colors.not_set,
            placeholder: colors.demo_text,
            value: colors.text,
            selection: colors.text_selection,
        },
        scrollable: scrollable::Style {
            container: container::Style {
                background: None,
                ..Default::default()
            },
            vertical_rail: scrollable::Rail {
                background: None,
                border: border::rounded(10),
                scroller: scrollable::Scroller {
                    background: shades.scroller.into(),
                    border: border::rounded(10),
                },
            },
            horizontal_rail: scrollable::Rail {
                background: Some(colors.foreground.into()),
                border: border::rounded(10),
                scroller: scrollable::Scroller {
                    background: colors.not_set.into(),
                    border: border::rounded(10),
                },
            },
            gap: Some(colors.not_set.into()),
            auto_scroll: AutoScroll {
                background: colors.foreground.into(),
                icon: colors.not_set,
                border: border::rounded(10),
                shadow: Shadow {
                    ..Default::default()
                },
            },
        },
    };

    Theme { name, colors, shades, stylesheet }
}

impl Theme {
    // Brighter while the scrollbar is pointed at or dragged
    pub fn scrollable(&self, status: scrollable::Status) -> scrollable::Style {
        let mut style = self.stylesheet.scrollable;
        if matches!(
            status,
            scrollable::Status::Hovered { is_vertical_scrollbar_hovered: true, .. }
                | scrollable::Status::Dragged { is_vertical_scrollbar_dragged: true, .. }
        ) {
            style.vertical_rail.scroller.background = self.shades.scroller_active.into();
        }
        style
    }
}

// The scrollbar of every list
pub fn scrollbar() -> scrollable::Direction {
    scrollable::Direction::Vertical(scrollable::Scrollbar::new().width(6).spacing(0).scroller_width(6))
}

// An icon from images/, painted in the theme's icon color
pub fn icon<'a>(theme: &Theme, name: &str) -> Svg<'a> {
    let color = theme.colors.icon;
    svg(utils::get_image_dir().join(name)).style(move |_, _| svg::Style { color: Some(color) })
}

// An icon in the middle of its button, dimmed until the button is pointed at
pub fn icon_button<'a, Message: 'a>(theme: &Theme, name: &str, icon_size: f32, size: (f32, f32)) -> Element<'a, Message> {
    let layer = |color: Color, background: Option<Color>| {
        container(
            svg(utils::get_image_dir().join(name))
                .width(icon_size)
                .height(icon_size)
                .style(move |_, _| svg::Style { color: Some(color) }),
        )
        .center_x(size.0)
        .center_y(size.1)
        .style(move |_| container::Style {
            background: background.map(Into::into),
            border: border::rounded(6),
            ..Default::default()
        })
    };
    // Opaque, as it's drawn over the dimmed one
    hover(layer(theme.shades.icon, None), layer(theme.colors.icon, Some(theme.shades.row_selected)))
}

fn crews_dark() -> Colors {
    Colors {
        not_set: Color::from_rgb(1.0, 0.0, 0.0),
        background: hex("#211F1F"),
        background_button: hex("#2B2929"),
        foreground: hex("#1B1A1A"),
        foreground_button: hex("#232222"),
        foreground_button_nobg_hovered: hex("#201F1F"),
        foreground_button_nobg_selected: hex("#323030"),
        foreground_surface: hex("#332E2E"),
        foreground_alt: hex("#272525"),
        line: hex("#393939"),
        tooltip: hex("#29292A"),
        status_available: hex("#4db255"),
        status_offline: hex("#696c65"),
        status_busy: hex("#D9544F"),
        status_away: hex("#DB9A35"),
        status_out_of_office: hex("#B4009E"),
        message_hovered: hex("#2A2929"),
        text: hex("#ECEAEA"),
        text_link: hex("#767df5"),
        text_code: hex("#FFAF5F"),
        text_code_block: hex("#8FD18A"),
        demo_text: hex("#c1c1c1"),
        text_selection: hex("#0824bb"),
        accent: Color::WHITE,
        notification: Color::WHITE,
        emotion_selected: hex("#24323D"),
        emotion_selected_line: hex("#5057D7"),
        reminder: hex("#183A30"),
        reminder_now: hex("#3A2A17"),
        error: hex("#3D1C1B"),
        icon: hex("#DEDBDB"),
    }
}

fn graphite() -> Colors {
    Colors {
        not_set: Color::from_rgb(1.0, 0.0, 0.0),
        background: hex("#1E2023"),
        background_button: hex("#2A2D31"),
        foreground: hex("#17181B"),
        foreground_button: hex("#1F2124"),
        foreground_button_nobg_hovered: hex("#1C1E21"),
        foreground_button_nobg_selected: hex("#2B2F34"),
        foreground_surface: hex("#2C3035"),
        foreground_alt: hex("#24272B"),
        line: hex("#34383E"),
        tooltip: hex("#262A2E"),
        status_available: hex("#4DB255"),
        status_offline: hex("#6B7178"),
        status_busy: hex("#D9534F"),
        status_away: hex("#ED9612"),
        status_out_of_office: hex("#B4009E"),
        message_hovered: hex("#25282C"),
        text: hex("#E8EAED"),
        text_link: hex("#6CA8FF"),
        text_code: hex("#F0B26B"),
        text_code_block: hex("#8CCF9E"),
        demo_text: hex("#9AA0A8"),
        text_selection: hex("#1F4E8C"),
        accent: hex("#C9CDD3"),
        notification: hex("#E8EAED"),
        emotion_selected: hex("#1C2B3D"),
        emotion_selected_line: hex("#3D7DD8"),
        reminder: hex("#16332B"),
        reminder_now: hex("#3A2C17"),
        error: hex("#3A1D1F"),
        icon: hex("#D5D9DE"),
    }
}

fn midnight() -> Colors {
    Colors {
        not_set: Color::from_rgb(1.0, 0.0, 0.0),
        background: hex("#1B1D2A"),
        background_button: hex("#25283A"),
        foreground: hex("#14151F"),
        foreground_button: hex("#1A1C28"),
        foreground_button_nobg_hovered: hex("#191A26"),
        foreground_button_nobg_selected: hex("#2A2D44"),
        foreground_surface: hex("#2A2D40"),
        foreground_alt: hex("#222536"),
        line: hex("#33364A"),
        tooltip: hex("#24273A"),
        status_available: hex("#5CC26A"),
        status_offline: hex("#6E7190"),
        status_busy: hex("#E0565B"),
        status_away: hex("#F0A030"),
        status_out_of_office: hex("#B4009E"),
        message_hovered: hex("#212435"),
        text: hex("#EDEEF7"),
        text_link: hex("#9EA2FF"),
        text_code: hex("#FFB86C"),
        text_code_block: hex("#7EE0B0"),
        demo_text: hex("#A3A6BF"),
        text_selection: hex("#3A3F9E"),
        accent: hex("#D8DAEE"),
        notification: hex("#EDEEF7"),
        emotion_selected: hex("#2B2D52"),
        emotion_selected_line: hex("#7F85F5"),
        reminder: hex("#17323A"),
        reminder_now: hex("#3A2C1E"),
        error: hex("#3F1E2A"),
        icon: hex("#D8DAEE"),
    }
}

fn nord() -> Colors {
    Colors {
        not_set: Color::from_rgb(1.0, 0.0, 0.0),
        background: hex("#2E3440"),
        background_button: hex("#3B4252"),
        foreground: hex("#272C36"),
        foreground_button: hex("#2E3440"),
        foreground_button_nobg_hovered: hex("#2B303B"),
        foreground_button_nobg_selected: hex("#3B4252"),
        foreground_surface: hex("#3B4252"),
        foreground_alt: hex("#353B48"),
        line: hex("#434C5E"),
        tooltip: hex("#3B4252"),
        status_available: hex("#A3BE8C"),
        status_offline: hex("#6C778A"),
        status_busy: hex("#BF616A"),
        status_away: hex("#D08770"),
        status_out_of_office: hex("#B4009E"),
        message_hovered: hex("#343A47"),
        text: hex("#ECEFF4"),
        text_link: hex("#88C0D0"),
        text_code: hex("#EBCB8B"),
        text_code_block: hex("#A3BE8C"),
        demo_text: hex("#A7B0C0"),
        text_selection: hex("#4C566A"),
        accent: hex("#D8DEE9"),
        notification: hex("#ECEFF4"),
        emotion_selected: hex("#34465A"),
        emotion_selected_line: hex("#81A1C1"),
        reminder: hex("#2F4237"),
        reminder_now: hex("#4A3F33"),
        error: hex("#4A3138"),
        icon: hex("#D8DEE9"),
    }
}

fn ember() -> Colors {
    Colors {
        not_set: Color::from_rgb(1.0, 0.0, 0.0),
        background: hex("#282828"),
        background_button: hex("#32302F"),
        foreground: hex("#1D2021"),
        foreground_button: hex("#252525"),
        foreground_button_nobg_hovered: hex("#232526"),
        foreground_button_nobg_selected: hex("#3C3836"),
        foreground_surface: hex("#3C3836"),
        foreground_alt: hex("#32302F"),
        line: hex("#504945"),
        tooltip: hex("#32302F"),
        status_available: hex("#98971A"),
        status_offline: hex("#7C6F64"),
        status_busy: hex("#CC241D"),
        status_away: hex("#D79921"),
        status_out_of_office: hex("#B4009E"),
        message_hovered: hex("#2F2D2C"),
        text: hex("#EBDBB2"),
        text_link: hex("#83A598"),
        text_code: hex("#FE8019"),
        text_code_block: hex("#B8BB26"),
        demo_text: hex("#A89984"),
        text_selection: hex("#665C54"),
        accent: hex("#D5C4A1"),
        notification: hex("#EBDBB2"),
        emotion_selected: hex("#3A3524"),
        emotion_selected_line: hex("#D79921"),
        reminder: hex("#2D3A23"),
        reminder_now: hex("#45341C"),
        error: hex("#4A2420"),
        icon: hex("#D5C4A1"),
    }
}

fn high_contrast() -> Colors {
    Colors {
        not_set: Color::from_rgb(1.0, 0.0, 0.0),
        background: Color::BLACK,
        background_button: hex("#1F1F1F"),
        foreground: Color::BLACK,
        foreground_button: hex("#141414"),
        foreground_button_nobg_hovered: hex("#1A1A1A"),
        foreground_button_nobg_selected: hex("#2E2E2E"),
        foreground_surface: hex("#141414"),
        foreground_alt: hex("#0A0A0A"),
        line: hex("#8A8A8A"),
        tooltip: Color::BLACK,
        status_available: hex("#3FF23F"),
        status_offline: hex("#BDBDBD"),
        status_busy: hex("#FF4D4D"),
        status_away: hex("#FFB000"),
        status_out_of_office: hex("#B4009E"),
        message_hovered: hex("#1A1A1A"),
        text: Color::WHITE,
        text_link: hex("#FFE14D"),
        text_code: hex("#FFB000"),
        text_code_block: hex("#3FF23F"),
        demo_text: hex("#E0E0E0"),
        text_selection: hex("#0050C8"),
        accent: Color::WHITE,
        notification: Color::WHITE,
        emotion_selected: hex("#262200"),
        emotion_selected_line: hex("#FFE14D"),
        reminder: hex("#003A20"),
        reminder_now: hex("#3A2A00"),
        error: hex("#560000"),
        icon: Color::WHITE,
    }
}

fn paper() -> Colors {
    Colors {
        not_set: Color::from_rgb(1.0, 0.0, 0.0),
        background: Color::WHITE,
        background_button: hex("#E6E4E2"),
        foreground: hex("#F0EFEE"),
        foreground_button: hex("#E8E7E6"),
        foreground_button_nobg_hovered: hex("#E8E7E6"),
        foreground_button_nobg_selected: hex("#E1E0F2"),
        foreground_surface: hex("#F3F2F1"),
        foreground_alt: hex("#F7F6F5"),
        line: hex("#E1DFDD"),
        tooltip: Color::WHITE,
        status_available: hex("#13A10E"),
        status_offline: hex("#8A8886"),
        status_busy: hex("#C50F1F"),
        status_away: hex("#E3A200"),
        status_out_of_office: hex("#B4009E"),
        message_hovered: hex("#F5F5F5"),
        text: hex("#242424"),
        text_link: hex("#4F52B2"),
        text_code: hex("#B4501E"),
        text_code_block: hex("#1E7B3A"),
        demo_text: hex("#616161"),
        text_selection: hex("#C7D3F5"),
        accent: hex("#424242"),
        notification: hex("#242424"),
        emotion_selected: hex("#E8EBFA"),
        emotion_selected_line: hex("#5B5FC7"),
        reminder: hex("#E3F4EA"),
        reminder_now: hex("#FCEFD6"),
        error: hex("#FBE3E1"),
        icon: hex("#424242"),
    }
}

fn sand() -> Colors {
    Colors {
        not_set: Color::from_rgb(1.0, 0.0, 0.0),
        background: hex("#FBF8F3"),
        background_button: hex("#E5DED2"),
        foreground: hex("#F1ECE4"),
        foreground_button: hex("#E9E3D9"),
        foreground_button_nobg_hovered: hex("#E9E3D9"),
        foreground_button_nobg_selected: hex("#E2DACD"),
        foreground_surface: hex("#EDE7DD"),
        foreground_alt: hex("#F6F2EB"),
        line: hex("#DDD5C8"),
        tooltip: hex("#FFFDF9"),
        status_available: hex("#2F8A2F"),
        status_offline: hex("#8C8379"),
        status_busy: hex("#B3261E"),
        status_away: hex("#D18A00"),
        status_out_of_office: hex("#B4009E"),
        message_hovered: hex("#F4EFE7"),
        text: hex("#2A2521"),
        text_link: hex("#1F6F78"),
        text_code: hex("#A0461A"),
        text_code_block: hex("#2F6B2F"),
        demo_text: hex("#6F665C"),
        text_selection: hex("#CFE3E5"),
        accent: hex("#4A433C"),
        notification: hex("#2A2521"),
        emotion_selected: hex("#DCEDEE"),
        emotion_selected_line: hex("#1F6F78"),
        reminder: hex("#E4F0E2"),
        reminder_now: hex("#F7E7CC"),
        error: hex("#F8DEDA"),
        icon: hex("#4A433C"),
    }
}

// Rounded pill behind each reaction (and the "+" next to them); highlighted when you reacted.
pub fn reaction_pill(theme: &Theme, self_has_reacted: bool) -> container::Style {
    container::Style {
        background: self_has_reacted.then(|| theme.colors.emotion_selected.into()),
        border: Border {
            color: if self_has_reacted {
                theme.colors.emotion_selected_line
            } else {
                theme.colors.line
            },
            width: 1.0,
            radius: 12.0.into(),
        },
        ..Default::default()
    }
}
