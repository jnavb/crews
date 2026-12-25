// A picture that zooms inside its own frame.
//
// The wheel zooms at the mouse, and moving the mouse pans: at the top right of the frame it shows
// the top right of the picture. Dragging switches to panning by hand, where the wheel scrolls and
// Cmd + wheel (Ctrl elsewhere) zooms. A plain click, or zooming all the way out, switches back.
//
// What shows glides to where the mouse asks for, except that a dragged picture stays under the mouse.

use iced::advanced::image::{Handle, Image, Renderer as _};
use iced::advanced::{Clipboard, Layout, Renderer as _, Shell, Widget, layout, mouse, renderer, widget};
use iced::{
    ContentFit, Element, Event, Length, Point, Rectangle, Renderer, Rotation, Size, Vector, keyboard, window,
};
use std::time::{Duration, Instant};

use crate::Theme;

const MAX_ZOOM: f32 = 8.0;
// Points a wheel notch scrolls, and the points of trackpad scrolling that zoom by a factor of e
const LINE: f32 = 60.0;
const ZOOM_POINTS: f32 = 400.0;
// How far the mouse moves with the button down before it's a drag and not a click
const DRAG_THRESHOLD: f32 = 4.0;
// Seconds in which the view covers two thirds of the way to where it's going
const GLIDE: f32 = 0.05;
// Closer than this, in points, the view has arrived
const ARRIVED: f32 = 0.05;

pub struct ZoomImage {
    handle: Handle,
}

pub fn zoom_image(handle: impl Into<Handle>) -> ZoomImage {
    ZoomImage { handle: handle.into() }
}

// Which part of the picture shows. `focus` is 0 to 1 on each axis: 0 shows the left or top edge,
// 1 the right or bottom one.
#[derive(Debug, Clone, Copy, PartialEq)]
struct View {
    zoom: f32,
    focus: Point,
}

impl Default for View {
    fn default() -> Self {
        View { zoom: 1.0, focus: Point::new(0.5, 0.5) }
    }
}

impl View {
    fn is_zoomed(&self) -> bool {
        self.zoom > 1.0
    }

    // The mouse's place in the frame is the picture's place in the view
    fn follow(&mut self, at: Point, frame: Size) {
        self.focus = Point::new(fraction(at.x, frame.width), fraction(at.y, frame.height));
    }

    // Moves the picture by `delta` points, stopping at its edges
    fn pan(&mut self, delta: Vector, frame: Size) {
        let hidden = self.zoom - 1.0;
        self.focus = Point::new(
            fraction(self.focus.x * hidden * frame.width - delta.x, hidden * frame.width),
            fraction(self.focus.y * hidden * frame.height - delta.y, hidden * frame.height),
        );
    }

    // Keeps what is under the mouse there
    fn zoom_at(&mut self, at: Point, frame: Size, factor: f32) {
        let zoom = (self.zoom * factor).clamp(1.0, MAX_ZOOM);
        let axis = |focus: f32, at: f32, length: f32| {
            let on_picture = (at + focus * (self.zoom - 1.0) * length) / self.zoom;
            fraction(on_picture * zoom - at, (zoom - 1.0) * length)
        };
        self.focus = Point::new(
            axis(self.focus.x, at.x, frame.width),
            axis(self.focus.y, at.y, frame.height),
        );
        self.zoom = zoom;
    }

    // Moves towards `target` for a frame of `elapsed`. The edges of the picture move in proportion,
    // so while zooming what is under the mouse stays there, and the frame stays covered.
    // Returns whether it has arrived.
    fn glide(&mut self, target: View, frame: Size, elapsed: Duration) -> bool {
        let share = 1.0 - (-elapsed.as_secs_f32() / GLIDE).exp();
        let hidden = |view: &View| {
            let hidden = view.zoom - 1.0;
            Vector::new(view.focus.x * hidden, view.focus.y * hidden)
        };
        let (from, to) = (hidden(self), hidden(&target));
        let left = |from: f32, to: f32, length: f32| ((to - from) * (1.0 - share) * length).abs();
        if left(from.x, to.x, frame.width) < ARRIVED
            && left(from.y, to.y, frame.height) < ARRIVED
            && left(self.zoom, target.zoom, frame.width.max(frame.height)) < ARRIVED
        {
            *self = target;
            return true;
        }
        let now = from + (to - from) * share;
        self.zoom += (target.zoom - self.zoom) * share;
        self.focus = Point::new(fraction(now.x, self.zoom - 1.0), fraction(now.y, self.zoom - 1.0));
        false
    }

