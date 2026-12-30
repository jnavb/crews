// A message being written: the editor's plain text plus the ranges styled over it (bold, a
// mention, a code block…). Every edit goes through Draft::perform, which moves the ranges along
// with the text so they can't drift from it. Nothing else can edit the text: Draft only derefs to
// the editor's Content for reading.
use crate::parsing::parse_message_markdown;
use crate::style::{self, Theme};
use iced::Font;
use iced::advanced::text::highlighter::{self, Highlighter};
use iced::font::{Style as FontStyle, Weight};
use iced::widget::text_editor::{Action, Content, Cursor, Edit, Motion, Position};
use linkify::{LinkFinder, LinkKind};
use std::ops::{Deref, Range};
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpanKind {
    Bold,
    Italic,
    Underline,
    Strikethrough,
    InlineCode,
    // Always whole lines
    CodeBlock,
    Link(String),
    // Sent as one Teams mention per word of the name, as Teams does so a mention can be shortened
    Mention { mri: String, name: String },
    // Markdown or an address the user turned back into plain text: sent exactly as it reads, not
    // formatted or linked
    Literal,
}

impl SpanKind {
    // Text typed right at the end continues the style, like in Teams or Word. Not code, links or mentions.
    fn grows_at_end(&self) -> bool {
        matches!(
            self,
            SpanKind::Bold | SpanKind::Italic | SpanKind::Underline | SpanKind::Strikethrough | SpanKind::CodeBlock
        )
    }

    // An edit inside it breaks it, so it's dropped instead of resized: a mention must read its
    // name, and a link its address, or it would point somewhere other than what it shows
    fn is_atomic(&self) -> bool {
        matches!(self, SpanKind::Mention { .. } | SpanKind::Link(_))
    }

    // The styles that wrap text, as opposed to code, links and mentions that replace it in the HTML
    fn style(&self) -> Option<(char, &'static str)> {
        match self {
            SpanKind::Bold => Some(('b', "strong")),
            SpanKind::Italic => Some(('i', "i")),
            SpanKind::Underline => Some(('u', "u")),
            SpanKind::Strikethrough => Some(('s', "s")),
            _ => None,
        }
    }
}

// Byte offsets into the draft's text, its lines joined by \n
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    pub range: Range<usize>,
    pub kind: SpanKind,
}

// A draft without its editor: what's kept while a message is sent, to restore it if sending fails
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DraftText {
    pub text: String,
    pub spans: Vec<Span>,
}

#[derive(Debug)]
pub struct Draft {
    content: Content,
    spans: Vec<Span>,
    // Styles switched on or off with nothing selected, for what's typed next at the cursor. Moving
    // the cursor forgets them.
    typing: Vec<(SpanKind, bool)>,
    // The draft and cursor just before typed markdown became a style or an address a link, for
    // Backspace to undo it
    before_markdown: Option<(DraftText, usize)>,
    // Undo steps, each the draft and cursor before it, and the steps undone for redo
    undo: Vec<(DraftText, usize)>,
    redo: Vec<(DraftText, usize)>,
    // What the last edit was, so typing a word or a run of deletions undoes in one step
    last_edit: Option<EditKind>,
}

const MAX_UNDO: usize = 200;
// Each step keeps a whole copy of the draft, so a large paste can't hold hundreds of copies
const MAX_UNDO_BYTES: usize = 2_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EditKind {
    Typing { after_space: bool },
    Deleting,
}

impl Default for Draft {
    fn default() -> Self {
        Self::from(DraftText::default())
    }
}

impl From<DraftText> for Draft {
    fn from(draft: DraftText) -> Self {
        let mut spans = draft.spans;
        normalize(&mut spans, &draft.text);
        Self {
            content: Content::with_text(&draft.text),
            spans,
            typing: Vec::new(),
            before_markdown: None,
            undo: Vec::new(),
            redo: Vec::new(),
            last_edit: None,
        }
    }
}

impl Deref for Draft {
    type Target = Content;

    fn deref(&self) -> &Content {
        &self.content
    }
}

impl Draft {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn content(&self) -> &Content {
        &self.content
    }

    // The lines joined by \n whatever their own ending, which is what span offsets count in
    pub fn text(&self) -> String {
        self.content.lines().map(|line| line.text.into_owned()).collect::<Vec<_>>().join("\n")
    }

    pub fn spans(&self) -> &[Span] {
        &self.spans
    }

    pub fn to_text(&self) -> DraftText {
        DraftText {
            text: self.text(),
            spans: self.spans.clone(),
        }
    }

    pub fn perform(&mut self, action: Action) {
        if !action.is_edit() {
            self.typing.clear();
            self.before_markdown = None;
            self.last_edit = None;
            self.content.perform(action);
            return;
        }
        // Backspace right after "*word*" became italic gives the asterisks back instead
        if matches!(action, Action::Edit(Edit::Backspace)) && self.content.selection().is_none() {
            if let Some(snapshot) = self.before_markdown.take() {
                self.restore(snapshot);
                return;
            }
        }
        if self.content.selection().is_none() {
            let cursor = self.cursor_offset();
            let block = self.code_block_at(cursor).map(|index| (index, self.spans[index].range.clone()));
            match (&action, block) {
                // The Enter many type after ``` out of habit: the block is open already
                (Action::Edit(Edit::Enter), Some((_, block))) if block.is_empty() && self.before_markdown.is_some() => {
                    self.before_markdown = None;
                    return;
                }
                // Backspace at the start of a block makes it plain text again
                (Action::Edit(Edit::Backspace), Some((index, block))) if block.start == cursor => {
                    self.force_checkpoint();
                    self.spans.remove(index);
                    return;
                }
                _ => {}
            }
        }
        // A word typed, or a run of deletions, is one undo step; anything else is one of its own
        let kind = match action {
            Action::Edit(Edit::Insert(char)) => Some(EditKind::Typing { after_space: char.is_whitespace() }),
            Action::Edit(Edit::Backspace | Edit::Delete) => Some(EditKind::Deleting),
            _ => None,
        };
        let continues = match (self.last_edit, kind) {
            (Some(EditKind::Typing { after_space }), Some(EditKind::Typing { after_space: space })) => !after_space || space,
            (Some(EditKind::Deleting), Some(EditKind::Deleting)) => true,
            _ => false,
        };
        if !continues {
            self.checkpoint();
        }
        self.last_edit = kind;
        self.before_markdown = None;
        // Backspace at the end of a mention takes its last word off, as in Teams, and the last one
        // takes it all
        if matches!(action, Action::Edit(Edit::Backspace)) && self.content.selection().is_none() {
            let cursor = self.cursor_offset();
            let mention = self.spans.iter().find_map(|span| match &span.kind {
                SpanKind::Mention { mri, name } if span.range.end == cursor => {
                    Some((span.range.clone(), mri.clone(), name.clone()))
                }
                _ => None,
            });
            if let Some((range, mri, name)) = mention {
                self.typing.clear();
                let kept = name.rfind(char::is_whitespace).map(|cut| name[..cut].trim_end().to_string());
                let removed = range.start + kept.as_ref().map_or(0, String::len)..range.end;
                let text = self.text();
                self.content.move_to(Cursor {
                    position: position(&text, removed.end),
                    selection: Some(position(&text, removed.start)),
                });
                self.edit(Action::Edit(Edit::Backspace));
                if let Some(kept) = kept {
                    let range = range.start..range.start + kept.len();
                    self.spans.push(Span { range, kind: SpanKind::Mention { mri, name: kept } });
                    let text = self.text();
                    normalize(&mut self.spans, &text);
                }
                return;
            }
        }
        if matches!(action, Action::Edit(Edit::Enter)) {
            // A new line leaves inline code switched on for typing
            self.typing.retain(|(kind, _)| *kind != SpanKind::InlineCode);
            if self.content.selection().is_none() && self.code_block_enter() {
                return;
            }
        }
        let typed = match action {
            Action::Edit(Edit::Insert(char)) => Some(char),
            _ => None,
        };
        let ends_word = typed.is_some_and(char::is_whitespace) || matches!(action, Action::Edit(Edit::Enter));
        let Some(change) = self.edit(action) else {
            return;
        };
        if ends_word {
            self.link_before(change.start);
        }
        if change.inserted > 0 && !self.typing.is_empty() {
            let range = change.start..change.start + change.inserted;
            for (kind, on) in self.typing.clone() {
                if on {
                    self.spans.push(Span { range: range.clone(), kind });
                } else {
                    remove_kind(&mut self.spans, &kind, range.clone());
                }
            }
            let text = self.text();
            normalize(&mut self.spans, &text);
        }
        if let Some(marker) = typed {
            self.apply_markdown(marker);
        }
    }

    pub fn in_code_block(&self) -> bool {
        self.code_block_at(self.cursor_offset()).is_some()
    }

    fn code_block_at(&self, at: usize) -> Option<usize> {
        self.spans
            .iter()
            .position(|span| span.kind == SpanKind::CodeBlock && span.range.start <= at && at <= span.range.end)
    }

    // Enter at the end of a line of just ``` starts a code block there. On the last line of a
    // block, when it's empty or ```, Enter ends the block instead of adding a line.
    fn code_block_enter(&mut self) -> bool {
        let text = self.text();
        let cursor = self.cursor_offset();
        let line_start = text[..cursor].rfind('\n').map_or(0, |index| index + 1);
        let line_end = cursor + text[cursor..].find('\n').unwrap_or(text.len() - cursor);
        if cursor != line_end {
            return false;
        }
        let line = text[line_start..line_end].trim();
        let fence = line.strip_prefix("```").is_some_and(|rest| !rest.contains([' ', '`']));
        let block = self.code_block_at(cursor).map(|index| self.spans[index].range.clone());
        match block {
            None if fence => {
                self.clear(line_start..line_end);
                self.spans.push(Span { range: line_start..line_start, kind: SpanKind::CodeBlock });
            }
            Some(block) if block.end == line_end && (line.is_empty() || line == "```") => {
                self.clear(line_start..line_end);
                self.spans.retain(|span| !(span.kind == SpanKind::CodeBlock && span.range.start == block.start));
                if block.start < line_start {
                    self.spans.push(Span { range: block.start..line_start - 1, kind: SpanKind::CodeBlock });
                }
            }
            _ => return false,
        }
        let text = self.text();
        normalize(&mut self.spans, &text);
        self.move_cursor(line_start);
        true
    }

