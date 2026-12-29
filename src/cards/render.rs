// Draws the card model with iced. Rendering never fails: a card with nothing drawable shows its
// plain text instead. Only Teams-proxied images are loaded (with the skype token, like inline
// images); other image hosts are never contacted, so a card can't track who read it.

use super::CardMessage;
use super::adaptive::{
    Action, Card, ColumnSet, ColumnWidth, Container, ContainerStyle, Element as CardElement, Fact, FontType,
    FontWeight, HorizontalAlignment, Image, ImageSize, ImageStyle, Node, Table, TextBlock,
    TextRun, TextStyle, VerticalAlignment, WidthClass,
};
use super::host_style::HostStyle;
use super::markdown::{self, Run};
use super::text::expand_functions;
use crate::Message;
use crate::api::is_teams_media_url;
use crate::components::cached_image::{
    ams_image_identifier, c_cached_image_keyed, cached_image_path, download_failed,
};
use crate::style;
use crate::widgets::click_area::click_area;
use crate::widgets::selectable_rich_text::selectable_rich_text;
use crate::widgets::selectable_text;
use iced::advanced::text::Span;
use iced::widget::{Column, Row, column, container, responsive, row, space, span, text};
use iced::{Alignment, Color, Element, Font, Length, border, font, mouse};
use std::sync::Arc;

// Text line height, as a multiple of the font size (the rich text default)
const LINE_HEIGHT: f32 = 1.3;

pub fn view<'a>(theme: &'a style::Theme, message: &Arc<CardMessage>) -> Element<'a, Message> {
    let host = HostStyle::new(theme);
    if !message.cards.iter().any(card_is_drawable) {
        return fallback(&host, message);
    }

    let max_width = if message.cards.iter().any(|card| card.full_width) {
        f32::INFINITY
    } else {
        host.card_max_width
    };

    let message = message.clone();
    // The card's own width picks the targetWidth class, so narrow windows get the narrow layout
    let card = responsive(move |size| {
        let host = HostStyle::new(theme);
        let render = Render {
            host: &host,
            width: WidthClass::from_width(size.width),
        };
        let cards = message
            .cards
            .iter()
            .fold(column![].spacing(host.card_padding), |cards, card| cards.push(render.card(card)));
        let background = host.card_background;
        let radius = host.card_radius;
        container(cards)
            .padding(host.card_padding)
            .width(Length::Fill)
            .style(move |_| container::Style {
                background: Some(background.into()),
                border: border::rounded(radius),
                ..Default::default()
            })
            .into()
    })
    .height(Length::Shrink);

    container(card).max_width(max_width).into()
}

// The card's text, and a link to what it's about
fn fallback<'a>(host: &HostStyle, message: &CardMessage) -> Element<'a, Message> {
    let selection_color = host.selection;
    let mut content = column![
        selectable_rich_text::<Message, (), iced::Theme, iced::Renderer>(vec![span(message.plain_text())])
            .style(move |_| selectable_text::Style {
                color: None,
                selection_color,
            })
    ]
    .spacing(4);
    if let Some(url) = message.web_url.clone().filter(|url| crate::utils::is_openable_link(url)) {
        content = content.push(
            click_area(text("View").color(host.link))
                .on_press(Message::LinkClicked(url))
                .interaction(mouse::Interaction::Pointer),
        );
    }
    content.into()
}

fn card_is_drawable(card: &Card) -> bool {
    nodes_are_drawable(&card.body) || card.actions.iter().any(action_is_shown)
}