    fn picture_bounds(&self, frame: Rectangle) -> Rectangle {
        let hidden = self.zoom - 1.0;
        Rectangle {
            x: frame.x - self.focus.x * hidden * frame.width,
            y: frame.y - self.focus.y * hidden * frame.height,
            width: frame.width * self.zoom,
            height: frame.height * self.zoom,
        }
    }
}

fn fraction(part: f32, whole: f32) -> f32 {
    if whole > 0.0 { (part / whole).clamp(0.0, 1.0) } else { 0.5 }
}

#[derive(Debug, Clone, Copy)]
struct Press {
    last: Point,
    dragged: bool,
}

#[derive(Default)]
struct State {
    // Where the view is going, and what shows meanwhile
    view: View,
    shown: View,
    // When the last frame of the glide was, None when it isn't moving
    last_frame: Option<Instant>,
    // Panned by dragging instead of following the mouse
    by_hand: bool,
    press: Option<Press>,
    modifiers: keyboard::Modifiers,
}

impl<Message> Widget<Message, Theme, Renderer> for ZoomImage {
    fn tag(&self) -> widget::tree::Tag {
        widget::tree::Tag::of::<State>()
    }

    fn state(&self) -> widget::tree::State {
        widget::tree::State::new(State::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Shrink, Length::Shrink)
    }

    fn layout(&mut self, _tree: &mut widget::Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        iced::widget::image::layout(
            renderer,
            limits,
            &self.handle,
            Length::Shrink,
            Length::Shrink,
            None,
            ContentFit::Contain,
            Rotation::default(),
            false,
        )
    }

    fn update(
        &mut self,
        tree: &mut widget::Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();
        let frame = layout.bounds();
        let size = frame.size();
        let inside = cursor.position_in(frame);

        match event {
            Event::Window(window::Event::RedrawRequested(now)) if state.shown != state.view => {
                // After a pause the first frame counts as one at 60 Hz, and a late one isn't a jump
                let elapsed = state
                    .last_frame
                    .map_or(Duration::from_millis(16), |last| now.duration_since(last))
                    .min(Duration::from_millis(50));
                if state.shown.glide(state.view, size, elapsed) {
                    state.last_frame = None;
                } else {
                    state.last_frame = Some(*now);
                    shell.request_redraw();
                }
            }
            Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => state.modifiers = *modifiers,
            Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                let Some(at) = inside else { return };
                let scrolled = match *delta {
                    mouse::ScrollDelta::Lines { x, y } => Vector::new(x * LINE, y * LINE),
                    mouse::ScrollDelta::Pixels { x, y } => Vector::new(x, y),
                };
                if state.by_hand && !state.modifiers.command() {
                    state.view.pan(scrolled, size);
                } else {
                    state.view.zoom_at(at, size, (scrolled.y / ZOOM_POINTS).exp());
                    state.by_hand &= state.view.is_zoomed();
                }
                shell.capture_event();
                shell.request_redraw();
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if inside.is_some()
                    && let Some(last) = cursor.position()
                {
                    state.press = Some(Press { last, dragged: false });
                    shell.capture_event();
                }
            }
            // Not captured: the click area around it tracks whether the mouse is over the picture
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                if let Some(press) = &mut state.press {
                    let Some(now) = cursor.position() else { return };
                    if state.view.is_zoomed() && (press.dragged || now.distance(press.last) >= DRAG_THRESHOLD) {
                        state.view.pan(now - press.last, size);
                        state.shown.pan(now - press.last, size);
                        state.by_hand = true;
                        *press = Press { last: now, dragged: true };
                        shell.request_redraw();
                    }
                } else if !state.by_hand
                    && state.view.is_zoomed()
                    && let Some(at) = inside
                {
                    state.view.follow(at, size);
                    shell.request_redraw();
                }
            }
            // Captured wherever the mouse is, since a click outside closes the picture and a drag
            // may end there
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                if let Some(press) = state.press.take() {
                    if !press.dragged && state.by_hand {
                        state.by_hand = false;
                        if let Some(at) = inside {
                            state.view.follow(at, size);
                        }
                    }
                    shell.capture_event();
                    shell.request_redraw();
                }
            }
            _ => {}
        }
    }

    fn mouse_interaction(
        &self,
        tree: &widget::Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &Renderer,
    ) -> mouse::Interaction {
        let state = tree.state.downcast_ref::<State>();
        if state.press.is_some_and(|press| press.dragged) {
            mouse::Interaction::Grabbing
        } else if !cursor.is_over(layout.bounds()) {
            mouse::Interaction::default()
        } else if state.view.is_zoomed() {
            mouse::Interaction::Grab
        } else {
            mouse::Interaction::ZoomIn
        }
    }

    fn draw(
        &self,
        tree: &widget::Tree,
        renderer: &mut Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        let frame = layout.bounds();
        let shown = tree.state.downcast_ref::<State>().shown;
        let picture = shown.picture_bounds(frame);
        // On whole screen pixels it's at its sharpest, but would move in steps
        let snap = !shown.is_zoomed();
        // Its own layer, because the CPU renderer only clips a picture to its layer
        renderer.with_layer(frame, |renderer| {
            renderer.draw_image(Image { snap, ..Image::new(self.handle.clone()) }, picture, frame);
        });
    }
}