    // Typing ``` at the start of a line opens a code block there, and at the end of a block closes it
    fn code_fence(&mut self) -> bool {
        let text = self.text();
        let cursor = self.cursor_offset();
        let line_start = text[..cursor].rfind('\n').map_or(0, |index| index + 1);
        if !text[line_start..cursor].ends_with("```") {
            return false;
        }
        let fence = cursor - 3..cursor;
        if let Some(index) = self.code_block_at(cursor) {
            let block = self.spans[index].range.clone();
            if block.end != cursor || text[block.start..fence.start].trim().is_empty() {
                return false;
            }
            self.force_checkpoint();
            let snapshot = (self.to_text(), cursor);
            // On a line of its own, the line goes too
            let start = if fence.start == line_start { line_start - 1 } else { fence.start };
            self.clear(start..fence.end);
            self.leave_code_block();
            self.before_markdown = Some(snapshot);
            return true;
        }
        let literal = self.spans.iter().any(|span| {
            matches!(span.kind, SpanKind::InlineCode | SpanKind::Literal)
                && span.range.start < fence.end
                && fence.start < span.range.end
        });
        if literal || !text[line_start..fence.start].trim().is_empty() {
            return false;
        }
        self.checkpoint_as_literal(fence);
        self.clear(line_start..cursor);
        self.spans.push(Span { range: line_start..line_start, kind: SpanKind::CodeBlock });
        let text = self.text();
        normalize(&mut self.spans, &text);
        self.move_cursor(line_start);
        true
    }

    // The cursor goes from a code block to the line below it, added when there's none
    fn leave_code_block(&mut self) {
        let Some(index) = self.code_block_at(self.cursor_offset()) else {
            return;
        };
        let block = self.spans[index].range.clone();
        if block.end == self.text().len() {
            self.move_cursor(block.end);
            self.edit(Action::Edit(Edit::Enter));
            // The block grew with the line
            self.spans.retain(|span| !(span.kind == SpanKind::CodeBlock && span.range.start == block.start));
            self.spans.push(Span { range: block.clone(), kind: SpanKind::CodeBlock });
            let text = self.text();
            normalize(&mut self.spans, &text);
        }
        self.move_cursor(block.end + 1);
    }

    // The down arrow. At the end of a code block with nothing below, it goes on to a new line there.
    pub fn move_down(&mut self) {
        let cursor = self.cursor_offset();
        let at_end = self.content.selection().is_none()
            && cursor == self.text().len()
            && self.code_block_at(cursor).is_some();
        if at_end {
            self.force_checkpoint();
            self.typing.clear();
            self.before_markdown = None;
            self.leave_code_block();
            return;
        }
        let before = self.content.cursor().position;
        self.perform(Action::Move(Motion::Down));
        // From the middle of the last line, first to its end
        if self.content.cursor().position == before && self.in_code_block() {
            self.perform(Action::Move(Motion::End));
        }
    }

    // The lines of each code block, for the box drawn behind them
    pub fn code_block_lines(&self) -> Vec<Range<usize>> {
        let text = self.text();
        let line = |at: usize| text[..at].matches('\n').count();
        self.spans
            .iter()
            .filter(|span| span.kind == SpanKind::CodeBlock)
            .map(|span| line(span.range.start)..line(span.range.end) + 1)
            .collect()
    }

    // Deletes the text in the range, if there's any
    fn clear(&mut self, range: Range<usize>) {
        if range.is_empty() {
            return;
        }
        let text = self.text();
        self.content.move_to(Cursor {
            position: position(&text, range.end),
            selection: Some(position(&text, range.start)),
        });
        self.edit(Action::Edit(Edit::Backspace));
    }

    // Applies an edit to the text and moves the spans along with it
    fn edit(&mut self, action: Action) -> Option<Change> {
        let before = self.text();
        self.content.perform(action);
        let after = self.text();
        if before == after {
            return None;
        }
        let cursor = offset(&after, self.content.cursor().position);
        let change = Change::between(&before, &after, cursor);
        self.spans = std::mem::take(&mut self.spans)
            .into_iter()
            .filter_map(|span| change.apply(span))
            .collect();
        normalize(&mut self.spans, &after);
        Some(change)
    }

    fn move_cursor(&mut self, at: usize) {
        let text = self.text();
        self.content.move_to(Cursor { position: position(&text, at), selection: None });
    }

    // Before a conversion: its undo step, and what Backspace right after goes back to, both keep
    // the typed text as it reads, so it's then sent literally rather than formatted or linked
    fn checkpoint_as_literal(&mut self, typed: Range<usize>) {
        self.force_checkpoint();
        let mut draft = self.to_text();
        draft.spans.push(Span { range: typed, kind: SpanKind::Literal });
        normalize(&mut draft.spans, &draft.text);
        let snapshot = (draft, self.cursor_offset());
        if let Some(last) = self.undo.last_mut() {
            *last = snapshot.clone();
        }
        self.before_markdown = Some(snapshot);
    }

    // A conversion right after typing is its own undo step, and typing after it starts a new one
    fn force_checkpoint(&mut self) {
        self.last_edit = None;
        self.checkpoint();
    }

