//! History of filter-input text — the `/` search, a picker's `/`-filter, the
//! command palette query. Recalled with Up/Down inside those inputs and shown
//! as its own HISTORY section in the filters sidebar.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

/// Oldest entries roll off past this many.
pub const FILTER_HISTORY_LIMIT: usize = 50;

/// Cursor into the history while the user steps through it with Up/Down.
/// Kept outside [`FilterHistory`] so stepping can stash the half-typed input
/// and restore it when moving forward past the newest entry.
#[derive(Debug, Default, Clone)]
pub struct HistoryCursor {
    /// Index into the entries matching `prefix`, newest first. `None` means
    /// the user's own (scratch) input is on screen.
    pos: Option<usize>,
    /// Input text captured when browsing started; only entries containing it
    /// (case-insensitive) are cycled through, so a typed prefix narrows recall.
    prefix: String,
    /// The input text saved when browsing started, restored by stepping
    /// forward past the newest entry.
    scratch: String,
}

impl HistoryCursor {
    /// Forget any browsing session (call when the input text is edited or the
    /// input closes).
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// True while a recalled history entry is on screen.
    pub fn active(&self) -> bool {
        self.pos.is_some()
    }
}

/// Most-recent-first list of filter-input strings. Newest entry lives at the
/// front; duplicates move to the front instead of repeating.
#[derive(Debug, Default, Clone)]
pub struct FilterHistory {
    entries: VecDeque<String>,
}

impl FilterHistory {
    /// Entries newest first, as shown in the sidebar HISTORY section.
    pub fn entries(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(String::as_str)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Record `text`: trimmed, blanks ignored, an existing entry moved to the
    /// front. Returns whether the list changed.
    pub fn push(&mut self, text: &str) -> bool {
        let text = text.trim();
        if text.is_empty() {
            return false;
        }
        if let Some(i) = self.entries.iter().position(|e| e == text) {
            if i == 0 {
                return false;
            }
            if let Some(entry) = self.entries.remove(i) {
                self.entries.push_front(entry);
            }
            return true;
        }
        if self.entries.len() >= FILTER_HISTORY_LIMIT {
            self.entries.pop_back();
        }
        self.entries.push_front(text.to_string());
        true
    }

    fn matching<'a>(&'a self, prefix: &str) -> Vec<&'a str> {
        let needle = prefix.to_lowercase();
        self.entries
            .iter()
            .filter(|e| needle.is_empty() || e.to_lowercase().contains(needle.as_str()))
            .map(String::as_str)
            .collect()
    }

    /// Step one entry older (`backward` = Up) or newer (Down). `current` is
    /// the text now in the input. Returns the text to place in the input, or
    /// `None` when the list has no further entry in that direction.
    pub fn recall(
        &self,
        cursor: &mut HistoryCursor,
        current: &str,
        backward: bool,
    ) -> Option<String> {
        if self.entries.is_empty() {
            return None;
        }
        if backward {
            if cursor.pos.is_none() {
                cursor.scratch = current.to_string();
                cursor.prefix = current.to_string();
            }
            let matches = self.matching(&cursor.prefix);
            let next = match cursor.pos {
                None if !matches.is_empty() => 0,
                None => return None,
                Some(i) if i + 1 < matches.len() => i + 1,
                Some(_) => return None,
            };
            cursor.pos = Some(next);
            matches.get(next).map(|s| s.to_string())
        } else {
            let pos = cursor.pos?;
            if pos == 0 {
                let scratch = std::mem::take(&mut cursor.scratch);
                cursor.reset();
                return Some(scratch);
            }
            let matches = self.matching(&cursor.prefix);
            cursor.pos = Some(pos - 1);
            matches.get(pos - 1).map(|s| s.to_string())
        }
    }

    /// Parse a history file (newest first, one entry per line).
    pub fn load_from(path: &Path) -> Self {
        let body = std::fs::read_to_string(path).unwrap_or_default();
        let mut history = Self::default();
        // Push oldest-first so the file's first line ends up newest.
        for line in body.lines().rev() {
            history.push(line);
        }
        history
    }

    /// Persist newest-first, one entry per line. Errors are ignored: a
    /// missing state dir must never break filtering.
    pub fn save_to(&self, path: &Path) {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let mut body = String::new();
        for entry in &self.entries {
            body.push_str(entry);
            body.push('\n');
        }
        let _ = std::fs::write(path, body);
    }
}

