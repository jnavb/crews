use crate::Message;
use crate::widgets::{gif::Gif, viewport::ViewportHandler};
use bytes::Bytes;
use iced::widget::{container, image, space};
use iced::{Color, ContentFit, Element};
use std::collections::{HashMap, HashSet};
use std::time::Duration;
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};
use std::str::FromStr;
use crate::utils::{project_dirs, write_atomic};
use std::fs::create_dir_all;

// Extensions a still image can be cached under besides "jpeg". iced picks the decoder from the
// file extension, so a PNG saved as .jpeg fails to decode and renders as nothing. A GIF shows as
// its first frame.
const STILL_IMAGE_EXTENSIONS: [&str; 3] = ["png", "webp", "gif"];

fn image_cache_dir() -> PathBuf {
    let project_dirs = project_dirs();
    let mut cache_dir = project_dirs.unwrap().cache_dir().to_path_buf();
    cache_dir.push("image-cache");
    cache_dir
}

// The cache name of an inline message image. Its url is the most consistent id it has.
pub fn ams_image_identifier(url: &str) -> String {
    url.replace("https:", "")
        .replace("/", "")
        .replace(":", "") // Windows
}

// Removes the copies sent images were shown from until Teams echoed them back
pub fn remove_local_previews() {
    let prefix = ams_image_identifier(crate::attachments::LOCAL_PREVIEW_PREFIX);
    let dirs = [image_cache_dir(), image_cache_dir().join("small")];
    for entry in dirs.iter().flat_map(std::fs::read_dir).flatten().flatten() {
        if entry.file_name().to_string_lossy().starts_with(&prefix) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

// Path of a cached still image: whichever real format it was saved as, else the .jpeg path
pub fn cached_image_path(identifier: &str) -> PathBuf {
    let cache_dir = image_cache_dir();
    STILL_IMAGE_EXTENSIONS
        .iter()
        .map(|extension| cache_dir.join(format!("{}.{}", identifier, extension)))
        .find(|path| path.exists())
        .unwrap_or_else(|| cache_dir.join(format!("{}.jpeg", identifier)))
}

// The longest side of the copy of a big picture shown in a message, which is at most 400 points:
// sharp on a Retina screen up to 150% zoom
const SMALL_COPY_SIDE: u32 = 1200;

// Big pictures that couldn't be shrunk, so it isn't tried again on every redraw
static NOT_SHRUNK: LazyLock<Mutex<HashSet<PathBuf>>> = LazyLock::new(Default::default);

// The file to show for a picture inside a message. Every picture of the open chat stays decoded,
// on screen or not, and a 4K one takes 30 MB, so big ones are shown from a smaller copy made the
// first time. Opening the picture still shows the original.
pub fn inline_image_path(original: PathBuf, size: (u32, u32)) -> PathBuf {
    if size.0.max(size.1) <= SMALL_COPY_SIDE || NOT_SHRUNK.lock().unwrap().contains(&original) {
        return original;
    }
    let Some(copy) = small_copy_path(&original) else {
        return original;
    };
    if copy.exists() {
        return copy;
    }
    match write_small_copy(&original, &copy) {
        Ok(()) => copy,
        Err(e) => {
            eprintln!("Failed to shrink a picture: {}", e);
            NOT_SHRUNK.lock().unwrap().insert(original.clone());
            original
        }
    }
}

// image-cache/small/<name>.png. A PNG, to keep transparency.
fn small_copy_path(original: &std::path::Path) -> Option<PathBuf> {
    let mut name = original.file_name()?.to_os_string();
    name.push(".png");
    Some(original.parent()?.join("small").join(name))
}

fn write_small_copy(original: &std::path::Path, copy: &std::path::Path) -> Result<(), Box<dyn std::error::Error>> {
    // Turned upright like iced does with the original (it reads the EXIF orientation too)
    let mut decoder = ::image::ImageReader::open(original)?.with_guessed_format()?.into_decoder()?;
    let orientation = ::image::ImageDecoder::orientation(&mut decoder)?;
    let mut small = ::image::DynamicImage::from_decoder(decoder)?.thumbnail(SMALL_COPY_SIDE, SMALL_COPY_SIDE);
    small.apply_orientation(orientation);
    let mut bytes = std::io::Cursor::new(Vec::new());
    small.write_to(&mut bytes, ::image::ImageFormat::Png)?;
    if let Some(dir) = copy.parent() {
        create_dir_all(dir)?;
    }
    write_atomic(copy, bytes.get_ref())?;
    Ok(())
}

pub fn save_cached_image(identifier: String, extension: &str, bytes: Bytes) {
    let mut cache_dir = image_cache_dir();

    if !cache_dir.exists() {
        create_dir_all(&cache_dir).expect("Failed to create image-cache directory");
    }

    // Still images come back as JPEG, PNG, WebP or GIF; save them under their real extension
    let saved_as = match (extension, ::image::guess_format(&bytes)) {
        ("jpeg", Ok(::image::ImageFormat::Png)) => "png",
        ("jpeg", Ok(::image::ImageFormat::WebP)) => "webp",
        ("jpeg", Ok(::image::ImageFormat::Gif)) => "gif",
        _ => extension,
    };

    if saved_as != extension {
        // Drop a copy that an older build saved under the wrong extension
        let _ = std::fs::remove_file(cache_dir.join(format!("{}.jpeg", identifier)));
    }

    cache_dir.push(format!("{}.{}", identifier, saved_as));
    if !cache_dir.exists() {
        let _ = write_atomic(&cache_dir, &bytes);
    }
}

pub fn c_cached_image<'a>(
    identifier: String,
    on_enter_unique: Message,
    image_width: f32,
    image_height: f32,
    border_radius: f32,
) -> Element<'a, Message> {
    // Once cached the picture isn't fetched again: saving never replaces a cached copy, so another
    // download would be thrown away
    let image_path = cached_image_path(&identifier);
    if image_path.exists() {
        return container(
            image(image_path)
                .content_fit(ContentFit::Fill)
                .width(image_width)
                .height(image_height)
                .border_radius(border_radius),
        )
        .into();
    }

    c_placeholder(identifier, on_enter_unique, image_width, image_height)
}

