//! The menu a right click opens. The area goes around the whole window: it tells where the click
//! was before the widget under it says what it is, and shows the menu there while one is open.

use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, overlay, renderer, widget};
use iced::{Element, Event, Length, Point, Rectangle, Renderer, Size, Vector, keyboard, mouse, window};

use crate::Theme;

// Between the menu and the edges of the window
const MARGIN: f32 = 6.0;

pub fn context_menu_area<'a, Message: Clone + 'a>(
    content: impl Into<Element<'a, Message>>,
    menu: Option<(Point, Element<'a, Message>)>,
    on_right_press: fn(Point) -> Message,
    on_close: Message,
) -> Element<'a, Message> {
    let (at, menu) = match menu {
        Some((at, menu)) => (Some(at), menu),
        // Always there, so the tree keeps its shape
        None => (None, iced::widget::space().into()),
    };
    Element::new(ContextMenuArea { content: content.into(), menu, at, on_right_press, on_close })
}

struct ContextMenuArea<'a, Message> {
    content: Element<'a, Message>,
    menu: Element<'a, Message>,
    at: Option<Point>, // While the menu is open
    on_right_press: fn(Point) -> Message,
    on_close: Message,
}

#[derive(Default)]
struct State {
    control: bool,
    // The button went down as a Control-click, so its release is a right one too
    control_click: bool,
}

impl State {
    // A Control-click is a right click on a Mac, but arrives as a left one
    fn as_right_click(&mut self, event: &Event) -> Option<Event> {
        match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => {
                self.control = modifiers.control();
                None
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                self.control_click = cfg!(target_os = "macos") && self.control;
                self.control_click
                    .then_some(Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)))
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                std::mem::take(&mut self.control_click)
                    .then_some(Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Right)))
            }
            _ => None,
        }
    }
}

impl<Message: Clone> Widget<Message, Theme, Renderer> for ContextMenuArea<'_, Message> {
    fn tag(&self) -> widget::tree::Tag {
        widget::tree::Tag::of::<State>()
    }

    fn state(&self) -> widget::tree::State {
        widget::tree::State::new(State::default())
    }

    fn children(&self) -> Vec<widget::Tree> {
        vec![widget::Tree::new(&self.content), widget::Tree::new(&self.menu)]
    }

    fn diff(&self, tree: &mut widget::Tree) {
        tree.diff_children(&[&self.content, &self.menu]);
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(&mut self, tree: &mut widget::Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        self.content.as_widget_mut().layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut widget::Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn widget::Operation<()>,
    ) {
        self.content.as_widget_mut().operate(&mut tree.children[0], layout, renderer, operation);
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
        let right_click = tree.state.downcast_mut::<State>().as_right_click(event);
        let event = right_click.as_ref().unwrap_or(event);

        if let Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)) = event
            && let Some(position) = cursor.position()
        {
            shell.publish((self.on_right_press)(position));
        }

        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &widget::Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer)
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
        self.content.as_widget().draw(&tree.children[0], renderer, theme, style, layout, cursor, viewport);
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut widget::Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        let (content, menu) = tree.children.split_at_mut(1);
        match self.at {
            // Alone, so a click on the menu doesn't reach another overlay beneath it
            Some(at) => Some(overlay::Element::new(Box::new(Menu {
                content: &mut self.menu,
                tree: &mut menu[0],
                at,
                on_close: &self.on_close,
            }))),
            None => self.content.as_widget_mut().overlay(&mut content[0], layout, renderer, viewport, translation),
        }
    }
}

struct Menu<'a, 'b, Message> {
    content: &'b mut Element<'a, Message>,
    tree: &'b mut widget::Tree,
    at: Point,
    on_close: &'b Message,
}

// Down and right of the click, or as far as it fits in the window
fn place(at: Point, menu: Size, window: Size) -> Point {
    let fit = |at: f32, menu: f32, window: f32| at.min(window - menu - MARGIN).max(MARGIN);
    Point::new(fit(at.x, menu.width, window.width), fit(at.y, menu.height, window.height))
}