    // Saves the draft as it is as an undo step, unless it's the last one already
    fn checkpoint(&mut self) {
        let snapshot = (self.to_text(), self.cursor_offset());
        if self.undo.last().is_some_and(|last| last.0 == snapshot.0) {
            return;
        }
        self.undo.push(snapshot);
        while self.undo.len() > MAX_UNDO
            || (self.undo.len() > 1 && self.undo.iter().map(|(draft, _)| draft.text.len()).sum::<usize>() > MAX_UNDO_BYTES)
        {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    pub fn undo(&mut self) {
        let current = self.to_text();
        // A step that reads like the draft already does, as after Backspace undid a conversion,
        // would do nothing visible
        while let Some(snapshot) = self.undo.pop() {
            if snapshot.0 != current {
                self.redo.push((current, self.cursor_offset()));
                self.restore(snapshot);
                return;
            }
        }
    }

    pub fn redo(&mut self) {
        if let Some(snapshot) = self.redo.pop() {
            self.undo.push((self.to_text(), self.cursor_offset()));
            self.restore(snapshot);
        }
    }

    fn restore(&mut self, (draft, cursor): (DraftText, usize)) {
        self.content = Content::with_text(&draft.text);
        self.spans = draft.spans;
        normalize(&mut self.spans, &draft.text);
        self.move_cursor(cursor.min(draft.text.len()));
        self.typing.clear();
        self.before_markdown = None;
        self.last_edit = None;
    }

    // The web address that ends right before `at`, where a space or line break was just typed,
    // becomes a link. Its punctuation can sit in between, as in "see www.google.es, then".
    fn link_before(&mut self, at: usize) {
        let text = self.text();
        let word_start = text[..at].rfind(char::is_whitespace).map_or(0, |index| index + 1);
        let Some((range, url)) = find_links(&text, &self.spans)
            .into_iter()
            .find(|(range, _)| word_start <= range.start && range.end <= at)
        else {
            return;
        };
        self.checkpoint_as_literal(range.clone());
        self.spans.push(Span { range, kind: SpanKind::Link(url) });
        normalize(&mut self.spans, &text);
    }

    // Typed markdown becomes the style as its closing marker is typed: *italic* or _italic_,
    // **bold**, ~~strikethrough~~ and `code`, not in code
    fn apply_markdown(&mut self, marker: char) {
        if marker == '`' && self.code_fence() {
            return;
        }
        let text = self.text();
        let cursor = self.cursor_offset();
        let line_start = text[..cursor].rfind('\n').map_or(0, |index| index + 1);
        let fences = text[..line_start].lines().filter(|line| line.trim_start().starts_with("```")).count();
        if fences % 2 == 1 {
            return;
        }
        let Some((open, len, kind)) = markdown_style(&text[line_start..cursor], marker) else {
            return;
        };
        let open = line_start + open;
        let in_code = self.spans.iter().any(|span| {
            matches!(span.kind, SpanKind::InlineCode | SpanKind::CodeBlock | SpanKind::Link(_) | SpanKind::Literal)
                && span.range.start < cursor
                && open < span.range.end
        });
        if in_code {
            return;
        }
        self.checkpoint_as_literal(open..cursor);
        self.clear(cursor - len..cursor);
        self.clear(open..open + len);
        let styled = open..cursor - 2 * len;
        self.spans.push(Span { range: styled.clone(), kind: kind.clone() });
        let text = self.text();
        normalize(&mut self.spans, &text);
        self.move_cursor(styled.end);
        // What's typed next carries on unstyled, though the style would grow at its end
        self.typing.retain(|(typing, _)| *typing != kind);
        self.typing.push((kind, false));
    }

    // The byte range of the selection, if there is one
    pub fn selected_range(&self) -> Option<Range<usize>> {
        let cursor = self.content.cursor();
        let text = self.text();
        let (head, anchor) = (offset(&text, cursor.position), offset(&text, cursor.selection?));
        let (low, high) = (head.min(anchor), head.max(anchor));
        // A double or triple click selects the whole word or line around the two positions
        let selected = self.content.selection()?.replace("\r\n", "\n");
        text.match_indices(&selected)
            .map(|(start, _)| start..start + selected.len())
            .find(|range| range.start <= low && high <= range.end)
            .or_else(|| (low < high).then_some(low..high))
    }

    // Styles the selection, or takes the style off when all of it has it already. With nothing
    // selected it switches the style for what's typed next at the cursor.
    pub fn toggle(&mut self, kind: SpanKind) {
        let text = self.text();
        // A code block works on the cursor's line rather than on what's typed next
        if kind == SpanKind::CodeBlock && self.selected_range().is_none() {
            let cursor = self.cursor_offset();
            let block = self.code_block_at(cursor);
            self.force_checkpoint();
            match block {
                Some(index) => {
                    self.spans.remove(index);
                }
                None => self.spans.push(Span { range: cursor..cursor, kind }),
            }
            normalize(&mut self.spans, &text);
            return;
        }
        let Some(range) = self.selected_range() else {
            let cursor = self.cursor_offset();
            let active = match self.typing.iter().find(|(typing, _)| *typing == kind) {
                Some((_, on)) => *on,
                None => self.spans.iter().any(|span| {
                    span.kind == kind
                        && span.range.start < cursor
                        && (cursor < span.range.end || (cursor == span.range.end && kind.grows_at_end()))
                }),
            };
            self.typing.retain(|(typing, _)| *typing != kind);
            self.typing.push((kind, !active));
            return;
        };
        self.force_checkpoint();
        let range = if kind == SpanKind::CodeBlock {
            // A selection ending with its line break (a triple click) stops at that line
            let end = if range.end > range.start && text[..range.end].ends_with('\n') { range.end - 1 } else { range.end };
            whole_lines(&text, range.start..end)
        } else {
            range
        };
        let covered = self
            .spans
            .iter()
            .any(|span| span.kind == kind && span.range.start <= range.start && range.end <= span.range.end);
        if covered {
            remove_kind(&mut self.spans, &kind, range);
        } else {
            self.spans.push(Span { range, kind });
        }
        normalize(&mut self.spans, &text);
    }

    // The cursor as a byte offset into the text
    pub fn cursor_offset(&self) -> usize {
        offset(&self.text(), self.content.cursor().position)
    }

    // Selects the byte range, so what's typed or pasted next replaces it
    pub fn select(&mut self, range: Range<usize>) {
        self.typing.clear();
        self.before_markdown = None;
        let text = self.text();
        self.content.move_to(Cursor {
            position: position(&text, range.end),
            selection: (range.start != range.end).then(|| position(&text, range.start)),
        });
    }

    // Puts the name at the cursor as one mention, replacing the selection
    pub fn insert_mention(&mut self, name: &str, mri: &str) {
        self.perform(Action::Edit(Edit::Paste(Arc::new(name.to_string()))));
        let text = self.text();
        let end = offset(&text, self.content.cursor().position);
        let Some(start) = end.checked_sub(name.len()) else {
            return;
        };
        // Text pasted right after a style takes it on, a mention shouldn't
        self.spans = std::mem::take(&mut self.spans)
            .into_iter()
            .flat_map(|span| {
                if span.range.start < start && span.range.end == end && !span.kind.is_atomic() {
                    vec![Span { range: span.range.start..start, kind: span.kind }]
                } else {
                    vec![span]
                }
            })
            .collect();
        self.spans.push(Span {
            range: start..end,
            kind: SpanKind::Mention { mri: mri.to_string(), name: name.to_string() },
        });
        normalize(&mut self.spans, &text);
    }

    // What the editor shows for the spans, per line. It can only change the color and font of text:
    // there's no background, underline or strikethrough, so code gets a color of its own.
    pub fn highlights(&self, theme: &Theme) -> Vec<LineFormat> {
        let text = self.text();
        let mut formats = Vec::new();
        let mut line_start = 0;
        for (index, line) in text.split('\n').enumerate() {
            let line_end = line_start + line.len();
            let spans: Vec<&Span> = self
                .spans
                .iter()
                .filter(|span| span.range.start < line_end && line_start < span.range.end)
                .collect();
            let mut bounds: Vec<usize> = spans
                .iter()
                .flat_map(|span| [span.range.start, span.range.end])
                .map(|bound| bound.clamp(line_start, line_end))
                .chain([line_start, line_end])
                .collect();
            bounds.sort_unstable();
            bounds.dedup();
            for segment in bounds.windows(2) {
                let has = |check: fn(&SpanKind) -> bool| {
                    spans
                        .iter()
                        .any(|span| check(&span.kind) && span.range.start <= segment[0] && segment[1] <= span.range.end)
                };
                let bold = has(|kind| *kind == SpanKind::Bold);
                let italic = has(|kind| *kind == SpanKind::Italic);
                let inline_code = has(|kind| *kind == SpanKind::InlineCode);
                let code_block = has(|kind| *kind == SpanKind::CodeBlock);
                let code = inline_code || code_block;
                let link = has(|kind| matches!(kind, SpanKind::Link(_) | SpanKind::Mention { .. }));
                let struck = has(|kind| *kind == SpanKind::Strikethrough);
                let format = highlighter::Format {
                    color: if link {
                        Some(theme.colors.text_link)
                    } else if code_block {
                        Some(theme.colors.text_code_block)
                    } else if inline_code {
                        Some(theme.colors.text_code)
                    } else if struck {
                        Some(theme.colors.demo_text)
                    } else {
                        None
                    },
                    font: (bold || italic || code).then(|| Font {
                        weight: if bold { Weight::Bold } else { Weight::Normal },
                        style: if italic { FontStyle::Italic } else { FontStyle::Normal },
                        ..if code { Font::MONOSPACE } else { style::FONT }
                    }),
                };
                if format.color.is_some() || format.font.is_some() {
                    formats.push((index, segment[0] - line_start..segment[1] - line_start, format));
                }
            }
            // After the spans so it wins over them: the text font has monochrome glyphs for some emoji
            let mut emoji: Option<Range<usize>> = None;
            for (start, char) in line.char_indices().chain([(line.len(), ' ')]) {
                if is_emoji_part(char) && start < line.len() {
                    let end = start + char.len_utf8();
                    emoji = Some(emoji.map_or(start..end, |run| run.start..end));
                } else if let Some(run) = emoji.take() {
                    let format = highlighter::Format { color: None, font: Some(style::EMOJI_FONT) };
                    formats.push((index, run, format));
                }
            }
            line_start = line_end + 1;
        }
        formats
    }
}

// Takes the style off the range, splitting the spans of that kind around it
fn remove_kind(spans: &mut Vec<Span>, kind: &SpanKind, range: Range<usize>) {
    *spans = std::mem::take(spans)
        .into_iter()
        .flat_map(|span| {
            if span.kind != *kind || span.range.end <= range.start || range.end <= span.range.start {
                return vec![span];
            }
            // Code block parts stop at the line before and start at the line after
            let (before, after) = if *kind == SpanKind::CodeBlock {
                (range.start.saturating_sub(1), (range.end + 1).min(span.range.end))
            } else {
                (range.start, range.end)
            };
            [(span.range.start, before, range.start), (after, span.range.end, range.end)]
                .into_iter()
                .filter(|(start, end, edge)| start < end && (*kind != SpanKind::CodeBlock || start != edge))
                .map(|(start, end, _)| Span { range: start..end, kind: kind.clone() })
                .collect()
        })
        .collect();
}

// The web addresses in the text: with http(s)://, or starting with www., which gets https:// in
// front. Not bare names like google.es, since file names such as draft.rs or main.py end in real
// country domains too. None in code, mentions or links, nor in a markdown [text](url) link.
fn find_links(text: &str, spans: &[Span]) -> Vec<(Range<usize>, String)> {
    let mut finder = LinkFinder::new();
    finder.url_must_have_scheme(false).kinds(&[LinkKind::Url]);
    let mut links = Vec::new();
    let mut fenced = false;
    let mut line_start = 0;
    for line in text.split('\n') {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
        } else if !fenced {
            for link in finder.links(line) {
                let address = link.as_str();
                let lower = address.to_lowercase();
                let url = if lower.starts_with("http://") || lower.starts_with("https://") {
                    address.to_string()
                } else if lower.starts_with("www.") {
                    format!("https://{address}")
                } else {
                    continue;
                };
                let before = &line[..link.start()];
                let range = line_start + link.start()..line_start + link.end();
                let taken = spans.iter().any(|span| {
                    span.kind.style().is_none() && span.range.start < range.end && range.start < span.range.end
                });
                if !taken && before.matches('`').count() % 2 == 0 && !before.ends_with("](") {
                    links.push((range, url));
                }
            }
        }
        line_start += line.len() + 1;
    }
    links
}

// The markdown style closed by the marker just typed at the end of the line: where its opening
// marker is, how long the markers are, and the style. The opening marker has to start a word and
// the text can't start or end with a space, so "2 * 3 * 4" or snake_case_names stay as they are.
fn markdown_style(line: &str, marker: char) -> Option<(usize, usize, SpanKind)> {
    let (delimiter, kind) = match marker {
        '*' if line.ends_with("**") && !line.ends_with("***") => ("**", SpanKind::Bold),
        '*' => ("*", SpanKind::Italic),
        '_' => ("_", SpanKind::Italic),
        '~' if line.ends_with("~~") => ("~~", SpanKind::Strikethrough),
        '`' => ("`", SpanKind::InlineCode),
        _ => return None,
    };
    let body = &line[..line.len() - delimiter.len()];
    // A single marker after another one is a double still being typed
    if delimiter.len() == 1 && body.ends_with(marker) {
        return None;
    }
    let open = body.rfind(delimiter)?;
    let content = &body[open + delimiter.len()..];
    let before = &body[..open];
    let starts_word = before.chars().next_back().is_none_or(|char| char.is_whitespace() || "([{\"'".contains(char));
    let whole_marker = delimiter.len() == 2 || !before.ends_with(marker);
    let in_code = before.matches('`').count() % 2 == 1;
    (starts_word
        && whole_marker
        && !in_code
        && !content.is_empty()
        && !content.starts_with(char::is_whitespace)
        && !content.ends_with(char::is_whitespace))
    .then_some((open, delimiter.len(), kind))
}

// Pictographs, plus the joiner, variation selector and keycap mark that build one emoji out of several
fn is_emoji_part(char: char) -> bool {
    matches!(char as u32, 0x1F000..=0x1FAFF | 0x2300..=0x23FF | 0x2600..=0x27BF | 0x2B00..=0x2BFF | 0x200D | 0xFE0F | 0x20E3)
}

fn position(text: &str, offset: usize) -> Position {
    let line_start = text[..offset].rfind('\n').map_or(0, |index| index + 1);
    Position {
        line: text[..offset].matches('\n').count(),
        column: offset - line_start,
    }
}

// Byte offset in the \n-joined text of an editor position, whose column counts bytes in its line
fn offset(text: &str, position: Position) -> usize {
    let line_start: usize = text.split('\n').take(position.line).map(|line| line.len() + 1).sum();
    (line_start + position.column).min(text.len())
}

// The lines the range touches, without the last line break. A code block can end on an empty
// line, so a range ending right after a line break takes in that line.
fn whole_lines(text: &str, range: Range<usize>) -> Range<usize> {
    let start = text[..range.start].rfind('\n').map_or(0, |index| index + 1);
    let end = range.end + text[range.end..].find('\n').unwrap_or(text.len() - range.end);
    start..end.max(start)
}

// Keeps the spans valid for the text: whole lines for code blocks, mentions still reading their
// name, nothing empty, and spans of one kind merged when they touch
fn normalize(spans: &mut Vec<Span>, text: &str) {
    spans.retain(|span| text.get(span.range.clone()).is_some());
    // Inline code ends at a line break: each line keeps its own piece, the break itself isn't code
    *spans = std::mem::take(spans)
        .into_iter()
        .flat_map(|span| {
            if span.kind != SpanKind::InlineCode || !text[span.range.clone()].contains('\n') {
                return vec![span];
            }
            let mut start = span.range.start;
            let mut pieces = Vec::new();
            for line in text[span.range.clone()].split('\n') {
                pieces.push(Span { range: start..start + line.len(), kind: SpanKind::InlineCode });
                start += line.len() + 1;
            }
            pieces
        })
        .collect();
    for span in spans.iter_mut() {
        if span.kind == SpanKind::CodeBlock {
            span.range = whole_lines(text, span.range.clone());
        }
    }
    spans.retain(|span| match &span.kind {
        SpanKind::Mention { name, .. } => text[span.range.clone()] == *name,
        // A code block just started is a single empty line
        SpanKind::CodeBlock => true,
        _ => span.range.start < span.range.end,
    });
    spans.sort_by_key(|span| (span.range.start, span.range.end));
    let mut merged: Vec<Span> = Vec::with_capacity(spans.len());
    for span in spans.drain(..) {
        let touching = merged.iter_mut().rev().find(|earlier| {
            earlier.kind == span.kind && !span.kind.is_atomic() && span.range.start <= earlier.range.end
        });
        match touching {
            Some(earlier) => earlier.range.end = earlier.range.end.max(span.range.end),
            None => merged.push(span),
        }
    }
    *spans = merged;
}

// Where an empty span away from the edit moves to
fn inserted_at(at: usize, change: &Change) -> Range<usize> {
    let at = if at > change.start { at + change.inserted } else { at };
    at..at
}

// One edit as a replacement: `removed` bytes at `start` became `inserted` bytes
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Change {
    start: usize,
    removed: usize,
    inserted: usize,
}

impl Change {
    fn between(before: &str, after: &str, cursor: usize) -> Self {
        let prefix: usize = before
            .chars()
            .zip(after.chars())
            .take_while(|(old, new)| old == new)
            .map(|(old, _)| old.len_utf8())
            .sum();
        let room = before.len().min(after.len()) - prefix;
        let mut suffix = 0;
        for (old, new) in before.chars().rev().zip(after.chars().rev()) {
            if old != new || suffix + old.len_utf8() > room {
                break;
            }
            suffix += old.len_utf8();
        }
        let mut change = Change {
            start: prefix,
            removed: before.len() - prefix - suffix,
            inserted: after.len() - prefix - suffix,
        };

        // Typing "a" after an "a" could have happened before or after it: slide a plain insertion or
        // deletion back through the repeated text to where the cursor ended up, so styles stay put
        let (text, len, target) = match (change.removed, change.inserted) {
            (0, len) => (after, len, cursor.checked_sub(len)),
            (len, 0) => (before, len, Some(cursor)),
            _ => return change,
        };
        let Some(target) = target else {
            return change;
        };
        let mut start = change.start;
        while start > target {
            let (Some(preceding), Some(last)) = (text[..start].chars().next_back(), text[..start + len].chars().next_back())
            else {
                break;
            };
            if preceding != last {
                break;
            }
            start -= preceding.len_utf8();
        }
        if start == target {
            change.start = start;
        }
        change
    }