fn nodes_are_drawable(nodes: &[Node]) -> bool {
    nodes.iter().filter(|node| node.common.is_visible).any(|node| match &node.element {
        CardElement::TextBlock(block) => !block.text.trim().is_empty(),
        CardElement::RichTextBlock(runs) => runs.iter().any(|run| !run.text.trim().is_empty()),
        CardElement::Image(image) => image_is_drawable(image),
        CardElement::ImageSet { images, .. } => images.iter().any(image_is_drawable),
        CardElement::Container(container) => nodes_are_drawable(&container.items),
        CardElement::ColumnSet(set) => set
            .columns
            .iter()
            .any(|column| column.common.is_visible && nodes_are_drawable(&column.container.items)),
        CardElement::FactSet(facts) => !facts.is_empty(),
        CardElement::ActionSet(actions) => actions.iter().any(action_is_shown),
        CardElement::Table(table) => table.rows.iter().any(|row| row.cells.iter().any(|cell| nodes_are_drawable(&cell.items))),
        CardElement::Unknown { fallback, .. } => fallback.as_deref().is_some_and(|node| nodes_are_drawable(std::slice::from_ref(node))),
    })
}

fn image_is_drawable(image: &Image) -> bool {
    is_teams_media_url(&image.url) || image.alt_text.is_some()
}

// Submit, Execute and the rest need a bot round-trip, which isn't supported yet
fn action_is_shown(action: &Action) -> bool {
    matches!(action, Action::OpenUrl { .. } | Action::ShowCard { .. })
}

struct Render<'h> {
    host: &'h HostStyle,
    width: WidthClass,
}

