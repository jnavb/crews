use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer, widget};
use iced::advanced::Renderer as _;
use iced::{Element, Event, Length, Point, Rectangle, Renderer, Size, Vector};

use crate::Theme;

// `bar` over the top right corner of `base`, sticking out `rise` above it. The bar takes no space,
// so it covers what is above. The click_area around both needs `on_overhang` to know about it.
pub fn raised<'a, Message: 'a>(
    base: impl Into<Element<'a, Message>>,
    bar: impl Into<Element<'a, Message>>,
    rise: f32,
    right: f32,
) -> Element<'a, Message> {
    Element::new(Raised { children: [base.into(), bar.into()], rise, right })
}

// Whether the cursor is over the bar, given the layout of a `raised`
pub fn is_over_bar(layout: Layout<'_>, cursor: mouse::Cursor) -> bool {
    layout.children().nth(1).is_some_and(|bar| cursor.is_over(bar.bounds()))
}

struct Raised<'a, Message> {
    children: [Element<'a, Message>; 2],
    rise: f32,
    right: f32,
}

impl<Message> Widget<Message, Theme, Renderer> for Raised<'_, Message> {
    fn size(&self) -> Size<Length> {
        self.children[0].as_widget().size()
    }

    fn children(&self) -> Vec<widget::Tree> {
        self.children.iter().map(widget::Tree::new).collect()
    }

    fn diff(&self, tree: &mut widget::Tree) {
        tree.diff_children(&self.children);
    }

    fn layout(&mut self, tree: &mut widget::Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        let [base, bar] = &mut self.children;
        let base = base.as_widget_mut().layout(&mut tree.children[0], renderer, limits);
        let size = base.size();
        let limits = layout::Limits::new(Size::ZERO, Size::new(size.width, f32::INFINITY));
        let bar = bar.as_widget_mut().layout(&mut tree.children[1], renderer, &limits);
        let x = size.width - bar.size().width - self.right;
        layout::Node::with_children(size, vec![base, bar.move_to(Point::new(x, -self.rise))])
    }

    fn operate(
        &mut self,
        tree: &mut widget::Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn widget::Operation<()>,
    ) {
        for ((child, tree), layout) in self.children.iter_mut().zip(&mut tree.children).zip(layout.children()) {
            child.as_widget_mut().operate(tree, layout, renderer, operation);
        }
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
        let over_bar = is_over_bar(layout, cursor);
        let children = self.children.iter_mut().zip(&mut tree.children).zip(layout.children());
        for (index, ((child, tree), layout)) in children.enumerate().rev() {
            // What is under the bar doesn't get the mouse
            let cursor = if index == 0 && over_bar { cursor.levitate() } else { cursor };
            child
                .as_widget_mut()
                .update(tree, event, layout, cursor, renderer, clipboard, shell, viewport);
            if shell.is_event_captured() {
                return;
            }
        }
    }

    fn mouse_interaction(
        &self,
        tree: &widget::Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        let index = usize::from(is_over_bar(layout, cursor));
        let Some(layout) = layout.children().nth(index) else {
            return mouse::Interaction::default();
        };
        self.children[index]
            .as_widget()
            .mouse_interaction(&tree.children[index], layout, cursor, viewport, renderer)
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
        let mut layouts = layout.children();
        let [base, bar] = &self.children;
        if let Some(layout) = layouts.next() {
            base.as_widget().draw(&tree.children[0], renderer, theme, style, layout, cursor, viewport);
        }
        // In a layer of its own, or the text it covers shows through
        if let Some(layout) = layouts.next().filter(|layout| layout.bounds().intersects(viewport)) {
            renderer.with_layer(*viewport, |renderer| {
                bar.as_widget().draw(&tree.children[1], renderer, theme, style, layout, cursor, viewport);
            });
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut widget::Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        overlay::from_children(&mut self.children, tree, layout, renderer, viewport, translation)
    }
}
