use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer;
use iced::advanced::widget::{self, Widget};
use iced::border;
use iced::mouse;
use iced::{Color, Element, Length, Rectangle, Size};

pub struct Circle {
    radius: f32,
    color: Color,
    line: Option<f32>, // How wide the line of a hollow one is
}

impl Circle {
    pub fn new(radius: f32, color: Color) -> Self {
        Self { radius, color, line: None }
    }
}

pub fn circle(radius: f32, color: Color) -> Circle {
    Circle::new(radius, color)
}

pub fn ring(radius: f32, line: f32, color: Color) -> Circle {
    Circle { line: Some(line), ..Circle::new(radius, color) }
}

impl<Message, Theme, Renderer> Widget<Message, Theme, Renderer> for Circle
where
    Renderer: renderer::Renderer,
{
    fn size(&self) -> Size<Length> {
        Size {
            width: Length::Shrink,
            height: Length::Shrink,
        }
    }

    fn layout(
        &mut self,
        _tree: &mut widget::Tree,
        _renderer: &Renderer,
        _limits: &layout::Limits,
    ) -> layout::Node {
        layout::Node::new(Size::new(self.radius * 2.0, self.radius * 2.0))
    }

    fn draw(
        &self,
        _state: &widget::Tree,
        renderer: &mut Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        renderer.fill_quad(
            renderer::Quad {
                bounds: layout.bounds(),
                border: border::rounded(self.radius).width(self.line.unwrap_or(0.0)).color(self.color),
                ..renderer::Quad::default()
            },
            if self.line.is_some() { Color::TRANSPARENT } else { self.color },
        );
    }
}

impl<Message, Theme, Renderer> From<Circle> for Element<'_, Message, Theme, Renderer>
where
    Renderer: renderer::Renderer,
{
    fn from(circle: Circle) -> Self {
        Self::new(circle)
    }
}
