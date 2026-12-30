// The boxes behind the code blocks of the message box. iced's editor can only color text, and
// doesn't say where its lines are, so they're measured again here the way it lays them out.
use iced::advanced::text::{self, LineHeight, Paragraph as _, Renderer as _, Shaping, Span, Wrapping};
use iced::advanced::{Clipboard, Layout, Renderer as _, Shell, Widget, layout, mouse, overlay, renderer, widget};
use iced::{Color, Element, Event, Font, Length, Pixels, Point, Rectangle, Renderer, Size, Vector, alignment, border};
use std::ops::Range;

use crate::Theme;
use crate::draft::{Draft, LineFormat};
use crate::style;

// The padding of the editor on each side
const PADDING: f32 = 5.0;

struct CodeBoxes<'a, Message> {
    editor: Element<'a, Message>,
    // Empty without code blocks, which leaves nothing to measure
    blocks: Vec<Range<usize>>,
    lines: Vec<String>,
    formats: Vec<LineFormat>,
    color: Color,
    line_color: Color,
    // Top and height of each box, from the last layout
    boxes: Vec<(f32, f32)>,
}

pub fn code_boxes<'a, Message: 'a>(
    editor: impl Into<Element<'a, Message>>,
    draft: &Draft,
    theme: &style::Theme,
) -> Element<'a, Message> {
    let blocks = draft.code_block_lines();
    let (lines, formats) = if blocks.is_empty() {
        (Vec::new(), Vec::new())
    } else {
        (draft.text().split('\n').map(str::to_string).collect(), draft.highlights(theme))
    };
    Element::new(CodeBoxes {
        editor: editor.into(),
        blocks,
        lines,
        formats,
        color: theme.colors.background,
        line_color: theme.colors.line,
        boxes: Vec::new(),
    })
}

impl<Message> CodeBoxes<'_, Message> {
    fn line_height(&self, index: usize, width: f32, renderer: &Renderer) -> f32 {
        let line = &self.lines[index];
        let size: Pixels = renderer.default_size();
        let row = LineHeight::default().to_absolute(size).0;
        let mut spans: Vec<Span<'_, (), Font>> = Vec::new();
        let mut end = 0;
        // Later formats win over earlier ones, but only emoji overlap, and those don't change the wrapping much
        for (_, range, format) in self.formats.iter().filter(|(line, _, _)| *line == index) {
            if range.start < end {
                continue;
            }
            spans.push(Span::new(&line[end..range.start]));
            spans.push(Span::new(&line[range.clone()]).font_maybe(format.font));
            end = range.end;
        }
        spans.push(Span::new(&line[end..]));
        let paragraph = <Renderer as text::Renderer>::Paragraph::with_spans(text::Text {
            content: spans.as_slice(),
            bounds: Size::new(width, f32::INFINITY),
            size,
            line_height: LineHeight::default(),
            font: renderer.default_font(),
            align_x: text::Alignment::Default,
            align_y: alignment::Vertical::Top,
            shaping: Shaping::Advanced,
            wrapping: Wrapping::default(),
        });
        paragraph.min_height().max(row)
    }

    fn measure(&self, bounds: Size, renderer: &Renderer) -> Vec<(f32, f32)> {
        if self.blocks.is_empty() {
            return Vec::new();
        }
        let mut tops = vec![0.0];
        for index in 0..self.lines.len() {
            tops.push(tops[index] + self.line_height(index, bounds.width - 2.0 * PADDING, renderer));
        }
        // Once the text is taller than the editor it scrolls, by an amount it doesn't tell. The
        // code still has its color and font then.
        if tops[self.lines.len()] > bounds.height + 1.0 {
            return Vec::new();
        }
        self.blocks.iter().map(|block| (tops[block.start], tops[block.end] - tops[block.start])).collect()
    }
}

// The editor's own tree and layout are used as they are, so its focus doesn't depend on this widget
impl<Message> Widget<Message, Theme, Renderer> for CodeBoxes<'_, Message> {
    fn tag(&self) -> widget::tree::Tag {
        self.editor.as_widget().tag()
    }

    fn state(&self) -> widget::tree::State {
        self.editor.as_widget().state()
    }

    fn children(&self) -> Vec<widget::Tree> {
        self.editor.as_widget().children()
    }

    fn diff(&self, tree: &mut widget::Tree) {
        self.editor.as_widget().diff(tree);
    }

    fn size(&self) -> Size<Length> {
        self.editor.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.editor.as_widget().size_hint()
    }

    fn layout(&mut self, tree: &mut widget::Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        let node = self.editor.as_widget_mut().layout(tree, renderer, limits);
        self.boxes = self.measure(node.size(), renderer);
        node
    }

    fn draw(
        &self,
        tree: &widget::Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        for (top, height) in &self.boxes {
            renderer.fill_quad(
                renderer::Quad {
                    bounds: Rectangle::new(Point::new(bounds.x, bounds.y + top), Size::new(bounds.width, *height)),
                    border: border::rounded(4).color(self.line_color).width(1),
                    ..Default::default()
                },
                self.color,
            );
        }
        self.editor.as_widget().draw(tree, renderer, theme, style, layout, cursor, viewport);
    }

    fn operate(
        &mut self,
        tree: &mut widget::Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn widget::Operation<()>,
    ) {
        self.editor.as_widget_mut().operate(tree, layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut widget::Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        self.editor
            .as_widget_mut()
            .update(tree, event, layout, cursor, renderer, clipboard, shell, viewport);
    }

    fn mouse_interaction(
        &self,
        tree: &widget::Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.editor.as_widget().mouse_interaction(tree, layout, cursor, viewport, renderer)
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut widget::Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        self.editor.as_widget_mut().overlay(tree, layout, renderer, viewport, translation)
    }
}
