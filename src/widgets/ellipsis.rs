use std::borrow::Cow;

use iced::advanced::text::{self, Paragraph as _, Renderer as _, Text, paragraph};
use iced::advanced::widget::{Tree, Widget, tree};
use iced::advanced::{Layout, layout, renderer};
use iced::{Color, Element, Font, Length, Rectangle, Renderer, Size, alignment, mouse};

type Paragraph = <Renderer as text::Renderer>::Paragraph;

/// One line of text as wide as there is room for, ending in "…" when it doesn't fit.
pub fn ellipsis<'a>(content: impl Into<Cow<'a, str>>) -> Ellipsis<'a> {
    Ellipsis { content: content.into(), font: None, color: None }
}

pub struct Ellipsis<'a> {
    content: Cow<'a, str>,
    font: Option<Font>,
    color: Option<Color>,
}

impl Ellipsis<'_> {
    pub fn font(mut self, font: Font) -> Self {
        self.font = Some(font);
        self
    }

    pub fn color(mut self, color: Color) -> Self {
        self.color = Some(color);
        self
    }
}

#[derive(Default)]
struct State {
    paragraph: paragraph::Plain<Paragraph>,
    // What the paragraph was made from, so it's only measured again when that changes
    content: String,
    width: f32,
    size: f32,
    font: Option<Font>,
}

/// The longest start of the text that fits together with the "…", or None if all of it fits.
fn shortened(content: &str, fits: impl Fn(&str) -> bool) -> Option<String> {
    if fits(content) {
        return None;
    }
    let ends: Vec<usize> = content.char_indices().map(|(at, _)| at).collect();
    let cut = |count: usize| format!("{}…", content[..ends[count]].trim_end());
    // ends[0] is 0, just the "…"
    let (mut fitting, mut too_long) = (0, ends.len());
    while too_long - fitting > 1 {
        let middle = (fitting + too_long) / 2;
        if fits(&cut(middle)) {
            fitting = middle;
        } else {
            too_long = middle;
        }
    }
    Some(cut(fitting))
}

impl<Message, Theme> Widget<Message, Theme, Renderer> for Ellipsis<'_> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Shrink)
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        let state = tree.state.downcast_mut::<State>();
        let width = limits.max().width;
        let size = renderer.default_size();
        let font = self.font.unwrap_or_else(|| renderer.default_font());

        if state.content != self.content || state.width != width || state.size != size.0 || state.font != Some(font) {
            let line = |content: String| {
                paragraph::Plain::<Paragraph>::new(Text {
                    content,
                    bounds: Size::INFINITE,
                    size,
                    line_height: text::LineHeight::default(),
                    font,
                    align_x: text::Alignment::Default,
                    align_y: alignment::Vertical::Top,
                    shaping: text::Shaping::Advanced,
                    wrapping: text::Wrapping::None,
                })
            };
            let shown = shortened(&self.content, |content| line(content.to_string()).raw().min_width() <= width);
            state.paragraph = line(shown.unwrap_or_else(|| self.content.to_string()));
            state.content = self.content.to_string();
            state.width = width;
            state.size = size.0;
            state.font = Some(font);
        }

        layout::Node::new(Size::new(width, state.paragraph.min_bounds().height))
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        _theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        renderer.fill_paragraph(
            tree.state.downcast_ref::<State>().paragraph.raw(),
            layout.bounds().position(),
            self.color.unwrap_or(style.text_color),
            *viewport,
        );
    }
}

impl<'a, Message, Theme> From<Ellipsis<'a>> for Element<'a, Message, Theme, Renderer> {
    fn from(ellipsis: Ellipsis<'a>) -> Self {
        Element::new(ellipsis)
    }
}

#[cfg(test)]
mod tests {
    use super::shortened;

    #[test]
    fn cuts_only_what_does_not_fit() {
        let up_to = |count: usize| move |text: &str| text.chars().count() <= count;
        assert_eq!(shortened("Mara Reyes", up_to(10)), None);
        assert_eq!(shortened("Mara Reyes", up_to(9)).as_deref(), Some("Mara Rey…"));
        // No space before the dots
        assert_eq!(shortened("Mara Reyes", up_to(6)).as_deref(), Some("Mara…"));
        assert_eq!(shortened("Tomás Ferreira", up_to(5)).as_deref(), Some("Tomá…"));
        assert_eq!(shortened("Mara", up_to(0)).as_deref(), Some("…"));
        assert_eq!(shortened("", up_to(0)), None);
    }
}