impl Render<'_> {
    fn card<'a>(&self, card: &Card) -> Element<'a, Message> {
        let mut content = self.nodes(&card.body, true);
        if let Some(actions) = self.actions(&card.actions) {
            content = content.push(space().height(self.host.spacing(Default::default()) + 4.0)).push(actions);
        }
        content.into()
    }

    // `fill`: the parent has a width to fill, so alignment and separators can stretch; inside an
    // auto-width column they must shrink to their content instead
    fn nodes<'a>(&self, nodes: &[Node], fill: bool) -> Column<'a, Message> {
        let mut content = column![];
        let mut first = true;
        for node in nodes.iter().filter(|node| node.common.shows_at(self.width)) {
            let Some(element) = self.node(node, fill) else {
                continue;
            };
            if !first {
                let gap = self.host.spacing(node.common.spacing);
                if node.common.separator {
                    content = content
                        .push(space().height(gap / 2.0))
                        .push(self.separator(fill))
                        .push(space().height(gap / 2.0));
                } else if gap > 0.0 {
                    content = content.push(space().height(gap));
                }
            }
            content = content.push(element);
            first = false;
        }
        if fill { content.width(Length::Fill) } else { content }
    }

    fn separator<'a>(&self, fill: bool) -> Element<'a, Message> {
        let line = self.host.line;
        container(space())
            .height(1)
            .width(if fill { Length::Fill } else { Length::Shrink })
            .style(move |_| container::Style {
                background: Some(line.into()),
                ..Default::default()
            })
            .into()
    }

    fn node<'a>(&self, node: &Node, fill: bool) -> Option<Element<'a, Message>> {
        let element = match &node.element {
            CardElement::TextBlock(block) => self.text_block(block, node.common.horizontal_alignment, fill),
            CardElement::RichTextBlock(runs) => self.rich_text(runs, node.common.horizontal_alignment, fill)?,
            CardElement::Image(image) => self.image(image, None)?,
            CardElement::ImageSet { images, image_size } => {
                let images: Vec<_> = images.iter().filter_map(|image| self.image(image, Some(*image_size))).collect();
                if images.is_empty() {
                    return None;
                }
                Row::with_children(images).spacing(8).wrap().into()
            }
            CardElement::Container(container) => self.container(container, fill),
            CardElement::ColumnSet(set) => self.column_set(set, fill),
            CardElement::FactSet(facts) => self.fact_set(facts, fill)?,
            CardElement::ActionSet(actions) => self.actions(actions)?,
            CardElement::Table(table) => self.table(table, fill),
            CardElement::Unknown { fallback, .. } => return self.node(fallback.as_deref()?, fill),
        };

        let alignment = match node.common.horizontal_alignment {
            HorizontalAlignment::Left => return Some(element),
            HorizontalAlignment::Center => Alignment::Center,
            HorizontalAlignment::Right => Alignment::End,
        };
        Some(if fill {
            container(element).width(Length::Fill).align_x(alignment).into()
        } else {
            element
        })
    }

    fn text_block<'a>(&self, block: &TextBlock, alignment: HorizontalAlignment, fill: bool) -> Element<'a, Message> {
        let runs = markdown::runs(&expand_functions(&block.text));
        let spans = runs.into_iter().map(|run| self.markdown_span(run, &block.style)).collect();
        let size = self.host.font_size(block.style.size);
        let text = self.rich_text_widget(spans, size, alignment, fill);

        match block.max_lines {
            Some(lines) => container(text).max_height(lines as f32 * size * LINE_HEIGHT).clip(true).into(),
            None => text,
        }
    }

    fn rich_text<'a>(&self, runs: &[TextRun], alignment: HorizontalAlignment, fill: bool) -> Option<Element<'a, Message>> {
        if runs.is_empty() {
            return None;
        }
        let spans = runs
            .iter()
            .map(|run| {
                let span = self.styled_span(expand_functions(&run.text), &run.style, false, run.italic);
                let span = span.strikethrough(run.strikethrough).underline(run.underline);
                match run.select_action.as_ref().and_then(Action::url) {
                    Some(url) => span.link(url.to_string()).color(self.host.link),
                    None => span,
                }
            })
            .collect();
        let size = runs.first().map(|run| self.host.font_size(run.style.size)).unwrap_or_default();
        Some(self.rich_text_widget(spans, size, alignment, fill))
    }

    fn rich_text_widget<'a>(
        &self,
        spans: Vec<Span<'static, String, Font>>,
        size: f32,
        alignment: HorizontalAlignment,
        fill: bool,
    ) -> Element<'a, Message> {
        let selection_color = self.host.selection;
        let text = selectable_rich_text::<Message, String, iced::Theme, iced::Renderer>(spans)
            .size(size)
            .on_link(Message::LinkClicked)
            .on_link_right_press(Message::LinkRightClicked)
            .style(move |_| selectable_text::Style {
                color: None,
                selection_color,
            });
        if fill {
            text.width(Length::Fill)
                .align_x(match alignment {
                    HorizontalAlignment::Left => iced::widget::text::Alignment::Left,
                    HorizontalAlignment::Center => iced::widget::text::Alignment::Center,
                    HorizontalAlignment::Right => iced::widget::text::Alignment::Right,
                })
                .into()
        } else {
            text.into()
        }
    }

    fn markdown_span(&self, run: Run, style: &TextStyle) -> Span<'static, String, Font> {
        let span = self.styled_span(run.text, style, run.bold, run.italic);
        let span = if run.code { span.font(Font::MONOSPACE) } else { span };
        match run.link {
            Some(url) => span.link(url).color(self.host.link),
            None => span,
        }
    }

    fn styled_span(&self, text: String, style: &TextStyle, bold: bool, italic: bool) -> Span<'static, String, Font> {
        let font = match style.font_type {
            FontType::Monospace => Font::MONOSPACE,
            FontType::Default => style::FONT,
        };
        let font = Font {
            weight: if bold || style.weight == FontWeight::Bolder {
                font::Weight::Bold
            } else {
                font::Weight::Normal
            },
            style: if italic { font::Style::Italic } else { font::Style::Normal },
            ..font
        };
        span(text)
            .font(font)
            .size(self.host.font_size(style.size))
            .color(self.host.text_color(style.color, style.is_subtle))
    }

    fn image<'a>(&self, image: &Image, set_size: Option<ImageSize>) -> Option<Element<'a, Message>> {
        if !is_teams_media_url(&image.url) {
            // Not fetched: other hosts would learn who read the card
            let alt_text = image.alt_text.clone()?;
            return Some(text(alt_text).size(self.host.font_size(Default::default())).color(self.host.disabled_text).into());
        }

        // Cached without the link's signed token, so every card showing the same avatar shares it
        let identifier = ams_image_identifier(&stable_image_url(&image.url));
        let cached = cached_image_path(&identifier).exists();
        let natural = ::image::image_dimensions(cached_image_path(&identifier))
            .ok()
            .map(|(width, height)| (width as f32, height as f32))
            .filter(|(width, height)| *width > 0.0 && *height > 0.0);
        let aspect = natural.map(|(width, height)| height / width).unwrap_or(1.0);

        let size = match image.size {
            ImageSize::Auto => set_size.unwrap_or(ImageSize::Auto),
            size => size,
        };
        let (width, height) = match (image.width, image.height) {
            (Some(width), Some(height)) => (width, height),
            (Some(width), None) => (width, width * aspect),
            (None, Some(height)) => (height / aspect, height),
            (None, None) => match (self.host.image_size(size), size) {
                (Some(width), _) => (width, width * aspect),
                (None, ImageSize::Stretch) => {
                    let width = natural.map_or(self.host.stretch_image_max(), |(width, _)| width.min(self.host.stretch_image_max()));
                    (width, width * aspect)
                }
                (None, _) => {
                    let (width, height) = natural.unwrap_or((self.host.auto_image_max(), self.host.auto_image_max()));
                    let scale = (self.host.auto_image_max() / width.max(height)).min(1.0);
                    (width * scale, height * scale)
                }
            },
        };
        let (width, height) = (width.clamp(1.0, 2000.0), height.clamp(1.0, 2000.0));
        let radius = match image.style {
            ImageStyle::Person => width.min(height) / 2.0,
            ImageStyle::RoundedCorners => 6.0,
            ImageStyle::Default => 0.0,
        };

        let picture = if !cached && download_failed(&image.url) {
            // The link expired before the image was ever cached
            match image.style {
                ImageStyle::Person => self.initials(image.alt_text.as_deref()?, width, height),
                _ => text(image.alt_text.clone()?)
                    .size(self.host.font_size(Default::default()))
                    .color(self.host.disabled_text)
                    .into(),
            }
        } else {
            c_cached_image_keyed(
                &identifier,
                ams_image_identifier(&image.url),
                Message::AuthorizeImage(image.url.clone(), identifier.clone()),
                width,
                height,
                radius,
            )
        };
        Some(self.select_action(picture, image.select_action.as_deref()))
    }

    // A round badge with up to two initials of the name, in place of a person's picture
    fn initials<'a>(&self, name: &str, width: f32, height: f32) -> Element<'a, Message> {
        let background = self.host.initials_background;
        container(text(initials(name)).size((height * 0.42).max(8.0)).color(self.host.text))
            .center_x(width)
            .center_y(height)
            .style(move |_| container::Style {
                background: Some(background.into()),
                border: border::rounded(width.min(height) / 2.0),
                ..Default::default()
            })
            .into()
    }

    // Only OpenUrl does anything on click for now
    fn select_action<'a>(&self, element: Element<'a, Message>, action: Option<&Action>) -> Element<'a, Message> {
        match action.and_then(Action::url) {
            Some(url) => click_area(element)
                .on_press(Message::LinkClicked(url.to_string()))
                .interaction(mouse::Interaction::Pointer)
                .into(),
            None => element,
        }
    }

    fn container<'a>(&self, item: &Container, fill: bool) -> Element<'a, Message> {
        let content = self.nodes(&item.items, fill);
        let mut styled = self.styled_container(content, item.style);
        if fill {
            styled = styled.width(Length::Fill);
        }
        self.select_action(styled.into(), item.select_action.as_deref())
    }

    // A tinted, padded box for a styled container; a plain one otherwise
    fn styled_container<'a>(
        &self,
        content: impl Into<Element<'a, Message>>,
        style: Option<ContainerStyle>,
    ) -> container::Container<'a, Message> {
        let styled = container(content);
        match style.and_then(|style| self.host.container_background(style)) {
            Some(background) => styled.padding(self.host.card_padding / 1.5).style(move |_| container::Style {
                background: Some(background.into()),
                border: border::rounded(4),
                ..Default::default()
            }),
            None => styled,
        }
    }

    fn column_set<'a>(&self, set: &ColumnSet, fill: bool) -> Element<'a, Message> {
        let mut columns = row![];
        let mut first = true;
        for column in set.columns.iter().filter(|column| column.common.shows_at(self.width)) {
            if !first {
                columns = columns.push(space().width(self.host.spacing(column.common.spacing)));
            }
            first = false;

            let fills = column.width != ColumnWidth::Auto;
            let mut cell = container(self.container(&column.container, fills)).width(column_length(column.width));
            cell = match column.container.vertical_alignment {
                VerticalAlignment::Top => cell,
                VerticalAlignment::Center => cell.height(Length::Fill).align_y(Alignment::Center),
                VerticalAlignment::Bottom => cell.height(Length::Fill).align_y(Alignment::End),
            };
            columns = columns.push(cell);
        }

        let mut styled = self.styled_container(columns, set.style);
        if fill {
            styled = styled.width(Length::Fill);
        }
        self.select_action(styled.into(), set.select_action.as_deref())
    }

    fn fact_set<'a>(&self, facts: &[Fact], fill: bool) -> Option<Element<'a, Message>> {
        if facts.is_empty() {
            return None;
        }
        let style = TextStyle::default();
        let size = self.host.font_size(style.size);
        // Titles line up in one column, as wide as the longest (within reason)
        let longest = facts.iter().map(|fact| fact.title.chars().count()).max().unwrap_or(0);
        let title_width = (longest as f32 * size * 0.6 + 8.0).min(180.0);

        let rows = facts.iter().map(|fact| {
            let title = self.rich_text_widget(
                vec![self.styled_span(fact.title.clone(), &style, true, false)],
                size,
                HorizontalAlignment::Left,
                false,
            );
            let runs = markdown::runs(&expand_functions(&fact.value));
            let value = self.rich_text_widget(
                runs.into_iter().map(|run| self.markdown_span(run, &style)).collect(),
                size,
                HorizontalAlignment::Left,
                fill,
            );
            row![container(title).width(title_width), value].spacing(8).into()
        });
        Some(Column::with_children(rows).spacing(4).into())
    }

    fn actions<'a>(&self, actions: &[Action]) -> Option<Element<'a, Message>> {
        let buttons: Vec<Element<'a, Message>> = actions
            .iter()
            .filter_map(|action| match action {
                Action::OpenUrl { title, url } => Some(
                    click_area(self.button(title, self.host.text))
                        .on_press(Message::LinkClicked(url.clone()))
                        .interaction(mouse::Interaction::Pointer)
                        .into(),
                ),
                // Expanding the card inline comes later; for now it shows, but disabled
                Action::ShowCard { title, .. } => Some(self.button(title, self.host.disabled_text)),
                _ => None,
            })
            .collect();
        if buttons.is_empty() {
            return None;
        }
        Some(Row::with_children(buttons).spacing(8).wrap().into())
    }

    fn button<'a>(&self, title: &str, color: Color) -> Element<'a, Message> {
        let border_color = self.host.button_border;
        let title = if title.trim().is_empty() { "Open" } else { title };
        container(text(title.to_string()).size(self.host.font_size(Default::default())).color(color))
            .padding([6, 14])
            .style(move |_| container::Style {
                border: border::rounded(6).color(border_color).width(1),
                ..Default::default()
            })
            .into()
    }

    fn table<'a>(&self, table: &Table, fill: bool) -> Element<'a, Message> {
        let line = self.host.line;
        let grid_lines = table.show_grid_lines;
        let rows = table.rows.iter().map(|table_row| {
            let background = table_row
                .style
                .or(table.grid_style)
                .and_then(|style| self.host.container_background(style));
            let cells = table_row.cells.iter().enumerate().map(|(index, cell)| {
                let width = column_length(table.columns.get(index).copied().unwrap_or_default());
                container(self.container(cell, true))
                    .padding(6)
                    .width(width)
                    .style(move |_| container::Style {
                        background: background.map(Into::into),
                        border: if grid_lines {
                            border::rounded(0).color(line).width(1)
                        } else {
                            Default::default()
                        },
                        ..Default::default()
                    })
                    .into()
            });
            Row::with_children(cells).into()
        });
        let table = Column::with_children(rows);
        if fill { table.width(Length::Fill).into() } else { table.into() }
    }
}

