use crate::Message;
use crate::components::cached_image::cached_image_path;
use crate::utils::project_dirs;
use crate::widgets::gif::Gif;
use iced::Element;
use crate::widgets::click_area::click_area;
use crate::widgets::zoom_image::zoom_image;
use iced::widget::container;

// The share of the window a picture may take, leaving a margin to click outside of it
const MAX_SHARE: f32 = 0.9;

// The original picture, scaled down to fit the window, to zoom into with the wheel. A click outside
// of it closes it.
pub fn c_expanded_image<'a>(
    identifier: &String,
    image_type: &String,
    (window_width, window_height): (f32, f32),
) -> Element<'a, Message> {
    let picture = if image_type == "gif" {
        let project_dirs = project_dirs();
        let mut image_path = project_dirs.unwrap().cache_dir().to_path_buf();
        image_path.push("image-cache");
        image_path.push(format!("{}.{}", identifier, image_type));
        container(Gif::new(image_path))
    } else {
        container(zoom_image(cached_image_path(identifier)))
    };

    click_area(
        picture
            .max_width(window_width * MAX_SHARE)
            .max_height(window_height * MAX_SHARE),
    )
    .on_enter(Message::EnterCenteredOverlay)
    .on_exit(Message::ExitCenteredOverlay)
    .into()
}
