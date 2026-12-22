//! A chat lays out only its latest messages, and older ones once I scroll up to them. Laid out text
//! takes far more memory than the messages themselves: 20 MB for the 200 a chat loads.

use iced::advanced::widget::Id;
use iced::advanced::widget::operation::{Operation, Outcome, Scrollable};
use iced::widget::operation::AbsoluteOffset;
use iced::{Rectangle, Task, Vector};

use crate::Message;
use crate::message_kind::MessageKind;

const PAGE: usize = 40;
// No message is less high than this, so one page always fills the window and can be scrolled
const MIN_MESSAGE_HEIGHT: f32 = 16.0;
// Laid out above a message a search opened
const ABOVE_HIGHLIGHT: usize = 20;

/// How many of the messages, newest first, to lay out.
pub fn len(messages: &[crate::api::Message], pages: usize, window_height: f32, highlighted: Option<&str>) -> usize {
    let page = PAGE.max((window_height / MIN_MESSAGE_HEIGHT).ceil() as usize);
    let shown = messages
        .iter()
        .enumerate()
        .filter(|(_, message)| MessageKind::of(message) != MessageKind::Hidden)
        .nth(page * pages)
        .map_or(messages.len(), |(index, _)| index);
    let highlight = highlighted
        .and_then(|id| messages.iter().position(|message| message.id.as_deref() == Some(id)))
        .map_or(0, |index| index + 1 + ABOVE_HIGHLIGHT);
    shown.max(highlight).min(messages.len())
}

/// The number of pages that lays out more than `pages` does, or None when everything already is.
pub fn more_pages(
    messages: &[crate::api::Message],
    pages: usize,
    window_height: f32,
    highlighted: Option<&str>,
) -> Option<usize> {
    let current = len(messages, pages, window_height, highlighted);
    if current == messages.len() {
        return None;
    }
    (pages + 1..).find(|pages| len(messages, *pages, window_height, highlighted) > current)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    pub from_bottom: f32,
    pub content_height: f32,
}

/// Keeps what I'm reading where it is when a message lands below it.
pub fn hold_place(before: Place) -> Task<Message> {
    iced::advanced::widget::operate(HoldPlace(before)).discard()
}

struct HoldPlace(Place);

impl Operation<()> for HoldPlace {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<()>)) {
        operate(self);
    }

    fn scrollable(
        &mut self,
        id: Option<&Id>,
        _bounds: Rectangle,
        content_bounds: Rectangle,
        _translation: Vector,
        state: &mut dyn Scrollable,
    ) {
        if id == Some(&Id::new("conversation_column")) {
            state.scroll_to(AbsoluteOffset {
                x: None,
                y: Some(held_offset(self.0, content_bounds.height)),
            });
        }
    }

    fn finish(&self) -> Outcome<()> {
        Outcome::None
    }
}

fn held_offset(before: Place, content_height: f32) -> f32 {
    (before.from_bottom + content_height - before.content_height).max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(id: usize, kind: &str) -> crate::api::Message {
        serde_json::from_value(serde_json::json!({
            "id": id.to_string(),
            "messagetype": kind,
            "content": "hi",
            "from": "8:orgid:someone",
        }))
        .unwrap()
    }

    fn texts(count: usize) -> Vec<crate::api::Message> {
        (0..count).map(|id| message(id, "Text")).collect()
    }

    #[test]
    fn lays_out_a_page_at_a_time() {
        let messages = texts(100);
        assert_eq!(len(&messages, 1, 600.0, None), 40);
        assert_eq!(len(&messages, 2, 600.0, None), 80);
        assert_eq!(len(&messages, 3, 600.0, None), 100);
        assert_eq!(len(&messages[..10], 1, 600.0, None), 10);
        assert_eq!(len(&[], 1, 600.0, None), 0);
    }

    #[test]
    fn a_page_fills_a_tall_window() {
        assert_eq!(len(&texts(200), 1, 1600.0, None), 100);
    }

    #[test]
    fn messages_that_are_not_shown_do_not_count() {
        let mut messages: Vec<_> = (0..60).map(|id| message(id, "ThreadActivity/AddMember")).collect();
        messages.extend(texts(100));
        assert_eq!(len(&messages, 1, 600.0, None), 100);
    }

    #[test]
    fn a_search_hit_is_laid_out_with_messages_above_it() {
        let messages = texts(200);
        assert_eq!(len(&messages, 1, 600.0, Some("99")), 120);
        assert_eq!(len(&messages, 1, 600.0, Some("195")), 200);
        assert_eq!(len(&messages, 1, 600.0, Some("5")), 40);
        assert_eq!(len(&messages, 1, 600.0, Some("not loaded")), 40);
        // The next page is one that shows more than the hit already did
        assert_eq!(more_pages(&messages, 1, 600.0, Some("99")), Some(4));
        assert_eq!(more_pages(&messages, 1, 600.0, None), Some(2));
        assert_eq!(more_pages(&messages, 5, 600.0, None), None);
    }

    #[test]
    fn a_new_message_below_does_not_move_the_view() {
        let before = Place { from_bottom: 500.0, content_height: 2000.0 };
        assert_eq!(held_offset(before, 2060.0), 560.0);
        assert_eq!(held_offset(before, 2000.0), 500.0);
    }
}
