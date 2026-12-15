//! Filter-input history: recording committed filter entries and recalling
//! them with Up/Down from the `/` search, a picker's `/`-filter, and the
//! command palette query.

use std::path::PathBuf;

use super::App;
use crate::core::FilterHistory;

impl App {
    /// Read-only view of the filter history, newest first.
    pub fn filter_history(&self) -> &FilterHistory {
        &self.filter_history
    }

    /// Load the persisted history from `path` and remember it so later pushes
    /// write back there. Called once at startup with
    /// [`crate::core::filter_history::history_path`].
    pub fn attach_filter_history(&mut self, path: PathBuf) {
        self.filter_history = FilterHistory::load_from(&path);
        self.filter_history_path = Some(path);
    }

    /// Record one committed filter entry (trimmed, blanks ignored) and persist
    /// it when a path is attached.
    pub fn record_filter_history(&mut self, text: &str) {
        if self.filter_history.push(text)
            && let Some(path) = &self.filter_history_path
        {
            self.filter_history.save_to(path);
        }
    }

    /// Enter in the `/` search box: remember the committed needle.
    pub fn commit_search_history(&mut self) {
        let needle = self.filter.search.clone();
        self.record_filter_history(&needle);
        self.reset_history_cursor();
    }

    /// Enter in the command palette: remember the query that narrowed it.
    pub fn commit_palette_history(&mut self) {
        let query = self.draft.text().to_string();
        self.record_filter_history(&query);
        self.reset_history_cursor();
    }

    /// Up/Down in the `/` search box: put the previous/next history entry into
    /// both the draft and the active search. Returns whether anything changed.
    pub fn recall_search_history(&mut self, backward: bool) -> bool {
        let current = self.filter.search.clone();
        let Some(text) = self
            .filter_history
            .recall(&mut self.history_cursor, &current, backward)
        else {
            return false;
        };
        self.draft_set(text.clone());
        self.set_search(text);
        true
    }

    /// Up/Down in a picker's `/`-filter input: swap the filter text for the
    /// previous/next history entry and re-preview the picker.
    pub fn recall_pick_filter_history(&mut self, backward: bool) -> bool {
        let current = self.pick_filter.clone();
        let Some(text) = self
            .filter_history
            .recall(&mut self.history_cursor, &current, backward)
        else {
            return false;
        };
        self.pick_filter = text;
        self.refresh_pick_after_filter();
        true
    }

    /// Up/Down in the command palette search box.
    pub fn recall_palette_history(&mut self, backward: bool) -> bool {
        let current = self.draft.text().to_string();
        let Some(text) = self
            .filter_history
            .recall(&mut self.history_cursor, &current, backward)
        else {
            return false;
        };
        self.draft_set(text.clone());
        self.command_palette.refresh(&text);
        true
    }

    /// Reset the browsing cursor — call whenever the input text changes by
    /// hand or a filter input closes.
    pub fn reset_history_cursor(&mut self) {
        self.history_cursor.reset();
    }

    /// Apply a sidebar HISTORY row: replace the active search with `text` and
    /// move it to the front of the history.
    pub(crate) fn apply_history_entry(&mut self, text: String) {
        self.record_filter_history(&text);
        self.set_search(text);
        self.reset_history_cursor();
    }
}