// Weights and stretch share the space in proportion; stretch counts as weight 1
fn column_length(width: ColumnWidth) -> Length {
    match width {
        ColumnWidth::Auto => Length::Shrink,
        ColumnWidth::Stretch => Length::FillPortion(10),
        ColumnWidth::Weight(weight) => Length::FillPortion(((weight * 10.0).round() as u16).max(1)),
        ColumnWidth::Px(pixels) => Length::Fixed(pixels),
    }
}

// "ada-park" → "AP", "Ada Park" → "AP", "ada" → "A"
fn initials(name: &str) -> String {
    name.split(|c: char| c.is_whitespace() || matches!(c, '-' | '_' | '.'))
        .filter_map(|word| word.chars().find(|c| c.is_alphanumeric()))
        .take(2)
        .flat_map(char::to_uppercase)
        .collect()
}

// The image's url without the signed `token` of the link it proxies, which changes on every
// card while the picture stays the same
fn stable_image_url(url: &str) -> String {
    let Ok(mut outer) = url::Url::parse(url) else {
        return url.to_string();
    };
    let pairs: Vec<(String, String)> = outer.query_pairs().into_owned().collect();
    let Some(inner) = pairs.iter().find(|(key, _)| key == "url").and_then(|(_, inner)| url::Url::parse(inner).ok()) else {
        return url.to_string();
    };
    if !inner.query_pairs().any(|(key, _)| key == "token") {
        return url.to_string();
    }

    let mut stable_inner = inner.clone();
    let kept: Vec<(String, String)> = inner.query_pairs().into_owned().filter(|(key, _)| key != "token").collect();
    if kept.is_empty() {
        stable_inner.set_query(None);
    } else {
        stable_inner.query_pairs_mut().clear().extend_pairs(&kept);
    }
    outer.query_pairs_mut().clear().extend_pairs(
        pairs
            .iter()
            .map(|(key, value)| if key == "url" { (key.as_str(), stable_inner.as_str()) } else { (key.as_str(), value.as_str()) }),
    );
    outer.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_image_url_drops_the_signed_token() {
        let proxied = |inner: &str| {
            format!(
                "https://ch-prod.asyncgw.teams.microsoft.com/urlp/v1/url/content?url={}",
                urlencoding::encode(inner)
            )
        };
        let first = stable_image_url(&proxied("https://contoso.ghe.com/avatars/u/1234567?token=MTc5MzMwMTI3Ny4w"));
        let second = stable_image_url(&proxied("https://contoso.ghe.com/avatars/u/1234567?token=MTc5MzMwNjE3My5h"));
        assert_eq!(first, second);
        assert!(!first.contains("token"), "{first}");
        assert!(first.contains("avatars%2Fu%2F1234567"), "{first}");

        let other_user = stable_image_url(&proxied("https://contoso.ghe.com/avatars/u/42?token=MTc5"));
        assert_ne!(first, other_user);

        let kept = stable_image_url(&proxied("https://example.com/a.png?s=40&token=x"));
        assert!(kept.contains("s%3D40") && !kept.contains("token"), "{kept}");

        // Urls without a token stay as they are, so existing cache entries keep working
        let icon = proxied("https://teams.contoso.ghe.com/static/img/notification-card/pr-icon.png");
        assert_eq!(stable_image_url(&icon), icon);
        assert_eq!(stable_image_url("not a url"), "not a url");
    }

    #[test]
    fn initials_of_names() {
        assert_eq!(initials("ada-park"), "AP");
        assert_eq!(initials("Ada Park"), "AP");
        assert_eq!(initials("ada"), "A");
        assert_eq!(initials("  "), "");
    }
}
