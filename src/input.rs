//! Unicode-aware command editing and per-connection input history.

use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::time::{Duration, Instant};
use unicode_segmentation::UnicodeSegmentation;

/// A bounded command history. Entries are stored oldest first so they can be
/// rendered directly in a history pane.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CommandHistory {
    #[serde(default = "default_history_capacity")]
    capacity: usize,
    #[serde(default)]
    entries: VecDeque<String>,
}

impl Default for CommandHistory {
    fn default() -> Self {
        Self::new(default_history_capacity())
    }
}

impl CommandHistory {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            entries: VecDeque::new(),
        }
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    pub fn set_capacity(&mut self, capacity: usize) {
        self.capacity = capacity.max(1);
        while self.entries.len() > self.capacity {
            self.entries.pop_front();
        }
    }

    pub fn push(&mut self, command: impl Into<String>) {
        let command = command.into();
        if command.trim().is_empty() {
            return;
        }
        if self.entries.back() == Some(&command) {
            return;
        }
        self.entries.push_back(command);
        while self.entries.len() > self.capacity {
            self.entries.pop_front();
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
    pub fn get(&self, index: usize) -> Option<&str> {
        self.entries.get(index).map(String::as_str)
    }
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &str> {
        self.entries.iter().map(String::as_str)
    }
    pub fn to_vec(&self) -> Vec<String> {
        self.entries.iter().cloned().collect()
    }
}

/// A terminal input line whose cursor always remains on a grapheme boundary.
/// This keeps combining marks and emoji together during editing.
#[derive(Clone, Debug, Default)]
pub struct InputBuffer {
    text: String,
    /// Byte offset into `text`, always a Unicode grapheme boundary.
    cursor: usize,
    history: CommandHistory,
    /// Index of the entry currently displayed while browsing history.
    history_index: Option<usize>,
    /// Unsubmitted input saved when history browsing starts.
    draft: Option<String>,
    last_escape: Option<Instant>,
}

impl InputBuffer {
    /// Return true when two Escape presses occur within the double-press window.
    pub fn escape_pressed(&mut self, now: Instant) -> bool {
        if self.last_escape.take().is_some_and(|last| {
            now.checked_duration_since(last)
                .is_some_and(|elapsed| elapsed <= Duration::from_millis(500))
        }) {
            self.clear();
            true
        } else {
            self.last_escape = Some(now);
            false
        }
    }

    /// An intervening key cancels the double-press sequence.
    pub fn reset_escape(&mut self) {
        self.last_escape = None;
    }

    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_history_capacity(capacity: usize) -> Self {
        Self {
            history: CommandHistory::new(capacity),
            ..Self::default()
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }
    pub fn cursor_byte(&self) -> usize {
        self.cursor
    }
    pub fn cursor_grapheme(&self) -> usize {
        self.text[..self.cursor].graphemes(true).count()
    }
    pub fn history(&self) -> &CommandHistory {
        &self.history
    }
    pub fn history_mut(&mut self) -> &mut CommandHistory {
        &mut self.history
    }
    pub fn is_browsing_history(&self) -> bool {
        self.history_index.is_some()
    }

    pub fn set_text(&mut self, text: impl Into<String>) {
        self.text = text.into();
        self.cursor = self.text.len();
        self.cancel_history_browse();
    }

    pub fn set_cursor_grapheme(&mut self, index: usize) {
        self.cursor = grapheme_boundaries(&self.text)
            .get(index)
            .copied()
            .unwrap_or(self.text.len());
    }

    pub fn insert(&mut self, ch: char) {
        self.insert_str(ch.encode_utf8(&mut [0; 4]));
    }

    pub fn insert_str(&mut self, text: &str) {
        self.cancel_history_browse();
        self.text.insert_str(self.cursor, text);
        self.cursor += text.len();
    }

    pub fn left(&mut self) -> bool {
        self.cancel_history_browse();
        let Some(previous) = self.text[..self.cursor]
            .grapheme_indices(true)
            .next_back()
            .map(|(index, _)| index)
        else {
            return false;
        };
        self.cursor = previous;
        true
    }

    pub fn right(&mut self) -> bool {
        self.cancel_history_browse();
        let Some((_, grapheme)) = self.text[self.cursor..].grapheme_indices(true).next() else {
            return false;
        };
        self.cursor += grapheme.len();
        true
    }

    pub fn home(&mut self) -> bool {
        self.cancel_history_browse();
        let changed = self.cursor != 0;
        self.cursor = 0;
        changed
    }

    pub fn end(&mut self) -> bool {
        self.cancel_history_browse();
        let changed = self.cursor != self.text.len();
        self.cursor = self.text.len();
        changed
    }

    pub fn backspace(&mut self) -> bool {
        self.cancel_history_browse();
        let Some(previous) = self.text[..self.cursor]
            .grapheme_indices(true)
            .next_back()
            .map(|(index, _)| index)
        else {
            return false;
        };
        self.text.drain(previous..self.cursor);
        self.cursor = previous;
        true
    }

    pub fn delete(&mut self) -> bool {
        self.cancel_history_browse();
        let Some((_, grapheme)) = self.text[self.cursor..].grapheme_indices(true).next() else {
            return false;
        };
        let end = self.cursor + grapheme.len();
        self.text.drain(self.cursor..end);
        true
    }

    /// Move to the beginning of the previous whitespace-delimited word.
    pub fn word_left(&mut self) -> bool {
        self.cancel_history_browse();
        let before = self.text[..self.cursor].to_owned();
        let mut index = self.cursor;
        for (start, grapheme) in before.grapheme_indices(true).rev() {
            if !grapheme.chars().all(char::is_whitespace) {
                index = start;
                break;
            }
            index = start;
        }
        let changed = index != self.cursor;
        self.cursor = index;
        changed
    }

    /// Move to the end of the next whitespace-delimited word.
    pub fn word_right(&mut self) -> bool {
        self.cancel_history_browse();
        let mut index = self.cursor;
        let mut seen_word = false;
        for (start, grapheme) in self.text[self.cursor..].grapheme_indices(true) {
            let absolute = self.cursor + start;
            if grapheme.chars().all(char::is_whitespace) {
                if seen_word {
                    index = absolute;
                    break;
                }
            } else {
                seen_word = true;
                index = absolute + grapheme.len();
            }
        }
        let changed = index != self.cursor;
        self.cursor = index;
        changed
    }

    pub fn clear(&mut self) {
        self.text.clear();
        self.cursor = 0;
        self.last_escape = None;
        self.cancel_history_browse();
    }

    /// Submit the line, recording it in history. Empty commands are ignored.
    pub fn submit(&mut self) -> Option<String> {
        let command = self.text.clone();
        if command.trim().is_empty() {
            self.clear();
            return None;
        }
        self.history.push(command.clone());
        self.clear();
        Some(command)
    }

    /// Submit without recording, useful for passwords and automatic login.
    pub fn take_without_history(&mut self) -> Option<String> {
        if self.text.trim().is_empty() {
            self.clear();
            return None;
        }
        let command = std::mem::take(&mut self.text);
        self.cursor = 0;
        self.cancel_history_browse();
        Some(command)
    }

    /// Recall the previous command and preserve the current text as a draft.
    pub fn history_up(&mut self) -> bool {
        if self.history.is_empty() {
            return false;
        }
        if self.history_index.is_none() {
            self.draft = Some(self.text.clone());
            self.history_index = Some(self.history.len() - 1);
        } else if let Some(index) = self.history_index {
            self.history_index = Some(index.saturating_sub(1));
        }
        self.load_history_entry();
        true
    }

    /// Recall a newer command, restoring the draft after the newest entry.
    pub fn history_down(&mut self) -> bool {
        let Some(index) = self.history_index else {
            return false;
        };
        if index + 1 < self.history.len() {
            self.history_index = Some(index + 1);
            self.load_history_entry();
        } else {
            self.history_index = None;
            self.text = self.draft.take().unwrap_or_default();
            self.cursor = self.text.len();
        }
        true
    }

    fn load_history_entry(&mut self) {
        if let Some(index) = self.history_index
            && let Some(command) = self.history.get(index)
        {
            self.text = command.to_owned();
            self.cursor = self.text.len();
        }
    }

    fn cancel_history_browse(&mut self) {
        self.history_index = None;
        self.draft = None;
    }
}

fn grapheme_boundaries(text: &str) -> Vec<usize> {
    let mut boundaries: Vec<_> = text
        .grapheme_indices(true)
        .map(|(index, _)| index)
        .collect();
    boundaries.push(text.len());
    boundaries
}

fn default_history_capacity() -> usize {
    crate::config::HistoryConfig::default().limit
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn double_escape_clears_draft_without_losing_history() {
        let mut input = InputBuffer::new();
        input.set_text("previous");
        input.submit();
        input.set_text("draft 🙂");
        let now = Instant::now();
        assert!(!input.escape_pressed(now));
        assert_eq!(input.text(), "draft 🙂");
        assert!(input.escape_pressed(now + Duration::from_millis(100)));
        assert_eq!(input.text(), "");
        assert_eq!(input.history().entries.len(), 1);
    }

    #[test]
    fn escape_presses_expire_and_can_be_cancelled() {
        let mut input = InputBuffer::new();
        input.set_text("draft");
        let now = Instant::now();
        assert!(!input.escape_pressed(now));
        assert!(!input.escape_pressed(now + Duration::from_secs(1)));
        input.reset_escape();
        assert!(!input.escape_pressed(now + Duration::from_millis(1100)));
        assert_eq!(input.text(), "draft");
    }

    #[test]
    fn cursor_edits_whole_graphemes() {
        let mut input = InputBuffer::new();
        input.insert_str("e\u{301}🙂x");
        assert_eq!(input.cursor_grapheme(), 3);
        input.left();
        input.backspace();
        assert_eq!(input.text(), "e\u{301}x");
        input.home();
        input.delete();
        assert_eq!(input.text(), "x");
        input.end();
        input.left();
        input.insert('!');
        assert_eq!(input.text(), "!x");
    }

    #[test]
    fn history_restores_draft_after_navigation() {
        let mut input = InputBuffer::new();
        input.set_text("first");
        input.submit();
        input.set_text("second");
        input.submit();
        input.set_text("unfinished");
        assert!(input.history_up());
        assert_eq!(input.text(), "second");
        assert!(input.history_up());
        assert_eq!(input.text(), "first");
        assert!(input.history_down());
        assert_eq!(input.text(), "second");
        assert!(input.history_down());
        assert_eq!(input.text(), "unfinished");
        assert!(!input.is_browsing_history());
    }

    #[test]
    fn history_is_bounded_and_deduplicates_consecutive_commands() {
        let mut history = CommandHistory::new(2);
        history.push("one");
        history.push("one");
        history.push("two");
        history.push("three");
        assert_eq!(history.to_vec(), vec!["two", "three"]);
    }
}