impl<Message: Clone> overlay::Overlay<Message, Theme, Renderer> for Menu<'_, '_, Message> {
    fn layout(&mut self, renderer: &Renderer, bounds: Size) -> layout::Node {
        let limits = layout::Limits::new(Size::ZERO, bounds);
        let node = self.content.as_widget_mut().layout(self.tree, renderer, &limits);
        let position = place(self.at, node.size(), bounds);
        node.move_to(position)
    }

    fn draw(
        &self,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
    ) {
        self.content.as_widget().draw(self.tree, renderer, theme, style, layout, cursor, &layout.bounds());
    }

    fn update(
        &mut self,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
    ) {
        self.content.as_widget_mut().update(
            self.tree,
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            &layout.bounds(),
        );

        match event {
            Event::Mouse(mouse::Event::ButtonPressed(button)) if !cursor.is_over(layout.bounds()) => {
                shell.publish(self.on_close.clone());
                // A right click somewhere else opens the menu there
                if *button != mouse::Button::Right {
                    shell.capture_event();
                }
            }
            // What is beneath stays as it was: the selection, the hovered message, the scroll position
            Event::Mouse(_) => shell.capture_event(),
            Event::Keyboard(keyboard::Event::KeyPressed { key, .. }) => match key {
                keyboard::Key::Named(keyboard::key::Named::Escape) => {
                    shell.publish(self.on_close.clone());
                    shell.capture_event();
                }
                // Alone these do nothing yet, as the Cmd of Cmd+C
                keyboard::Key::Named(
                    keyboard::key::Named::Control
                    | keyboard::key::Named::Super
                    | keyboard::key::Named::Meta
                    | keyboard::key::Named::Alt
                    | keyboard::key::Named::Shift,
                ) => {}
                _ => shell.publish(self.on_close.clone()),
            },
            Event::Window(window::Event::Unfocused | window::Event::Resized(_)) => {
                shell.publish(self.on_close.clone());
            }
            _ => {}
        }
    }

    fn mouse_interaction(&self, layout: Layout<'_>, cursor: mouse::Cursor, renderer: &Renderer) -> mouse::Interaction {
        if !cursor.is_over(layout.bounds()) {
            return mouse::Interaction::None;
        }
        match self.content.as_widget().mouse_interaction(self.tree, layout, cursor, &layout.bounds(), renderer) {
            mouse::Interaction::None => mouse::Interaction::Idle,
            interaction => interaction,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEFT_DOWN: Event = Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    const LEFT_UP: Event = Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));

    #[test]
    fn the_menu_stays_in_the_window() {
        let window = Size::new(800.0, 600.0);
        let menu = Size::new(200.0, 100.0);
        assert_eq!(place(Point::new(50.0, 60.0), menu, window), Point::new(50.0, 60.0));
        assert_eq!(place(Point::new(790.0, 590.0), menu, window), Point::new(594.0, 494.0));
        // Too small for the menu
        assert_eq!(place(Point::new(50.0, 60.0), menu, Size::new(100.0, 50.0)), Point::new(MARGIN, MARGIN));
    }

    #[test]
    fn a_control_click_is_a_right_click_on_a_mac() {
        let mut state = State::default();
        assert_eq!(state.as_right_click(&LEFT_DOWN), None);
        assert_eq!(state.as_right_click(&LEFT_UP), None);

        let held = keyboard::Event::ModifiersChanged(keyboard::Modifiers::CTRL);
        assert_eq!(state.as_right_click(&Event::Keyboard(held)), None);
        let (down, up) = (state.as_right_click(&LEFT_DOWN), state.as_right_click(&LEFT_UP));
        if cfg!(target_os = "macos") {
            assert_eq!(down, Some(Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right))));
            assert_eq!(up, Some(Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Right))));
        } else {
            assert_eq!((down, up), (None, None));
        }
        assert_eq!(state.as_right_click(&LEFT_UP), None);
    }
}