/// Default location of the persisted history: `$XDG_STATE_HOME/tuxedo/filter_history`.
pub fn history_path() -> Option<PathBuf> {
    Some(
        crate::xdg::state_home()?
            .join("tuxedo")
            .join("filter_history"),
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn push_trims_dedupes_and_moves_to_front() {
        let mut h = FilterHistory::default();
        assert!(!h.push("   "));
        assert!(h.push("+work"));
        assert!(h.push("@home"));
        assert!(h.push("+work"));
        assert_eq!(h.entries().collect::<Vec<_>>(), ["+work", "@home"]);
        assert!(!h.push("+work"), "already newest: no change");
    }

    #[test]
    fn push_is_capped() {
        let mut h = FilterHistory::default();
        for i in 0..FILTER_HISTORY_LIMIT + 5 {
            h.push(&format!("q{i}"));
        }
        assert_eq!(h.len(), FILTER_HISTORY_LIMIT);
        assert_eq!(h.entries().next(), Some("q54"));
        assert!(!h.entries().any(|e| e == "q0"));
    }

    #[test]
    fn recall_walks_entries_and_restores_scratch_draft() {
        let mut h = FilterHistory::default();
        h.push("older");
        h.push("newest");
        let mut cur = HistoryCursor::default();
        // Empty input matches every entry.
        assert_eq!(h.recall(&mut cur, "", true).as_deref(), Some("newest"));
        assert_eq!(h.recall(&mut cur, "newest", true).as_deref(), Some("older"));
        assert_eq!(h.recall(&mut cur, "older", true), None, "oldest: stay put");
        assert_eq!(
            h.recall(&mut cur, "older", false).as_deref(),
            Some("newest")
        );
        assert_eq!(h.recall(&mut cur, "newest", false).as_deref(), Some(""));
        assert!(!cur.active(), "back at the scratch draft");
        assert_eq!(h.recall(&mut cur, "", false), None, "nothing newer");
    }

    #[test]
    fn recall_restores_nonempty_scratch() {
        let mut h = FilterHistory::default();
        h.push("+work due:today");
        let mut cur = HistoryCursor::default();
        assert_eq!(
            h.recall(&mut cur, "+wo", true).as_deref(),
            Some("+work due:today")
        );
        assert_eq!(
            h.recall(&mut cur, "+work due:today", false).as_deref(),
            Some("+wo")
        );
    }

    #[test]
    fn recall_narrows_by_typed_prefix() {
        let mut h = FilterHistory::default();
        h.push("@home");
        h.push("+workx");
        h.push("+work");
        let mut cur = HistoryCursor::default();
        // Prefix captured as "+work": only entries containing it cycle.
        assert_eq!(h.recall(&mut cur, "+work", true).as_deref(), Some("+work"));
        assert_eq!(h.recall(&mut cur, "+work", true).as_deref(), Some("+workx"));
        assert_eq!(h.recall(&mut cur, "+workx", true), None);
        // No match for a prefix leaves the cursor inactive.
        let mut cur = HistoryCursor::default();
        assert_eq!(h.recall(&mut cur, "zzz", true), None);
        assert!(!cur.active());
    }

    #[test]
    fn load_and_save_round_trip_newest_first() {
        let path =
            std::env::temp_dir().join(format!("tuxedo-filter-history-{}.txt", std::process::id()));
        let mut h = FilterHistory::default();
        h.push("first");
        h.push("second");
        h.save_to(&path);
        let loaded = FilterHistory::load_from(&path);
        assert_eq!(loaded.entries().collect::<Vec<_>>(), ["second", "first"]);
        let _ = std::fs::remove_file(&path);
    }
}
