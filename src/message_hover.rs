//! Which message the mouse is on. The bar of buttons sticks out over the message above, which the
//! mouse then enters too, but the message the bar belongs to is the one that counts.

use std::collections::HashSet;

#[derive(Debug, Default)]
pub struct MessageHover {
    entered: HashSet<String>,
    // The message whose bar the mouse is on, over another message
    bar: Option<String>,
}

impl MessageHover {
    pub fn enter(&mut self, id: String) {
        // Moving on over the bar says so again right after this
        self.bar = None;
        self.entered.insert(id);
    }

    pub fn enter_bar(&mut self, id: String) {
        self.bar = Some(id);
    }

    pub fn leave(&mut self, id: &str) {
        self.entered.remove(id);
        if self.bar.as_deref() == Some(id) {
            self.bar = None;
        }
    }

    pub fn is_on(&self, id: &str) -> bool {
        self.bar.as_deref().map_or(self.entered.contains(id), |bar| bar == id)
    }

    /// Whether another message's bar keeps the mouse from this one.
    pub fn is_covered(&self, id: &str) -> bool {
        self.bar.as_deref().is_some_and(|bar| bar != id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bar_wins_over_the_message_behind_it() {
        let mut hover = MessageHover::default();
        hover.enter("below".into());
        hover.enter("above".into());
        hover.enter_bar("below".into());
        assert!(hover.is_on("below") && !hover.is_on("above"));
        assert!(hover.is_covered("above") && !hover.is_covered("below"));

        // Off the bar, onto the message that was behind it
        hover.leave("below");
        assert!(hover.is_on("above") && !hover.is_covered("above"));
    }

    #[test]
    fn a_bar_that_went_away_doesnt_cover_anything_for_long() {
        let mut hover = MessageHover::default();
        hover.enter_bar("gone".into());
        hover.enter("here".into());
        assert!(hover.is_on("here") && !hover.is_covered("here"));
    }
}