    // Where the span ends up, None when the edit removed or broke it
    fn apply(&self, span: Span) -> Option<Span> {
        let end = self.start + self.removed;
        if span.kind.is_atomic() {
            let reaches_inside = if self.removed > 0 {
                self.start < span.range.end && end > span.range.start
            } else {
                self.start > span.range.start && self.start < span.range.end
            };
            if reaches_inside {
                return None;
            }
        }
        let removed = |position: usize| {
            if position <= self.start {
                position
            } else if position <= end {
                self.start
            } else {
                position - self.removed
            }
        };
        if span.kind == SpanKind::CodeBlock && span.range.is_empty() {
            let at = span.range.start;
            if self.removed > 0 && self.start <= at && at <= end {
                return None;
            }
            let at = removed(at);
            let range = if at == self.start { at..at + self.inserted } else { inserted_at(at, self) };
            return Some(Span { range, kind: span.kind });
        }
        let (start, stop) = (removed(span.range.start), removed(span.range.end));
        if start == stop {
            return None;
        }
        // The new text goes before a span starting where it's inserted, and into one ending there
        // only if that span grows at its end
        let inserted = |position: usize, at_insertion: bool| {
            if position > self.start || (position == self.start && at_insertion) {
                position + self.inserted
            } else {
                position
            }
        };
        let range = inserted(start, true)..inserted(stop, span.kind.grows_at_end());
        Some(Span { range, kind: span.kind })
    }
}

// The message a draft replies to, quoted above it and sent the way Teams web quotes it
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftReply {
    pub message_id: String,
    pub sender_mri: String,
    pub sender_name: String,
    pub preview: String,
}

impl DraftReply {
    pub fn of(message: &crate::api::Message) -> Self {
        let preview: String = crate::parsing::message_text_without_quotes(message).split_whitespace().collect::<Vec<_>>().join(" ");
        let preview = match preview.char_indices().nth(150) {
            Some((cut, _)) => format!("{}…", &preview[..cut]),
            None => preview,
        };
        Self {
            message_id: message.id.clone().unwrap_or_default(),
            // A url ending in the sender, as in .../contacts/8:orgid:<id>
            sender_mri: message.from.as_deref().unwrap_or_default().rsplit('/').next().unwrap_or_default().to_string(),
            sender_name: message.im_display_name.clone().unwrap_or_else(|| "Unknown User".to_string()),
            preview,
        }
    }

    // As Teams web sends it: the id as a string and the time, the id's milliseconds, as a number
    pub fn quoted_messages(&self) -> String {
        serde_json::json!([{
            "messageId": self.message_id,
            "sender": self.sender_mri,
            "time": self.message_id.parse::<u64>().unwrap_or_default(),
        }])
        .to_string()
    }

    pub fn to_html(&self) -> String {
        format!(
            r#"<blockquote itemscope itemtype="http://schema.skype.com/Reply" itemid="{id}"><strong itemprop="mri" itemid="{mri}">{name}</strong><span itemprop="time" itemid="{id}"></span><p itemprop="preview">{preview}</p></blockquote>"#,
            id = escape(&self.message_id),
            mri = escape(&self.sender_mri),
            name = escape(&self.sender_name),
            preview = escape(&self.preview),
        )
    }
}

// The message as Teams web sends it: the HTML, and the JSON of the mentions in it
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outgoing {
    pub html: String,
    pub mentions: String,
}

// ASCII separator controls: markdown passes them through, and a linked URL ends at them instead of
// swallowing the placeholder after it (linkify takes anything from U+0080 up into a domain)
const OPEN: char = '\u{1C}';
const CLOSE: char = '\u{1D}';
const PIECE: char = '\u{1E}';
const END: char = '\u{1F}';

impl DraftText {
    pub fn to_html(&self) -> Outgoing {
        self.to_html_with(&mut random_id)
    }