// People's photos that are known to be one, or known to be initials
static PHOTOS: LazyLock<Mutex<HashMap<String, bool>>> = LazyLock::new(Default::default);

// A person's picture. Teams means photos to be round: around the circle it fills them up with a
// faded copy. Initials come as a plain square, and stay one.
pub fn c_person_picture<'a>(identifier: String, on_enter_unique: Message, size: f32) -> Element<'a, Message> {
    let known = PHOTOS.lock().unwrap().get(&identifier).copied();
    let photo = known.unwrap_or_else(|| {
        let path = cached_image_path(&identifier);
        if !path.exists() {
            return false;
        }
        let photo = ::image::ImageReader::open(path)
            .and_then(|reader| reader.with_guessed_format())
            .is_ok_and(|reader| reader.decode().is_ok_and(|picture| is_photo(&picture.to_rgb8())));
        PHOTOS.lock().unwrap().insert(identifier.clone(), photo);
        photo
    });
    c_cached_image(identifier, on_enter_unique, size, size, if photo { size / 2.0 } else { 4.0 })
}

// Initials have the same color all along the edge, give or take what JPEG does to it
fn is_photo(picture: &::image::RgbImage) -> bool {
    let (width, height) = picture.dimensions();
    let Some(first) = picture.pixels().next() else {
        return false;
    };
    picture.enumerate_pixels().any(|(x, y, pixel)| {
        (x == 0 || y == 0 || x == width - 1 || y == height - 1)
            && pixel.0.iter().zip(first.0).any(|(a, b)| a.abs_diff(b) > 12)
    })
}

// Grey box that fetches its picture the first time it is on screen. The trigger fills it: an
// empty one is never in the viewport, so it never fetches.
fn c_placeholder<'a>(
    identifier: String,
    on_enter_unique: Message,
    image_width: f32,
    image_height: f32,
) -> Element<'a, Message> {
    let trigger = space().width(iced::Length::Fill).height(iced::Length::Fill);
    container(ViewportHandler::new(trigger).on_enter_unique(identifier, on_enter_unique))
        .style(|_| container::Style {
            background: Some(
                Color::from_str("#b8b4b4")
                    .expect("Background color is invalid.")
                    .into(),
            ),

            ..Default::default()
        })
        .width(image_width)
        .height(image_height)
        .into()
}

// Image urls whose download failed (e.g. an expired signed link), so the view can show
// something else instead of an empty placeholder
static FAILED_DOWNLOADS: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(Default::default);

pub fn mark_download_failed(url: &str) {
    FAILED_DOWNLOADS.lock().unwrap().insert(url.to_string());
}

pub fn download_failed(url: &str) -> bool {
    FAILED_DOWNLOADS.lock().unwrap().contains(url)
}

// Seconds to wait before each new try of a picture whose download failed for a reason that may
// pass. Three tries at most, so a picture that keeps failing costs Teams four requests a session.
const RETRY_DELAYS: [u64; 3] = [30, 120, 600];

static FAILED_ATTEMPTS: LazyLock<Mutex<HashMap<String, usize>>> = LazyLock::new(Default::default);

// Counts a failed download of `url` and says how long to wait before trying it again, or None
// once it has had all its tries
pub fn next_retry(url: &str, retry_after: Option<u64>) -> Option<Duration> {
    let mut attempts = FAILED_ATTEMPTS.lock().unwrap();
    let attempt = attempts.entry(url.to_string()).or_default();
    let delay = retry_delay(*attempt, retry_after);
    *attempt += 1;
    delay
}

// The wait before try `attempt` + 1: the planned one, or longer when Teams asks for it
fn retry_delay(attempt: usize, retry_after: Option<u64>) -> Option<Duration> {
    RETRY_DELAYS
        .get(attempt)
        .map(|delay| Duration::from_secs((*delay).max(retry_after.unwrap_or(0))))
}

