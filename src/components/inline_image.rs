use crate::Message;
use crate::components::cached_image::{ams_image_identifier, c_cached_image, cached_image_path, inline_image_path};
use crate::widgets::click_area::click_area;
use ::image::image_dimensions;
use iced::widget::{container, image};
use iced::{ContentFit, Element, mouse};

// A picture in a message, shown from the image cache and fetched from Teams' media service once
// it is on screen: the images in a message's HTML and the previews of attached image files.
// `size_hint` is the size the message gives, used until the image is downloaded.
pub fn c_inline_image<'a>(url: &str, size_hint: Option<(f32, f32)>) -> Element<'a, Message> {
    let identifier = ams_image_identifier(url);
    let path = cached_image_path(&identifier);
    let size = image_dimensions(&path).ok();
    let (width, height) = size
        .map(|(width, height)| (width as f32, height as f32))
        .or(size_hint)
        .unwrap_or((400.0, 400.0));
    let (width, height) = fit_inline_image(width, height);

    let picture = match size {
        Some(size) => container(
            image(inline_image_path(path, size))
                .content_fit(ContentFit::Fill)
                .width(width)
                .height(height)
                .border_radius(8.0),
        )
        .into(),
        // Not downloaded yet, or in a format whose size can't be read
        None => c_cached_image(
            identifier.clone(),
            Message::AuthorizeImage(url.to_string(), identifier.clone()),
            width,
            height,
            8.0,
        ),
    };

    click_area(picture)
    .on_press(Message::ExpandImage(identifier, "jpeg".to_string()))
    .interaction(mouse::Interaction::Pointer)
    .into()
}

// Shrinks a picture to fit the message column: big squares to 250, the rest to at most 400 wide
// or high
pub fn fit_inline_image(mut width: f32, mut height: f32) -> (f32, f32) {
    if width == height && width > 280.0 {
        width = 250.0;
        height = 250.0;
    }

    if width >= 420.0 {
        let factor = 400.0 / width;
        width = 400.0;
        height *= factor;
    }

    if height >= 380.0 {
        let factor = 400.0 / height;
        height = 400.0;
        width *= factor;
    }

    (width, height)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_pictures_keep_their_size() {
        assert_eq!(fit_inline_image(300.0, 150.0), (300.0, 150.0));
    }

    #[test]
    fn big_squares_become_250() {
        assert_eq!(fit_inline_image(1000.0, 1000.0), (250.0, 250.0));
    }

    #[test]
    fn wide_pictures_are_400_wide() {
        assert_eq!(fit_inline_image(800.0, 200.0), (400.0, 100.0));
    }

    #[test]
    fn tall_pictures_are_400_high() {
        let (width, height) = fit_inline_image(1336.0, 1536.0);
        assert_eq!(height, 400.0);
        assert!((width - 347.9).abs() < 0.1, "{}", width);
    }
}