impl<'a, Message: 'a> From<ZoomImage> for Element<'a, Message> {
    fn from(image: ZoomImage) -> Self {
        Element::new(image)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: Rectangle = Rectangle { x: 100.0, y: 50.0, width: 800.0, height: 400.0 };

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.01
    }

    // The picture always covers the frame
    fn covers(view: &View) -> bool {
        let picture = view.picture_bounds(FRAME);
        picture.x <= FRAME.x + 0.01
            && picture.y <= FRAME.y + 0.01
            && picture.x + picture.width >= FRAME.x + FRAME.width - 0.01
            && picture.y + picture.height >= FRAME.y + FRAME.height - 0.01
    }

    #[test]
    fn unzoomed_fills_the_frame() {
        assert_eq!(View::default().picture_bounds(FRAME), FRAME);
    }

    #[test]
    fn the_mouse_at_the_top_right_shows_the_top_right() {
        let mut view = View { zoom: 3.0, ..View::default() };
        view.follow(Point::new(800.0, 0.0), FRAME.size());
        let picture = view.picture_bounds(FRAME);
        assert!(close(picture.x + picture.width, FRAME.x + FRAME.width));
        assert!(close(picture.y, FRAME.y));
    }

    #[test]
    fn zooming_keeps_what_is_under_the_mouse() {
        let at = Point::new(600.0, 100.0);
        let under = |view: &View| {
            let picture = view.picture_bounds(FRAME);
            ((FRAME.x + at.x - picture.x) / picture.width, (FRAME.y + at.y - picture.y) / picture.height)
        };
        let mut view = View { zoom: 2.0, focus: Point::new(0.4, 0.7) };
        let before = under(&view);
        view.zoom_at(at, FRAME.size(), 1.5);
        let after = under(&view);
        assert!(close(before.0, after.0) && close(before.1, after.1));

        // Following the mouse agrees with it, so the first move after a zoom doesn't jump
        let mut view = View::default();
        view.zoom_at(at, FRAME.size(), 2.5);
        let mut followed = view;
        followed.follow(at, FRAME.size());
        assert!(close(view.focus.x, followed.focus.x) && close(view.focus.y, followed.focus.y));
    }

    #[test]
    fn zoom_stays_in_range_and_covers_the_frame() {
        let mut view = View::default();
        view.zoom_at(Point::new(10.0, 390.0), FRAME.size(), 100.0);
        assert_eq!(view.zoom, MAX_ZOOM);
        assert!(covers(&view));
        view.zoom_at(Point::new(700.0, 20.0), FRAME.size(), 0.3);
        assert!(covers(&view));
        view.zoom_at(Point::new(700.0, 20.0), FRAME.size(), 0.001);
        assert!(!view.is_zoomed());
        assert_eq!(view.picture_bounds(FRAME), FRAME);
    }

    #[test]
    fn gliding_arrives_soon_without_leaving_the_mouse_or_the_frame() {
        let at = Point::new(600.0, 100.0);
        let mut target = View::default();
        target.zoom_at(at, FRAME.size(), 4.0);
        let mut shown = View::default();
        let mut frames = 0;
        while !shown.glide(target, FRAME.size(), Duration::from_millis(16)) {
            let picture = shown.picture_bounds(FRAME);
            assert!(close((FRAME.x + at.x - picture.x) / picture.width, 0.75));
            assert!(covers(&shown));
            frames += 1;
            assert!(frames < 60, "still moving after a second");
        }
        assert_eq!(shown, target);
    }

    #[test]
    fn dragging_moves_the_picture_with_the_mouse_up_to_its_edges() {
        let mut view = View { zoom: 2.0, ..View::default() };
        let before = view.picture_bounds(FRAME);
        view.pan(Vector::new(30.0, -20.0), FRAME.size());
        let after = view.picture_bounds(FRAME);
        assert!(close(after.x - before.x, 30.0) && close(after.y - before.y, -20.0));
        view.pan(Vector::new(5000.0, -5000.0), FRAME.size());
        assert_eq!(view.focus, Point::new(0.0, 1.0));
        assert!(covers(&view));
    }
}