// Like c_cached_image, for an image whose url changes while the picture doesn't (card avatars
// come with a fresh signed token on every card). It's cached under the stable `identifier`, and
// each distinct url (`fetch_key`) is tried once until one of them succeeds. Once cached it isn't
// fetched again, since the old links on older cards have expired anyway.
pub fn c_cached_image_keyed<'a>(
    identifier: &str,
    fetch_key: String,
    on_enter_unique: Message,
    image_width: f32,
    image_height: f32,
    border_radius: f32,
) -> Element<'a, Message> {
    let image_path = cached_image_path(identifier);
    if image_path.exists() {
        return image(image_path)
            .content_fit(ContentFit::Fill)
            .width(image_width)
            .height(image_height)
            .border_radius(border_radius)
            .into();
    }

    // The trigger fills the placeholder: an empty one is never in the viewport, so it never fetches
    let trigger = space().width(iced::Length::Fill).height(iced::Length::Fill);
    container(ViewportHandler::new(trigger).on_enter_unique(fetch_key, on_enter_unique))
        .style(move |_| container::Style {
            background: Some(
                Color::from_str("#b8b4b4")
                    .expect("Background color is invalid.")
                    .into(),
            ),
            border: iced::border::rounded(border_radius),
            ..Default::default()
        })
        .width(image_width)
        .height(image_height)
        .into()
}

pub fn c_cached_gif<'a>(
    identifier: String,
    on_enter_unique: Message,
    image_width: f32,
    image_height: f32,
) -> Element<'a, Message> {
    let project_dirs = project_dirs();

    let mut image_path = project_dirs.unwrap().cache_dir().to_path_buf();
    image_path.push("image-cache");
    image_path.push(format!("{}.gif", identifier));
    if image_path.exists() {
        return container(
            Gif::new(image_path)
                .content_fit(ContentFit::Fill)
                .width(image_width.into())
                .height(image_height.into()),
        )
        .into();
    }

    c_placeholder(identifier, on_enter_unique, image_width, image_height)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initials_have_a_plain_edge_and_photos_dont() {
        let mut picture = ::image::RgbImage::from_pixel(64, 64, ::image::Rgb([235, 211, 225]));
        picture.put_pixel(30, 30, ::image::Rgb([80, 20, 60]));
        picture.put_pixel(63, 10, ::image::Rgb([230, 214, 222]));
        assert!(!is_photo(&picture));
        for x in 10..50 {
            picture.put_pixel(x, 63, ::image::Rgb([137, 138, 140]));
        }
        assert!(is_photo(&picture));
    }

    #[test]
    fn a_failing_picture_is_tried_three_more_times_further_apart() {
        let delays: Vec<_> = (0..5).map(|attempt| retry_delay(attempt, None)).collect();
        assert_eq!(
            delays,
            vec![
                Some(Duration::from_secs(30)),
                Some(Duration::from_secs(120)),
                Some(Duration::from_secs(600)),
                None,
                None
            ]
        );
    }

    #[test]
    fn throttling_waits_at_least_as_long_as_teams_asks() {
        assert_eq!(retry_delay(0, Some(90)), Some(Duration::from_secs(90)));
        assert_eq!(retry_delay(2, Some(90)), Some(Duration::from_secs(600)));
        assert_eq!(retry_delay(3, Some(90)), None);
    }

    #[test]
    fn each_picture_counts_its_own_tries() {
        let url = "https://ch-prod.asyncgw.teams.microsoft.com/v1/objects/test-retry/views/imgo";
        let other = "https://ch-prod.asyncgw.teams.microsoft.com/v1/objects/test-retry-other/views/imgo";
        assert_eq!(next_retry(url, None), Some(Duration::from_secs(30)));
        assert_eq!(next_retry(url, None), Some(Duration::from_secs(120)));
        assert_eq!(next_retry(other, None), Some(Duration::from_secs(30)));
        assert_eq!(next_retry(url, None), Some(Duration::from_secs(600)));
        assert_eq!(next_retry(url, None), None);
    }
}

#[cfg(test)]
mod small_copy_tests {
    use super::*;

    #[test]
    fn big_pictures_get_a_small_copy_and_the_rest_dont() {
        let dir = std::env::temp_dir().join(format!("crews-small-copy-{}", std::process::id()));
        create_dir_all(&dir).unwrap();
        let big = dir.join("big.png");
        ::image::RgbaImage::from_pixel(2400, 1000, ::image::Rgba([10, 20, 30, 128])).save(&big).unwrap();

        let copy = inline_image_path(big.clone(), (2400, 1000));
        assert_eq!(copy, dir.join("small").join("big.png.png"));
        let small = ::image::open(&copy).unwrap().to_rgba8();
        assert_eq!(small.dimensions(), (1200, 500));
        assert_eq!(small.get_pixel(600, 250).0, [10, 20, 30, 128]);

        assert_eq!(inline_image_path(big.clone(), (1200, 500)), big);
        let broken = dir.join("broken.png");
        std::fs::write(&broken, b"not a picture").unwrap();
        assert_eq!(inline_image_path(broken.clone(), (4000, 4000)), broken);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