    // The markdown typed in the text still applies. Spans go in as placeholders that markdown
    // leaves alone, swapped for their HTML afterwards; code, links and mentions take their text
    // out of the markdown entirely, so nothing in a name or in code gets formatted.
    fn to_html_with(&self, new_id: &mut dyn FnMut() -> String) -> Outgoing {
        // An address typed last, with no space after it, hasn't become a link yet
        let linked = self.with_links();
        let this = &linked;
        if this.spans.is_empty() {
            return Outgoing {
                html: parse_message_markdown(this.text.clone()),
                mentions: "[]".to_string(),
            };
        }
        // Same byte length, so the offsets hold
        let text: String = this
            .text
            .chars()
            .map(|char| if (OPEN..=END).contains(&char) { ' ' } else { char })
            .collect();

        let code_blocks: Vec<Range<usize>> = this
            .spans
            .iter()
            .filter(|span| span.kind == SpanKind::CodeBlock)
            .map(|span| span.range.clone())
            .collect();
        let in_code_block = |range: &Range<usize>| {
            code_blocks.iter().any(|block| block.start <= range.start && range.end <= block.end)
        };
        let mut pieces_spans: Vec<&Span> = Vec::new();
        for span in &this.spans {
            let is_piece = matches!(
                span.kind,
                SpanKind::InlineCode | SpanKind::Link(_) | SpanKind::Mention { .. } | SpanKind::Literal
            );
            let overlaps = pieces_spans.iter().any(|piece| piece.range.start < span.range.end && span.range.start < piece.range.end);
            if is_piece && !overlaps && !in_code_block(&span.range) {
                pieces_spans.push(span);
            }
        }

        let mut pieces: Vec<String> = Vec::new();
        let mut mentions: Vec<serde_json::Value> = Vec::new();
        let mut markdown = Vec::new();
        let mut line_start = 0;
        for line in text.split('\n') {
            let line_end = line_start + line.len();
            if let Some(block) = code_blocks.iter().find(|block| block.start <= line_start && line_end <= block.end) {
                // A block started and left empty isn't sent
                if block.start == line_start && !text[block.clone()].trim().is_empty() {
                    pieces.push(code_block_html(&text[block.clone()], &new_id()));
                    markdown.push(format!("```\n{PIECE}{}{END}\n```", pieces.len() - 1));
                }
                line_start = line_end + 1;
                continue;
            }

            // A piece split by a line break goes out as one piece per line
            let line_pieces: Vec<(Range<usize>, &SpanKind)> = pieces_spans
                .iter()
                .filter(|span| span.range.start < line_end && line_start < span.range.end)
                .map(|span| (span.range.start.max(line_start)..span.range.end.min(line_end), &span.kind))
                .collect();
            let styles: Vec<&Span> = this
                .spans
                .iter()
                .filter(|span| span.kind.style().is_some() && span.range.start < line_end && line_start < span.range.end)
                .collect();
            // A style starts after a list or quote marker, which markdown must still find first on the line
            let text_start = line_start + block_marker_len(line);
            let mut bounds: Vec<usize> = styles
                .iter()
                .flat_map(|span| [span.range.start, span.range.end])
                .map(|bound| bound.clamp(text_start, line_end))
                .chain(line_pieces.iter().flat_map(|(range, _)| [range.start, range.end]))
                .chain([line_start, text_start, line_end])
                .collect();
            bounds.sort_unstable();
            bounds.dedup();

            let mut out = String::new();
            let mut open: Vec<(char, &'static str)> = Vec::new();
            let mut position = line_start;
            for &bound in bounds.iter().skip(1) {
                if bound <= position {
                    continue;
                }
                let piece = line_pieces.iter().find(|(range, _)| range.start == position);
                let segment_end = piece.map_or(bound, |(range, _)| range.end);
                // In a fixed order and closed in reverse, so overlapping styles still nest
                let mut active: Vec<(char, &'static str)> = styles
                    .iter()
                    .filter(|span| text_start <= position && span.range.start <= position && position < span.range.end)
                    .filter_map(|span| span.kind.style())
                    .collect();
                active.sort_unstable();
                active.dedup();
                if active != open {
                    for (letter, _) in open.iter().rev() {
                        out.push_str(&format!("{CLOSE}{letter}{END}"));
                    }
                    for (letter, _) in &active {
                        out.push_str(&format!("{OPEN}{letter}{END}"));
                    }
                    open = active;
                }
                match piece {
                    Some((range, kind)) => {
                        pieces.push(piece_html(&text[range.clone()], kind, &mut mentions, new_id));
                        out.push_str(&format!("{PIECE}{}{END}", pieces.len() - 1));
                    }
                    None => out.push_str(&text[position..segment_end]),
                }
                position = segment_end;
            }
            for (letter, _) in open.iter().rev() {
                out.push_str(&format!("{CLOSE}{letter}{END}"));
            }
            markdown.push(out);
            line_start = line_end + 1;
        }

        let mut html = parse_message_markdown(markdown.join("\n"));
        for (index, piece) in pieces.iter().enumerate() {
            let token = format!("{PIECE}{index}{END}");
            html = html
                .replace(&format!("<pre><code>{token}\n</code></pre>"), piece)
                .replace(&token, piece);
        }
        for (letter, tag) in [('b', "strong"), ('i', "i"), ('u', "u"), ('s', "s")] {
            html = html
                .replace(&format!("{OPEN}{letter}{END}"), &format!("<{tag}>"))
                .replace(&format!("{CLOSE}{letter}{END}"), &format!("</{tag}>"));
        }
        Outgoing {
            html,
            mentions: serde_json::to_string(&mentions).unwrap_or_else(|_| "[]".to_string()),
        }
    }

    // The web addresses still plain in the text, as links
    fn with_links(&self) -> DraftText {
        let mut spans = self.spans.clone();
        spans.extend(
            find_links(&self.text, &self.spans)
                .into_iter()
                .map(|(range, url)| Span { range, kind: SpanKind::Link(url) }),
        );
        normalize(&mut spans, &self.text);
        DraftText { text: self.text.clone(), spans }
    }

    // A send that failed goes back in front of whatever was typed since
    pub fn followed_by(self, later: DraftText) -> DraftText {
        let first = self.trimmed_end();
        let later = later.trimmed_end();
        if later.text.trim().is_empty() {
            return first;
        }
        if first.text.trim().is_empty() {
            return later;
        }
        let shift = first.text.len() + 1;
        let mut spans = first.spans;
        spans.extend(later.spans.into_iter().map(|span| Span {
            range: span.range.start + shift..span.range.end + shift,
            kind: span.kind,
        }));
        let text = format!("{}\n{}", first.text, later.text);
        normalize(&mut spans, &text);
        DraftText { text, spans }
    }

    fn trimmed_end(self) -> DraftText {
        let text = self.text.trim_end().to_string();
        let mut spans: Vec<Span> = self
            .spans
            .into_iter()
            .map(|span| Span {
                range: span.range.start.min(text.len())..span.range.end.min(text.len()),
                kind: span.kind,
            })
            .collect();
        normalize(&mut spans, &text);
        DraftText { text, spans }
    }
}

fn piece_html(
    text: &str,
    kind: &SpanKind,
    mentions: &mut Vec<serde_json::Value>,
    new_id: &mut dyn FnMut() -> String,
) -> String {
    match kind {
        SpanKind::InlineCode => format!("<code>{}</code>", escape(text)),
        SpanKind::Link(url) => format!(
            r#"<a href="{url}" itemtype="http://schema.skype.com/HyperLink" rel="noreferrer noopener" title="{url}" target="_blank" itemid="{}">{}</a>"#,
            new_id(),
            escape(text),
            url = escape(url)
        ),
        SpanKind::Mention { mri, .. } => text
            .split_whitespace()
            .map(|word| {
                let itemid = mentions.len();
                mentions.push(serde_json::json!({
                    "itemid": itemid,
                    "mri": mri,
                    "mentionType": "person",
                    "displayName": word,
                }));
                format!(
                    r#"<span itemscope="" itemtype="http://schema.skype.com/Mention" itemid="{itemid}">{}</span>"#,
                    escape(word)
                )
            })
            .collect::<Vec<_>>()
            .join("&nbsp;"),
        _ => escape(text),
    }
}

// As Teams web writes them: lines broken by <br>, indentation kept with &nbsp;
fn code_block_html(code: &str, id: &str) -> String {
    let lines: Vec<String> = code
        .split('\n')
        .map(|line| {
            let indent = line.len() - line.trim_start_matches(' ').len();
            format!("{}{}", "&nbsp;".repeat(indent), escape(&line[indent..]))
        })
        .collect();
    format!(
        r#"<pre class="language-plaintext" itemid="codeBlockEditor-{id}"><code>{}</code></pre>"#,
        lines.join("<br>")
    )
}

// The "- ", "1. " or "> " a line starts with, indentation included
fn block_marker_len(line: &str) -> usize {
    let indent = line.len() - line.trim_start().len();
    let rest = &line[indent..];
    let digits = rest.len() - rest.trim_start_matches(|char: char| char.is_ascii_digit()).len();
    let marker = if rest.starts_with("- ") || rest.starts_with("* ") || rest.starts_with("+ ") || rest.starts_with("> ") {
        2
    } else if digits > 0 && (rest[digits..].starts_with(". ") || rest[digits..].starts_with(") ")) {
        digits + 2
    } else {
        0
    };
    if marker == 0 { 0 } else { indent + marker }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn random_id() -> String {
    let id: u128 = rand::random();
    let hex = format!("{id:032x}");
    format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..])
}

pub type LineFormat = (usize, Range<usize>, highlighter::Format<Font>);

// Hands the editor the formats of Draft::highlights, line by line
pub struct SpanHighlighter {
    formats: Vec<LineFormat>,
    line: usize,
}

impl Highlighter for SpanHighlighter {
    type Settings = Vec<LineFormat>;
    type Highlight = highlighter::Format<Font>;
    type Iterator<'a> = std::vec::IntoIter<(Range<usize>, Self::Highlight)>;

    fn new(settings: &Self::Settings) -> Self {
        Self {
            formats: settings.clone(),
            line: 0,
        }
    }

    fn update(&mut self, settings: &Self::Settings) {
        self.formats = settings.clone();
        self.line = 0;
    }

    fn change_line(&mut self, line: usize) {
        self.line = self.line.min(line);
    }

    fn highlight_line(&mut self, _line: &str) -> Self::Iterator<'_> {
        let line = self.line;
        self.line += 1;
        self.formats
            .iter()
            .filter(|(index, _, _)| *index == line)
            .map(|(_, range, format)| (range.clone(), *format))
            .collect::<Vec<_>>()
            .into_iter()
    }

