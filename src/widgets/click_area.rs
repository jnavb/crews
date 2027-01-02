use iced::advanced::{
    Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer, widget,
};
use iced::{Element, Event, Length, Point, Rectangle, Renderer, Size, Vector};
use iced::touch;

use crate::Theme;
use crate::widgets::raised::is_over_bar;

pub fn click_area<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
) -> ClickArea<'a, Message> {
    ClickArea::new(content)
}

pub struct ClickArea<'a, Message> {
    content: Element<'a, Message>,
    on_press: Option<Message>,
    // Built on the click, as it may hold a whole message
    on_right_press: Option<Box<dyn Fn() -> Message + 'a>>,
    on_enter: Option<Message>,
    on_exit: Option<Message>,
    on_move_in: Option<Message>,
    on_overhang: Option<Message>,
    covered: bool,
    interaction: Option<mouse::Interaction>,
}

#[derive(Default)]
struct State {
    is_hovered: bool,
    is_over_overhang: bool,
    is_pressed: bool,
    // Whether on_move_in has fired since the cursor last left
    moved_in: bool,
    bounds: Rectangle,
    cursor_position: Option<Point>,
}

impl<'a, Message> ClickArea<'a, Message> {
    pub fn new(content: impl Into<Element<'a, Message>>) -> Self {
        ClickArea {
            content: content.into(),
            on_press: None,
            on_right_press: None,
            on_enter: None,
            on_exit: None,
            on_move_in: None,
            on_overhang: None,
            covered: false,
            interaction: None,
        }
    }

    pub fn on_press(mut self, message: Message) -> Self {
        self.on_press = Some(message);
        self
    }

    pub fn on_right_press(mut self, message: impl Fn() -> Message + 'a) -> Self {
        self.on_right_press = Some(Box::new(message));
        self
    }

    pub fn on_enter(mut self, message: Message) -> Self {
        self.on_enter = Some(message);
        self
    }

    pub fn on_exit(mut self, message: Message) -> Self {
        self.on_exit = Some(message);
        self
    }

    // Like on_enter, but only when the mouse itself moves: not when the content shifts or
    // opens under a still cursor, so it doesn't steal a selection made with the keyboard.
    pub fn on_move_in(mut self, message: Message) -> Self {
        self.on_move_in = Some(message);
        self
    }

    // For a `raised` content: it stays hovered while the mouse is on the bar's part that sticks
    // out, and says so on every move there. That comes after the on_enter of what is behind it.
    pub fn on_overhang(mut self, message: Message) -> Self {
        self.on_overhang = Some(message);
        self
    }

    // Keeps the mouse from the content, as something else sticks out over it
    pub fn covered(mut self, covered: bool) -> Self {
        self.covered = covered;
        self
    }

    pub fn interaction(mut self, interaction: mouse::Interaction) -> Self {
        self.interaction = Some(interaction);
        self
    }
}

impl<Message> Widget<Message, Theme, Renderer> for ClickArea<'_, Message>
where
    Message: Clone,
{
    fn tag(&self) -> widget::tree::Tag {
        widget::tree::Tag::of::<State>()
    }

    fn state(&self) -> widget::tree::State {
        widget::tree::State::new(State::default())
    }

    fn children(&self) -> Vec<widget::Tree> {
        vec![widget::Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut widget::Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut widget::Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut widget::Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn widget::Operation<()>,
    ) {
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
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
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            if self.covered { cursor.levitate() } else { cursor },
            renderer,
            clipboard,
            shell,
            viewport,
        );

        if shell.is_event_captured() {
            return;
        }

        let state = tree.state.downcast_mut::<State>();
        let bounds = layout.bounds();
        let cursor_position = cursor.position();

        if state.cursor_position != cursor_position || state.bounds != bounds {
            // Back from the overhang counts as entering again
            let was_hovered = state.is_hovered && !state.is_over_overhang;
            let was_anywhere = state.is_hovered;
            state.is_over_overhang =
                self.on_overhang.is_some() && !cursor.is_over(bounds) && is_over_bar(layout, cursor);
            state.is_hovered = cursor.is_over(bounds) || state.is_over_overhang;
            state.cursor_position = cursor_position;
            state.bounds = bounds;

            match (&self.on_enter, &self.on_exit) {
                (Some(on_enter), _) if cursor.is_over(bounds) && !was_hovered => {
                    shell.publish(on_enter.clone());
                }
                (_, Some(on_exit)) if !state.is_hovered && was_anywhere => {
                    shell.publish(on_exit.clone());
                }
                _ => {}
            }
            if state.is_over_overhang
                && let Some(on_overhang) = &self.on_overhang
            {
                shell.publish(on_overhang.clone());
            }
        }

        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerPressed { .. }) => {
                if self.on_press.is_some() && cursor.is_over(bounds) {
                    state.is_pressed = true;
                    shell.capture_event();
                }
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)) => {
                if let Some(on_right_press) = &self.on_right_press
                    && cursor.is_over(bounds)
                {
                    shell.publish(on_right_press());
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                if state.is_pressed && !cursor.is_over(bounds) {
                    state.is_pressed = false;
                }

                if let Some(on_move_in) = &self.on_move_in
                    && cursor.is_over(bounds)
                    && !state.moved_in
                {
                    shell.publish(on_move_in.clone());
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerLifted { .. }) => {
                if let Some(on_press) = &self.on_press {
                    if state.is_pressed {
                        state.is_pressed = false;
                        if cursor.is_over(bounds) {
                            shell.publish(on_press.clone());
                        }
                    }
                }
            }
            Event::Touch(touch::Event::FingerLost { .. }) => {
                state.is_pressed = false;
            }
            _ => {}
        }

        state.moved_in = cursor.is_over(bounds)
            && (state.moved_in || matches!(event, Event::Mouse(mouse::Event::CursorMoved { .. })));
    }

    fn mouse_interaction(
        &self,
        _tree: &widget::Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &Renderer,
    ) -> mouse::Interaction {
        if let Some(interaction) = self.interaction {
            if cursor.is_over(layout.bounds()) {
                return interaction;
            }
        }
        if cursor.is_over(layout.bounds()) && self.on_press.is_some() {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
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
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut widget::Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

impl<'a, Message> From<ClickArea<'a, Message>> for Element<'a, Message>
where
    Message: Clone + 'a,
{
    fn from(click_area: ClickArea<'a, Message>) -> Self {
        Element::new(click_area)
    }
}