    fn current_line(&self) -> usize {
        self.line
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::widget::text_editor::Motion;
    use rand::rngs::StdRng;
    use rand::{Rng, SeedableRng};

    fn draft(text: &str) -> Draft {
        let mut draft = Draft::new();
        draft.perform(Action::Edit(Edit::Paste(Arc::new(text.to_string()))));
        draft
    }

    fn type_text(draft: &mut Draft, text: &str) {
        for char in text.chars() {
            draft.perform(Action::Edit(Edit::Insert(char)));
        }
    }

    fn move_to(draft: &mut Draft, offset: usize) {
        draft.perform(Action::Move(Motion::DocumentStart));
        for _ in draft.text()[..offset].chars() {
            draft.perform(Action::Move(Motion::Right));
        }
    }

    fn select(draft: &mut Draft, range: Range<usize>) {
        move_to(draft, range.start);
        for _ in draft.text()[range].chars() {
            draft.perform(Action::Select(Motion::Right));
        }
    }

    fn styled(draft: &Draft) -> Vec<(String, SpanKind)> {
        let text = draft.text();
        draft.spans().iter().map(|span| (text[span.range.clone()].to_string(), span.kind.clone())).collect()
    }

    fn sequential_ids() -> impl FnMut() -> String {
        let mut next = 0;
        move || {
            next += 1;
            format!("id{next}")
        }
    }

    #[test]
    fn a_repeated_character_is_placed_where_the_cursor_says() {
        assert_eq!(Change::between("a", "aa", 1), Change { start: 0, removed: 0, inserted: 1 });
        assert_eq!(Change::between("a", "aa", 2), Change { start: 1, removed: 0, inserted: 1 });
        assert_eq!(Change::between("aa", "a", 0), Change { start: 0, removed: 1, inserted: 0 });
        assert_eq!(Change::between("abc", "aXc", 2), Change { start: 1, removed: 1, inserted: 1 });
        assert_eq!(Change::between("é", "éé", 2), Change { start: 0, removed: 0, inserted: 2 });
    }

    #[test]
    fn styles_grow_at_their_end_but_not_at_their_start() {
        let mut draft = draft("say hi");
        select(&mut draft, 4..6);
        draft.toggle(SpanKind::Italic);
        move_to(&mut draft, 6);
        type_text(&mut draft, "!");
        move_to(&mut draft, 4);
        type_text(&mut draft, "o");
        assert_eq!(styled(&draft), vec![("hi!".to_string(), SpanKind::Italic)]);
    }

    #[test]
    fn code_and_links_do_not_grow() {
        let mut draft = draft("run ls");
        select(&mut draft, 4..6);
        draft.toggle(SpanKind::InlineCode);
        select(&mut draft, 0..3);
        draft.toggle(SpanKind::Link("https://example.com".to_string()));
        move_to(&mut draft, 6);
        type_text(&mut draft, " now");
        move_to(&mut draft, 3);
        type_text(&mut draft, "!");
        assert_eq!(
            styled(&draft),
            vec![
                ("run".to_string(), SpanKind::Link("https://example.com".to_string())),
                ("ls".to_string(), SpanKind::InlineCode)
            ]
        );
    }

    #[test]
    fn deleting_the_styled_text_drops_the_style() {
        let mut draft = draft("a bold move");
        select(&mut draft, 2..6);
        draft.toggle(SpanKind::Bold);
        select(&mut draft, 1..6);
        draft.perform(Action::Edit(Edit::Backspace));
        assert_eq!(draft.text(), "a move");
        assert!(draft.spans().is_empty());
    }

    #[test]
    fn toggling_again_takes_the_style_off_only_where_selected() {
        let mut draft = draft("one two three");
        select(&mut draft, 0..13);
        draft.toggle(SpanKind::Bold);
        select(&mut draft, 4..7);
        draft.toggle(SpanKind::Bold);
        assert_eq!(
            styled(&draft),
            vec![("one ".to_string(), SpanKind::Bold), (" three".to_string(), SpanKind::Bold)]
        );
        select(&mut draft, 2..9);
        draft.toggle(SpanKind::Bold);
        assert_eq!(styled(&draft), vec![("one two three".to_string(), SpanKind::Bold)]);
    }

    #[test]
    fn a_code_block_takes_whole_lines() {
        let mut draft = draft("intro\nlet x = 1;\nlet y = 2;\nend");
        select(&mut draft, 9..20);
        draft.toggle(SpanKind::CodeBlock);
        assert_eq!(
            styled(&draft),
            vec![("let x = 1;\nlet y = 2;".to_string(), SpanKind::CodeBlock)]
        );
    }

    #[test]
    fn a_mention_survives_edits_around_it_but_not_inside() {
        let tijn = SpanKind::Mention { mri: "8:orgid:1".to_string(), name: "Tijn Vandenberg".to_string() };
        let mut draft = draft("hi ");
        draft.insert_mention("Tijn Vandenberg", "8:orgid:1");
        type_text(&mut draft, "!");
        move_to(&mut draft, 0);
        type_text(&mut draft, "oh ");
        assert_eq!(draft.text(), "oh hi Tijn Vandenberg!");
        assert_eq!(styled(&draft), vec![("Tijn Vandenberg".to_string(), tijn)]);

        move_to(&mut draft, 10);
        type_text(&mut draft, "x");
        assert!(draft.spans().is_empty());
    }

    fn typed(text: &str) -> Draft {
        let mut draft = Draft::new();
        type_text(&mut draft, text);
        draft
    }

    #[test]
    fn typed_markdown_becomes_the_style() {
        let draft = typed("say *hi* and **bold** and _this_ and ~~not~~ ok");
        assert_eq!(draft.text(), "say hi and bold and this and not ok");
        assert_eq!(
            styled(&draft),
            vec![
                ("hi".to_string(), SpanKind::Italic),
                ("bold".to_string(), SpanKind::Bold),
                ("this".to_string(), SpanKind::Italic),
                ("not".to_string(), SpanKind::Strikethrough)
            ]
        );
    }

    #[test]
    fn markdown_that_does_not_start_a_word_stays_as_typed() {
        for text in ["2 * 3 * 4", "snake_case_name", "a* b*", "*a *", "**", "a**b**"] {
            let draft = typed(text);
            assert_eq!(draft.text(), text);
            assert!(draft.spans().is_empty(), "{text}");
        }
    }

    fn sent(draft: &Draft) -> String {
        draft.to_text().to_html().html
    }

    #[test]
    fn backspace_right_after_a_conversion_brings_the_markers_back() {
        let mut draft = typed("*hi*");
        draft.perform(Action::Edit(Edit::Backspace));
        assert_eq!(draft.text(), "*hi*");
        assert_eq!(styled(&draft), vec![("*hi*".to_string(), SpanKind::Literal)]);
        assert!(sent(&draft).contains("*hi*"), "sent as it reads, not italic: {}", sent(&draft));
        draft.perform(Action::Edit(Edit::Backspace));
        assert_eq!(draft.text(), "*hi");
    }

    #[test]
    fn backspace_undoing_a_conversion_keeps_the_undo_history() {
        let mut draft = typed("hello *hi*");
        draft.perform(Action::Edit(Edit::Backspace));
        draft.undo();
        assert_eq!(draft.text(), "hello ");
    }

    #[test]
    fn a_style_switched_on_with_nothing_selected_applies_to_what_is_typed() {
        let mut draft = typed("a ");
        draft.toggle(SpanKind::Bold);
        type_text(&mut draft, "big");
        draft.toggle(SpanKind::Bold);
        type_text(&mut draft, " deal");
        assert_eq!(styled(&draft), vec![("big".to_string(), SpanKind::Bold)]);

        // Moving the cursor forgets it
        draft.toggle(SpanKind::Italic);
        draft.perform(Action::Move(Motion::Left));
        draft.perform(Action::Move(Motion::Right));
        type_text(&mut draft, "!");
        assert_eq!(styled(&draft), vec![("big".to_string(), SpanKind::Bold)]);
    }

    fn shift_enter(draft: &mut Draft) {
        draft.perform(Action::Edit(Edit::Enter));
    }

    #[test]
    fn typed_backticks_become_inline_code() {
        let draft = typed("run `ls -la` now");
        assert_eq!(draft.text(), "run ls -la now");
        assert_eq!(styled(&draft), vec![("ls -la".to_string(), SpanKind::InlineCode)]);
        // Markdown inside code stays as typed
        let draft = typed("`x *y*`");
        assert_eq!(styled(&draft), vec![("x *y*".to_string(), SpanKind::InlineCode)]);
        for text in ["a`b`", "``", "a ```"] {
            assert!(typed(text).spans().is_empty(), "{text}");
        }
    }

    #[test]
    fn a_line_break_ends_inline_code() {
        let mut draft = typed("run `ls -la`");
        move_to(&mut draft, 6);
        shift_enter(&mut draft);
        assert_eq!(draft.text(), "run ls\n -la");
        assert_eq!(
            styled(&draft),
            vec![("ls".to_string(), SpanKind::InlineCode), (" -la".to_string(), SpanKind::InlineCode)]
        );

        let mut draft = typed("x ");
        draft.toggle(SpanKind::InlineCode);
        type_text(&mut draft, "code");
        shift_enter(&mut draft);
        type_text(&mut draft, "plain");
        assert_eq!(styled(&draft), vec![("code".to_string(), SpanKind::InlineCode)]);
    }

    #[test]
    fn a_fence_starts_a_code_block_and_an_empty_last_line_ends_it() {
        let mut draft = typed("look:\n```");
        shift_enter(&mut draft);
        type_text(&mut draft, "if a {");
        shift_enter(&mut draft);
        type_text(&mut draft, "  *go*();");
        shift_enter(&mut draft);
        shift_enter(&mut draft);
        type_text(&mut draft, "done");
        assert_eq!(draft.text(), "look:\nif a {\n  *go*();\ndone");
        assert_eq!(styled(&draft), vec![("if a {\n  *go*();".to_string(), SpanKind::CodeBlock)]);
        let html = draft.to_text().to_html().html;
        assert!(html.contains("<code>if a {<br>&nbsp;&nbsp;*go*();</code></pre>"), "{html}");
        assert!(html.contains("done"), "{html}");
    }

    #[test]
    fn an_empty_code_block_is_not_sent() {
        let mut draft = typed("hi\n```");
        shift_enter(&mut draft);
        let html = draft.to_text().to_html().html;
        assert!(!html.contains("<pre"), "{html}");
        assert!(html.contains("hi"), "{html}");
    }

    #[test]
    fn a_closing_fence_ends_a_code_block_too() {
        let mut draft = typed("```");
        shift_enter(&mut draft);
        type_text(&mut draft, "x");
        shift_enter(&mut draft);
        type_text(&mut draft, "```");
        type_text(&mut draft, "after");
        assert_eq!(draft.text(), "x\nafter");
        assert_eq!(styled(&draft), vec![("x".to_string(), SpanKind::CodeBlock)]);
    }

    #[test]
    fn a_fence_opens_and_closes_a_code_block_as_it_is_typed() {
        let code = |text: &str| vec![(text.to_string(), SpanKind::CodeBlock)];
        let draft = typed("```ls -la``` ok");
        assert_eq!(draft.text(), "ls -la\n ok");
        assert_eq!(styled(&draft), code("ls -la"));

        // Six in a row aren't an empty block, and Backspace gives the markers back
        assert_eq!(typed("``````").text(), "```");
        let mut draft = typed("```");
        assert_eq!((draft.text().as_str(), styled(&draft)), ("", code("")));
        draft.perform(Action::Edit(Edit::Backspace));
        assert_eq!(draft.text(), "```");
        assert!(sent(&draft).contains("```"), "{}", sent(&draft));
        let mut draft = typed("```x```");
        draft.perform(Action::Edit(Edit::Backspace));
        assert_eq!((draft.text().as_str(), styled(&draft)), ("x```", code("x```")));
    }

    #[test]
    fn the_down_arrow_leaves_a_code_block_at_the_end() {
        let mut draft = typed("```one");
        shift_enter(&mut draft);
        type_text(&mut draft, "two");
        move_to(&mut draft, 5);
        draft.move_down();
        assert_eq!((draft.text().as_str(), draft.cursor_offset()), ("one\ntwo", 7));
        draft.move_down();
        type_text(&mut draft, "after");
        assert_eq!(draft.text(), "one\ntwo\nafter");
        assert_eq!(styled(&draft), vec![("one\ntwo".to_string(), SpanKind::CodeBlock)]);
        assert_eq!(draft.code_block_lines(), vec![0..2]);
        // With a line below it just goes there
        move_to(&mut draft, 7);
        draft.move_down();
        assert_eq!((draft.text().as_str(), draft.in_code_block()), ("one\ntwo\nafter", false));
    }

    #[test]
    fn backspace_at_the_start_of_a_code_block_makes_it_plain() {
        let mut draft = typed("```x");
        move_to(&mut draft, 0);
        draft.perform(Action::Edit(Edit::Backspace));
        assert_eq!(draft.text(), "x");
        assert!(draft.spans().is_empty());
    }

    #[test]
    fn a_code_block_toggled_on_a_line_takes_that_line() {
        let mut draft = draft("one\ntwo\nthree");
        move_to(&mut draft, 5);
        draft.toggle(SpanKind::CodeBlock);
        assert_eq!(styled(&draft), vec![("two".to_string(), SpanKind::CodeBlock)]);
        draft.toggle(SpanKind::CodeBlock);
        assert!(draft.spans().is_empty());

        select(&mut draft, 0..13);
        draft.toggle(SpanKind::CodeBlock);
        select(&mut draft, 4..8);
        draft.toggle(SpanKind::CodeBlock);
        assert_eq!(
            styled(&draft),
            vec![("one".to_string(), SpanKind::CodeBlock), ("three".to_string(), SpanKind::CodeBlock)]
        );
    }

    fn link(url: &str) -> SpanKind {
        SpanKind::Link(url.to_string())
    }

    #[test]
    fn a_web_address_becomes_a_link_once_it_is_finished() {
        let draft = typed("see www.google.es, then https://x.com/a?b=1 ok");
        assert_eq!(
            styled(&draft),
            vec![
                ("www.google.es".to_string(), link("https://www.google.es")),
                ("https://x.com/a?b=1".to_string(), link("https://x.com/a?b=1"))
            ]
        );
        assert!(typed("www.google.es").spans().is_empty(), "not until it's finished");
    }

    #[test]
    fn names_that_only_look_like_domains_stay_plain() {
        for text in ["draft.rs and google.es ", "`www.x.com` ", "[docs](https://x.com) ", "```\nwww.x.com \n"] {
            let draft = typed(text);
            assert!(!draft.spans().iter().any(|span| matches!(span.kind, SpanKind::Link(_))), "{text}");
        }
    }

    #[test]
    fn backspace_right_after_a_link_leaves_the_address_plain() {
        let mut draft = typed("www.google.es ");
        draft.perform(Action::Edit(Edit::Backspace));
        assert_eq!(draft.text(), "www.google.es ");
        assert_eq!(styled(&draft), vec![("www.google.es".to_string(), SpanKind::Literal)]);
        assert!(!sent(&draft).contains("<a "), "not linked again when sent: {}", sent(&draft));
    }

    #[test]
    fn editing_inside_a_link_drops_it_and_sending_links_the_new_address() {
        let mut draft = typed("www.google.com ");
        move_to(&mut draft, 6);
        draft.perform(Action::Edit(Edit::Backspace));
        assert_eq!(draft.text(), "www.gogle.com ");
        assert!(draft.spans().is_empty());
        assert!(sent(&draft).contains(r#"href="https://www.gogle.com""#), "{}", sent(&draft));
    }

    #[test]
    fn undo_history_is_capped_by_size() {
        let mut draft = Draft::new();
        let big = "x".repeat(500_000);
        for _ in 0..10 {
            draft.perform(Action::Edit(Edit::Paste(Arc::new(big.clone()))));
        }
        // The newest step is kept even alone over the limit
        assert_eq!(draft.undo.len(), 1);
    }

    #[test]
    fn an_address_at_the_end_is_linked_when_sent() {
        let html = DraftText { text: "go to www.google.es.".to_string(), spans: vec![] }
            .to_html_with(&mut sequential_ids())
            .html;
        assert_eq!(
            html.trim(),
            r#"<p>go to <a href="https://www.google.es" itemtype="http://schema.skype.com/HyperLink" rel="noreferrer noopener" title="https://www.google.es" target="_blank" itemid="id1">www.google.es</a>.</p>"#
        );
        let html = DraftText { text: "[docs](https://x.com)".to_string(), spans: vec![] }
            .to_html_with(&mut sequential_ids())
            .html;
        assert_eq!(html.matches("<a ").count(), 1, "{html}");
    }

    #[test]
    fn undo_goes_back_a_word_at_a_time_and_redo_forward() {
        let mut draft = typed("hello big world");
        draft.undo();
        assert_eq!(draft.text(), "hello big ");
        draft.undo();
        assert_eq!(draft.text(), "hello ");
        draft.redo();
        assert_eq!(draft.text(), "hello big ");
        type_text(&mut draft, "x");
        draft.redo();
        assert_eq!(draft.text(), "hello big x", "a new edit drops what was undone");
    }

    #[test]
    fn a_run_of_deletions_undoes_at_once() {
        let mut draft = typed("abc ");
        for _ in 0..3 {
            draft.perform(Action::Edit(Edit::Backspace));
        }
        assert_eq!(draft.text(), "a");
        draft.undo();
        assert_eq!(draft.text(), "abc ");
    }

    #[test]
    fn undo_takes_back_a_conversion_before_the_typing() {
        let mut draft = typed("so *hi*");
        assert_eq!(draft.text(), "so hi");
        draft.undo();
        assert_eq!(draft.text(), "so *hi*");
        assert_eq!(styled(&draft), vec![("*hi*".to_string(), SpanKind::Literal)]);
        draft.undo();
        assert_eq!(draft.text(), "so ");
    }

    #[test]
    fn undo_restores_styles_and_mentions() {
        let mut draft = draft("make it bold");
        select(&mut draft, 8..12);
        draft.toggle(SpanKind::Bold);
        draft.undo();
        assert!(draft.spans().is_empty());
        draft.redo();
        assert_eq!(styled(&draft), vec![("bold".to_string(), SpanKind::Bold)]);

        let mut draft = draft_with_mention();
        draft.perform(Action::Edit(Edit::Backspace));
        draft.undo();
        assert_eq!(styled(&draft).len(), 1);
        assert_eq!(draft.text(), "hi Ana Ruiz");
    }

    fn draft_with_mention() -> Draft {
        let mut draft = draft("hi ");
        draft.insert_mention("Ana Ruiz", "8:orgid:3");
        draft
    }

    #[test]
    fn a_reply_quotes_the_sender_as_teams_does() {
        let reply = DraftReply {
            message_id: "1790000000000".to_string(),
            sender_mri: "8:orgid:ana".to_string(),
            sender_name: "Ana <Ruiz>".to_string(),
            preview: "Hey there".to_string(),
        };
        assert_eq!(
            reply.to_html(),
            r#"<blockquote itemscope itemtype="http://schema.skype.com/Reply" itemid="1790000000000"><strong itemprop="mri" itemid="8:orgid:ana">Ana &lt;Ruiz&gt;</strong><span itemprop="time" itemid="1790000000000"></span><p itemprop="preview">Hey there</p></blockquote>"#
        );
        assert_eq!(
            reply.quoted_messages(),
            r#"[{"messageId":"1790000000000","sender":"8:orgid:ana","time":1790000000000}]"#
        );
    }

    #[test]
    fn a_completion_replaces_what_was_typed_for_it() {
        let mut draft = draft("nice :sli\nnext");
        draft.select(5..9);
        draft.perform(Action::Edit(Edit::Paste(Arc::new("🙂".to_string()))));
        assert_eq!(draft.text(), "nice 🙂\nnext");
        assert_eq!(draft.cursor_offset(), 9);

        draft.select(5..9);
        draft.insert_mention("Ana Ruiz", "8:orgid:3");
        assert_eq!(draft.text(), "nice Ana Ruiz\nnext");
        assert_eq!(
            styled(&draft),
            vec![("Ana Ruiz".to_string(), SpanKind::Mention { mri: "8:orgid:3".to_string(), name: "Ana Ruiz".to_string() })]
        );
    }

    #[test]
    fn backspace_shortens_a_mention_a_word_at_a_time() {
        let mut draft = draft("thanks ");
        draft.insert_mention("Tijn Vandenberg", "8:orgid:1");
        draft.perform(Action::Edit(Edit::Backspace));
        assert_eq!(draft.text(), "thanks Tijn");
        assert_eq!(
            styled(&draft),
            vec![("Tijn".to_string(), SpanKind::Mention { mri: "8:orgid:1".to_string(), name: "Tijn".to_string() })]
        );
        assert!(draft.to_text().to_html().mentions.contains(r#""displayName":"Tijn""#));
        draft.perform(Action::Edit(Edit::Backspace));
        assert_eq!(draft.text(), "thanks ");
        assert!(draft.spans().is_empty());
    }

    #[test]
    fn a_mention_after_a_style_does_not_take_it() {
        let mut draft = draft("hi");
        select(&mut draft, 0..2);
        draft.toggle(SpanKind::Bold);
        move_to(&mut draft, 2);
        draft.insert_mention("Ana", "8:orgid:2");
        assert_eq!(
            styled(&draft),
            vec![
                ("hi".to_string(), SpanKind::Bold),
                ("Ana".to_string(), SpanKind::Mention { mri: "8:orgid:2".to_string(), name: "Ana".to_string() })
            ]
        );
    }

    #[test]
    fn a_draft_without_spans_is_sent_as_markdown_like_before() {
        let text = "**bold** and `code`\n- item";
        let outgoing = DraftText { text: text.to_string(), spans: vec![] }.to_html();
        assert_eq!(outgoing.html, parse_message_markdown(text.to_string()));
        assert_eq!(outgoing.mentions, "[]");
    }

    #[test]
    fn overlapping_styles_nest() {
        let draft = DraftText {
            text: "abcdef".to_string(),
            spans: vec![
                Span { range: 0..4, kind: SpanKind::Bold },
                Span { range: 2..6, kind: SpanKind::Italic },
            ],
        };
        assert_eq!(
            draft.to_html_with(&mut sequential_ids()).html.trim(),
            "<p><strong>ab</strong><strong><i>cd</i></strong><i>ef</i></p>"
        );
    }

    #[test]
    fn mentions_go_out_per_word_like_teams() {
        let draft = DraftText {
            text: "thanks Tijn Vandenberg".to_string(),
            spans: vec![Span {
                range: 7..22,
                kind: SpanKind::Mention { mri: "8:orgid:1".to_string(), name: "Tijn Vandenberg".to_string() },
            }],
        };
        let outgoing = draft.to_html_with(&mut sequential_ids());
        assert_eq!(
            outgoing.html.trim(),
            r#"<p>thanks <span itemscope="" itemtype="http://schema.skype.com/Mention" itemid="0">Tijn</span>&nbsp;<span itemscope="" itemtype="http://schema.skype.com/Mention" itemid="1">Vandenberg</span></p>"#
        );
        assert_eq!(
            outgoing.mentions,
            r#"[{"displayName":"Tijn","itemid":0,"mentionType":"person","mri":"8:orgid:1"},{"displayName":"Vandenberg","itemid":1,"mentionType":"person","mri":"8:orgid:1"}]"#
        );
    }

    #[test]
    fn markdown_characters_in_code_and_names_stay_literal() {
        let draft = DraftText {
            text: "see a_b_c and *x* <y>".to_string(),
            spans: vec![
                Span { range: 4..9, kind: SpanKind::InlineCode },
                Span { range: 14..21, kind: SpanKind::InlineCode },
            ],
        };
        assert_eq!(
            draft.to_html_with(&mut sequential_ids()).html.trim(),
            "<p>see <code>a_b_c</code> and <code>*x* &lt;y&gt;</code></p>"
        );
    }

    #[test]
    fn a_code_block_goes_out_as_teams_writes_it() {
        let draft = DraftText {
            text: "look:\nif a < b {\n  go();\n}\ndone".to_string(),
            spans: vec![Span { range: 6..26, kind: SpanKind::CodeBlock }],
        };
        let html = draft.to_html_with(&mut sequential_ids()).html;
        assert!(html.contains(
            r#"<pre class="language-plaintext" itemid="codeBlockEditor-id1"><code>if a &lt; b {<br>&nbsp;&nbsp;go();<br>}</code></pre>"#
        ), "{html}");
        assert!(html.contains("look:") && html.contains("done"), "{html}");
    }

    #[test]
    fn links_carry_the_teams_attributes() {
        let draft = DraftText {
            text: "the docs".to_string(),
            spans: vec![Span { range: 4..8, kind: SpanKind::Link("https://example.com/?a=1&b=2".to_string()) }],
        };
        assert_eq!(
            draft.to_html_with(&mut sequential_ids()).html.trim(),
            r#"<p>the <a href="https://example.com/?a=1&amp;b=2" itemtype="http://schema.skype.com/HyperLink" rel="noreferrer noopener" title="https://example.com/?a=1&amp;b=2" target="_blank" itemid="id1">docs</a></p>"#
        );
    }

    #[test]
    fn styles_across_lines_close_on_each_line_and_lists_still_work() {
        let draft = DraftText {
            text: "- one\n- two".to_string(),
            spans: vec![Span { range: 2..11, kind: SpanKind::Italic }],
        };
        let html = draft.to_html_with(&mut sequential_ids()).html;
        assert!(html.contains("<li><i>one</i></li>") && html.contains("<li><i>two</i></li>"), "{html}");
    }

    #[test]
    fn a_url_next_to_a_style_is_still_linked_alone() {
        let draft = DraftText {
            text: "see https://example.com now".to_string(),
            spans: vec![Span { range: 23..27, kind: SpanKind::Bold }],
        };
        let html = draft.to_html_with(&mut sequential_ids()).html;
        assert!(html.contains(r#"href="https://example.com""#), "{html}");
        assert!(html.contains("<strong> now</strong>"), "{html}");
    }

    #[test]
    fn a_failed_send_goes_back_before_what_was_typed_since() {
        let failed = DraftText {
            text: "hello world\n".to_string(),
            spans: vec![Span { range: 6..11, kind: SpanKind::Bold }],
        };
        let since = DraftText {
            text: "again".to_string(),
            spans: vec![Span { range: 0..5, kind: SpanKind::Italic }],
        };
        let restored = failed.followed_by(since);
        assert_eq!(restored.text, "hello world\nagain");
        assert_eq!(
            restored.spans,
            vec![
                Span { range: 6..11, kind: SpanKind::Bold },
                Span { range: 12..17, kind: SpanKind::Italic }
            ]
        );
    }

    #[test]
    fn highlights_are_per_line_and_combine_styles() {
        let mut draft = draft("ab\ncd");
        select(&mut draft, 0..4);
        draft.toggle(SpanKind::Bold);
        select(&mut draft, 1..2);
        draft.toggle(SpanKind::Italic);
        let theme = style::build_theme(style::ThemeName::CrewsDark, None);
        let formats: Vec<(usize, Range<usize>, Option<Weight>, Option<FontStyle>)> = draft
            .highlights(&theme)
            .into_iter()
            .map(|(line, range, format)| (line, range, format.font.map(|f| f.weight), format.font.map(|f| f.style)))
            .collect();
        assert_eq!(
            formats,
            vec![
                (0, 0..1, Some(Weight::Bold), Some(FontStyle::Normal)),
                (0, 1..2, Some(Weight::Bold), Some(FontStyle::Italic)),
                (1, 0..1, Some(Weight::Bold), Some(FontStyle::Normal)),
            ]
        );
    }

    // Random edits must never leave a span outside the text, empty, overlapping one of its kind,
    // off whole lines for a code block, or a mention not reading its name
    #[test]
    fn spans_stay_valid_through_random_edits() {
        let kinds = [
            SpanKind::Bold,
            SpanKind::Italic,
            SpanKind::Underline,
            SpanKind::Strikethrough,
            SpanKind::InlineCode,
            SpanKind::CodeBlock,
            SpanKind::Link("https://example.com".to_string()),
        ];
        let motions = [Motion::Left, Motion::Right, Motion::Up, Motion::Down, Motion::WordLeft, Motion::Home, Motion::End];
        let chars = ['a', 'b', ' ', '\n', 'é', '🙂', '*', '_', '`'];
        for seed in 0..20 {
            let mut rng = StdRng::seed_from_u64(seed);
            let mut draft = draft("start text");
            for step in 0..300 {
                match rng.random_range(0..11) {
                    0..=2 => draft.perform(Action::Edit(Edit::Insert(chars[rng.random_range(0..chars.len())]))),
                    3 => draft.perform(Action::Edit(Edit::Backspace)),
                    4 => draft.perform(Action::Edit(Edit::Delete)),
                    5 => draft.perform(Action::Move(motions[rng.random_range(0..motions.len())])),
                    6 => draft.perform(Action::Select(motions[rng.random_range(0..motions.len())])),
                    7 => draft.toggle(kinds[rng.random_range(0..kinds.len())].clone()),
                    8 => draft.insert_mention("Ana Ruiz", "8:orgid:3"),
                    9 if rng.random_bool(0.5) => draft.perform(Action::Edit(Edit::Enter)),
                    9 => {
                        if rng.random_bool(0.5) {
                            draft.undo();
                        } else {
                            draft.redo();
                        }
                    }
                    _ => draft.perform(Action::Edit(Edit::Paste(Arc::new("x\ny".to_string())))),
                }
                let text = draft.text();
                let context = format!("seed {seed} step {step}: {text:?} {:?}", draft.spans());
                for (index, span) in draft.spans().iter().enumerate() {
                    assert!(text.get(span.range.clone()).is_some(), "{context}");
                    assert!(span.range.start < span.range.end || span.kind == SpanKind::CodeBlock, "{context}");
                    if let SpanKind::Mention { name, .. } = &span.kind {
                        assert_eq!(&text[span.range.clone()], name, "{context}");
                    }
                    if span.kind == SpanKind::CodeBlock {
                        assert_eq!(whole_lines(&text, span.range.clone()), span.range, "{context}");
                    }
                    for other in &draft.spans()[index + 1..] {
                        if other.kind == span.kind && !span.kind.is_atomic() {
                            assert!(span.range.end < other.range.start, "{context}");
                        }
                    }
                }
                let html = draft.to_text().to_html().html;
                assert!(!html.contains([OPEN, CLOSE, PIECE, END]), "{context}\n{html}");
            }
        }
    }
}
