use super::Store;
use super::outcome::{
    AddOutcome, BulkCompleteOutcome, BulkDeleteOutcome, BulkTagOutcome, CompleteOutcome,
    DeleteOutcome, EditOutcome, MoveOutcome, PriorityOutcome, Reconcile, StoreError, TagOutcome,
};
use crate::core::FAILED_CONTEXT;
use crate::core::outcome::RenameOutcome;
use crate::hooks::HookEvent;
use crate::recurrence::{self, RecSpec};
use crate::todo::{self, TagError, Task};

/// Which sigil a bulk tag add appends: `+project` or `@context`. Lives with
/// the store mutations so the core and the TUI share one type instead of two
/// near-identical enums. Public because `main.rs` is a separate binary crate
/// and arms the pending bulk prompt directly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TagKind {
    Project,
    Context,
}

impl TagKind {
    /// The todo.txt sigil this kind writes.
    pub fn sigil(self) -> char {
        match self {
            TagKind::Project => '+',
            TagKind::Context => '@',
        }
    }

    /// Lowercase word used in flash and hint strings.
    pub fn label(self) -> &'static str {
        match self {
            TagKind::Project => "project",
            TagKind::Context => "context",
        }
    }
}

impl Store {
    pub fn toggle_complete(&mut self, abs: usize) -> CompleteOutcome {
        match self.reconcile() {
            Reconcile::Unchanged => {}
            other => return CompleteOutcome::Aborted(other),
        }
        let Some(t) = self.tasks.get(abs) else {
            return CompleteOutcome::OutOfRange;
        };
        let was_done = t.done;
        // Capture rec/due/raw of the pre-completion task — `mark_done` rewrites
        // `raw` (and moves priority into a `pri:` tag), so the next-instance
        // build must read
        // these before the mutation lands.
        let rec_spec = if was_done {
            None
        } else {
            t.rec.as_deref().and_then(recurrence::parse_rec_spec)
        };
        let raw_before = t.raw.clone();
        let due_before = t.due.clone();

        self.push_history();
        let result = if was_done {
            self.tasks[abs].unmark_done()
        } else {
            self.tasks[abs].mark_done(&self.today)
        };
        match result {
            Ok(()) => {
                let spawned = if was_done {
                    None
                } else {
                    self.spawn_successor(abs, &raw_before, due_before.as_deref(), rec_spec)
                };
                let event = if was_done {
                    HookEvent::Uncomplete
                } else {
                    HookEvent::Complete
                };
                if let Err(e) = self.persist_with_hook(event) {
                    return CompleteOutcome::Error(e);
                }
                match (was_done, spawned) {
                    (true, _) => CompleteOutcome::Uncompleted { abs },
                    (false, Some(next)) => CompleteOutcome::CompletedSpawned { abs, next },
                    (false, None) => CompleteOutcome::Completed { abs },
                }
            }
            Err(e) => CompleteOutcome::Error(StoreError::Parse(e)),
        }
    }

    /// Mark `abs` failed and complete in one atomic step: append `@failed`,
    /// write the optional free-text reason as a quoted `fail:"…"` token, and
    /// complete the task unless it already is. A task that is already done
    /// still gets the annotation — that is how the TUI adds a failure note to
    /// an existing completion.
    pub fn complete_failed(&mut self, abs: usize, reason: Option<&str>) -> CompleteOutcome {
        match self.reconcile() {
            Reconcile::Unchanged => {}
            other => return CompleteOutcome::Aborted(other),
        }
        let Some(t) = self.tasks.get(abs) else {
            return CompleteOutcome::OutOfRange;
        };
        let was_done = t.done;
        // Capture the pre-tag raw/due: the recurring successor must not inherit
        // `@failed` / `fail:` from this failed occurrence.
        let rec_spec = if was_done {
            None
        } else {
            t.rec.as_deref().and_then(recurrence::parse_rec_spec)
        };
        let raw_before = t.raw.clone();
        let due_before = t.due.clone();

        let mut task = t.clone();
        if let Err(e) = task.add_context(FAILED_CONTEXT) {
            return match e {
                TagError::Invalid => CompleteOutcome::Error(StoreError::Tag(e)),
                TagError::Parse(e) => CompleteOutcome::Error(StoreError::Parse(e)),
            };
        }
        if let Some(reason) = reason {
            let reason = reason.trim();
            if !reason.is_empty()
                && let Err(e) = task.set_quoted_kv("fail", reason)
            {
                return match e {
                    TagError::Invalid => CompleteOutcome::Error(StoreError::Tag(e)),
                    TagError::Parse(e) => CompleteOutcome::Error(StoreError::Parse(e)),
                };
            }
        }
        if !was_done && let Err(e) = task.mark_done(&self.today) {
            return CompleteOutcome::Error(StoreError::Parse(e));
        }
        // Re-pressing `X` with the same reason on an already-annotated task
        // changes nothing: skip the write and the undo entry.
        if task.raw == raw_before {
            return CompleteOutcome::FailedMarked { abs };
        }

        self.push_history();
        self.tasks[abs] = task;
        let spawned = if was_done {
            None
        } else {
            self.spawn_successor(abs, &raw_before, due_before.as_deref(), rec_spec)
        };
        if let Err(e) = self.persist_with_hook(if was_done {
            HookEvent::Update
        } else {
            HookEvent::Complete
        }) {
            return CompleteOutcome::Error(e);
        }
        match (was_done, spawned) {
            (true, _) => CompleteOutcome::FailedMarked { abs },
            (false, Some(next)) => CompleteOutcome::CompletedSpawned { abs, next },
            (false, None) => CompleteOutcome::Completed { abs },
        }
    }

    /// Insert the next occurrence of a recurring task directly below `abs`,
    /// unless an identical live instance already exists. `raw_before` and
    /// `due_before` must be the pre-completion values.
    fn spawn_successor(
        &mut self,
        abs: usize,
        raw_before: &str,
        due_before: Option<&str>,
        spec: Option<RecSpec>,
    ) -> Option<usize> {
        let next_raw = build_next_instance(raw_before, due_before, &spec?, &self.today)?;
        // A single occurrence yields at most one live successor.
        let identity = recurrence_identity(&next_raw);
        let already_live = self
            .tasks
            .iter()
            .enumerate()
            .any(|(i, t)| i != abs && !t.done && recurrence_identity(&t.raw) == identity);
        if already_live {
            return None;
        }
        let parsed = todo::parse_line(&next_raw).ok()?;
        self.tasks.insert(abs + 1, parsed);
        Some(abs + 1)
    }

    /// Set or clear a task's priority outright (CLI `pri` / `depri`).
    pub fn set_priority_at(&mut self, abs: usize, priority: Option<char>) -> PriorityOutcome {
        match self.reconcile() {
            Reconcile::Unchanged => {}
            other => return PriorityOutcome::Aborted(other),
        }
        if abs >= self.tasks.len() {
            return PriorityOutcome::OutOfRange;
        }
        if self.tasks[abs].done {
            return PriorityOutcome::TaskDone;
        }
        self.push_history();
        match self.tasks[abs].set_priority(priority) {
            Ok(()) => match self.persist_with_hook(HookEvent::Update) {
                Ok(()) => PriorityOutcome::Changed { abs, priority },
                Err(e) => PriorityOutcome::Error(e),
            },
            Err(e) => PriorityOutcome::Error(StoreError::Parse(e)),
        }
    }

    pub fn move_tasks(&mut self, swaps: &[(usize, usize)]) -> MoveOutcome {
        match self.reconcile() {
            Reconcile::Unchanged => {}
            other => return MoveOutcome::Aborted(other),
        }
        if swaps
            .iter()
            .any(|&(abs, target)| abs >= self.tasks.len() || target >= self.tasks.len())
        {
            return MoveOutcome::OutOfRange;
        }
        if swaps.is_empty() || swaps.iter().all(|(abs, target)| abs == target) {
            return MoveOutcome::Unchanged;
        }
        let previous = self.tasks.clone();
        for &(abs, target) in swaps {
            self.tasks.swap(abs, target);
        }
        match self.persist_with_hook(HookEvent::Update) {
            Ok(()) => {
                self.history.push(previous);
                MoveOutcome::Moved
            }
            Err(e) => {
                self.tasks = previous;
                MoveOutcome::Error(e)
            }
        }
    }

    pub fn delete(&mut self, abs: usize) -> DeleteOutcome {
        match self.reconcile() {
            Reconcile::Unchanged => {}
            other => return DeleteOutcome::Aborted(other),
        }
        if abs >= self.tasks.len() {
            return DeleteOutcome::OutOfRange;
        }
        self.push_history();
        self.tasks.remove(abs);
        match self.persist_with_hook(HookEvent::Delete) {
            Ok(()) => DeleteOutcome::Deleted { abs },
            Err(e) => DeleteOutcome::Error(e),
        }
    }

    /// Add a task from free text, running the full natural-language pipeline
    /// (`inbox::canonicalize_line`). Used by the CLI `add` command.
    pub fn add_line(&mut self, text: &str) -> AddOutcome {
        self.add_with(text, true)
    }

    /// Add a task from text that is already canonical todo.txt (no NL pass,
    /// just creation-date prefix + validation). Used by the TUI add-prompt's
    /// save path, where the draft was already rewritten to canonical form.
    pub fn add_finalized(&mut self, text: &str) -> AddOutcome {
        self.add_with(text, false)
    }

    fn add_with(&mut self, text: &str, natural_language: bool) -> AddOutcome {
        let text = text.trim();
        if text.is_empty() {
            return AddOutcome::Empty;
        }
        match self.reconcile() {
            Reconcile::Unchanged => {}
            other => return AddOutcome::Aborted(other),
        }
        let parsed = if natural_language {
            match chrono::NaiveDate::parse_from_str(&self.today, "%Y-%m-%d") {
                Ok(d) => crate::inbox::canonicalize_line(text, d),
                // Defensive fallback (only a test sets a bad today): skip NL.
                Err(_) => crate::inbox::finalize_line(text, &self.today),
            }
        } else {
            crate::inbox::finalize_line(text, &self.today)
        };
        match parsed {
            Ok(mut task) => {
                self.seed_my_day(&mut task);
                self.push_history();
                self.tasks.push(task);
                let abs = self.tasks.len() - 1;
                match self.persist_with_hook(HookEvent::Create) {
                    Ok(()) => AddOutcome::Added { abs },
                    Err(e) => AddOutcome::Error(e),
                }
            }
            Err(e) => AddOutcome::Error(StoreError::Parse(e)),
        }
    }

    /// Put a brand-new task in today's My Day, the same shape `m` writes on an
    /// existing task: `@today` plus `myday:<today>`. A line that already
    /// carries a `myday:` value keeps it — the caller chose that day, or an
    /// earlier `m` stamped it — and only today's value gets the mirror.
    fn seed_my_day(&self, task: &mut Task) {
        match task.myday.as_deref() {
            Some(stamp) => {
                if stamp == self.today {
                    let _ = task.add_context("today");
                }
            }
            None => {
                // Only an ISO date is a valid stamp; a bad `today` (tests) is
                // left alone rather than written to the file.
                if chrono::NaiveDate::parse_from_str(&self.today, "%Y-%m-%d").is_err() {
                    return;
                }
                let _ = task
                    .add_context("today")
                    .and_then(|_| task.set_kv("myday", &self.today));
            }
        }
    }

    /// Replace an entire task line (CLI `replace`, TUI edit save).
    pub fn edit_line(&mut self, abs: usize, text: &str) -> EditOutcome {
        let text = text.trim();
        if text.is_empty() {
            return EditOutcome::Empty;
        }
        match self.reconcile() {
            Reconcile::Unchanged => {}
            other => return EditOutcome::Aborted(other),
        }
        if abs >= self.tasks.len() {
            return EditOutcome::OutOfRange;
        }
        self.rewrite_raw(abs, text)
    }

    /// Append text to the end of a task line (CLI `append`).
    pub fn append_at(&mut self, abs: usize, text: &str) -> EditOutcome {
        let text = text.trim();
        if text.is_empty() {
            return EditOutcome::Empty;
        }
        match self.reconcile() {
            Reconcile::Unchanged => {}
            other => return EditOutcome::Aborted(other),
        }
        if abs >= self.tasks.len() {
            return EditOutcome::OutOfRange;
        }
        let new_raw = format!("{} {}", self.tasks[abs].raw.trim_end(), text);
        self.rewrite_raw(abs, &new_raw)
    }

    /// Prepend text to the start of a task's body — after any leading
    /// priority/dates so the line stays well-formed (CLI `prepend`).
    pub fn prepend_at(&mut self, abs: usize, text: &str) -> EditOutcome {
        let text = text.trim();
        if text.is_empty() {
            return EditOutcome::Empty;
        }
        match self.reconcile() {
            Reconcile::Unchanged => {}
            other => return EditOutcome::Aborted(other),
        }
        if abs >= self.tasks.len() {
            return EditOutcome::OutOfRange;
        }
        let raw = &self.tasks[abs].raw;
        let body = todo::body_after_priority(raw);
        let prefix = &raw[..raw.len() - body.len()];
        let new_raw = if body.is_empty() {
            format!("{prefix}{text}")
        } else {
            format!("{prefix}{text} {body}")
        };
        self.rewrite_raw(abs, &new_raw)
    }

    /// Remove a single whitespace-delimited term from a task line (CLI
    /// `del N TERM`). Returns `TermNotFound` when the term isn't present.
    pub fn remove_term_at(&mut self, abs: usize, term: &str) -> EditOutcome {
        let term = term.trim();
        if term.is_empty() {
            return EditOutcome::Empty;
        }
        match self.reconcile() {
            Reconcile::Unchanged => {}
            other => return EditOutcome::Aborted(other),
        }
        if abs >= self.tasks.len() {
            return EditOutcome::OutOfRange;
        }
        let raw = &self.tasks[abs].raw;
        if !raw.split_whitespace().any(|t| t == term) {
            return EditOutcome::TermNotFound;
        }
        let new_raw = raw
            .split_whitespace()
            .filter(|t| *t != term)
            .collect::<Vec<_>>()
            .join(" ");
        self.rewrite_raw(abs, &new_raw)
    }

    /// Parse `new_raw`, snapshot for undo, replace the task at `abs`, persist.
    /// Caller is responsible for reconcile + bounds checks.
    fn rewrite_raw(&mut self, abs: usize, new_raw: &str) -> EditOutcome {
        match todo::parse_line(new_raw) {
            Ok(task) => {
                self.push_history();
                self.tasks[abs] = task;
                match self.persist_with_hook(HookEvent::Update) {
                    Ok(()) => EditOutcome::Saved { abs },
                    Err(e) => EditOutcome::Error(e),
                }
            }
            Err(e) => EditOutcome::Error(StoreError::Parse(e)),
        }
    }

    /// Put `abs` in today's My Day: stamp `@today` and `myday:<today>`.
    /// An existing `myday:` value is overwritten rather than duplicated —
    /// a task belongs to exactly one day, and `find_kv` is first-wins, so a
    /// second token would silently shadow the newer one.
    pub fn set_my_day(&mut self, abs: usize, today: &str) -> TagOutcome {
        match self.reconcile() {
            Reconcile::Unchanged => {}
            other => return TagOutcome::Aborted(other),
        }
        if abs >= self.tasks.len() {
            return TagOutcome::OutOfRange;
        }
        let mut task = self.tasks[abs].clone();
        let before = task.raw.clone();
        if let Err(e) = task
            .add_context("today")
            .and_then(|_| task.set_kv("myday", today))
        {
            return match e {
                TagError::Invalid => TagOutcome::InvalidName,
                TagError::Parse(e) => TagOutcome::Error(StoreError::Parse(e)),
            };
        }
        if task.raw == before {
            return TagOutcome::Unchanged;
        }
        self.push_history();
        self.tasks[abs] = task;
        match self.persist_with_hook(HookEvent::Update) {
            Ok(()) => TagOutcome::Added {
                abs,
                name: today.to_string(),
            },
            Err(e) => TagOutcome::Error(e),
        }
    }

    /// Take `abs` out of My Day: drop every `myday:` token and the `@today`
    /// context, so toggling twice returns the line to its original shape.
    pub fn clear_my_day(&mut self, abs: usize) -> TagOutcome {
        match self.reconcile() {
            Reconcile::Unchanged => {}
            other => return TagOutcome::Aborted(other),
        }
        if abs >= self.tasks.len() {
            return TagOutcome::OutOfRange;
        }
        let mut task = self.tasks[abs].clone();
        let before = task.raw.clone();
        if let Err(e) = task
            .remove_kv("myday")
            .and_then(|_| task.remove_context("today"))
        {
            return match e {
                TagError::Invalid => TagOutcome::InvalidName,
                TagError::Parse(e) => TagOutcome::Error(StoreError::Parse(e)),
            };
        }
        if task.raw == before {
            return TagOutcome::Unchanged;
        }
        self.push_history();
        self.tasks[abs] = task;
        match self.persist_with_hook(HookEvent::Update) {
            Ok(()) => TagOutcome::Removed {
                abs,
                name: "today".to_string(),
            },
            Err(e) => TagOutcome::Error(e),
        }
    }

    pub fn rename_project(&mut self, name: &str, new_name: &str) -> RenameOutcome {
        match self.reconcile() {
            Reconcile::Unchanged => {}
            other => return RenameOutcome::Aborted(other),
        }
        if !todo::is_valid_tag_name(new_name) {
            return RenameOutcome::InvalidName;
        }

        let to_rename: Vec<usize> = self
            .tasks
            .iter()
            .enumerate()
            .filter(|(_, t)| t.projects.iter().any(|p| p == name))
            .map(|(i, _)| i)
            .collect();
        if to_rename.is_empty() {
            return RenameOutcome::NothingToRename;
        }
        self.push_history();

        let mut renamed = 0;
        for abs in to_rename {
            match self.tasks[abs].rename_project(name, new_name) {
                Ok(true) => renamed += 1,
                Ok(false) => {}
                Err(e) => return RenameOutcome::Error(StoreError::Tag(e)),
            }
        }

        match self.persist_with_hook(HookEvent::Update) {
            Ok(()) => RenameOutcome::Done { renamed },
            Err(e) => RenameOutcome::Error(e),
        }
    }

    pub fn rename_context(&mut self, name: &str, new_name: &str) -> RenameOutcome {
        match self.reconcile() {
            Reconcile::Unchanged => {}
            other => return RenameOutcome::Aborted(other),
        }
        if !todo::is_valid_tag_name(new_name) {
            return RenameOutcome::InvalidName;
        }

        let to_rename: Vec<usize> = self
            .tasks
            .iter()
            .enumerate()
            .filter(|(_, t)| t.contexts.iter().any(|c| c == name))
            .map(|(i, _)| i)
            .collect();
        if to_rename.is_empty() {
            return RenameOutcome::NothingToRename;
        }
        self.push_history();

        let mut renamed = 0;
        for abs in to_rename {
            match self.tasks[abs].rename_context(name, new_name) {
                Ok(true) => renamed += 1,
                Ok(false) => {}
                Err(e) => return RenameOutcome::Error(StoreError::Tag(e)),
            }
        }

        match self.persist_with_hook(HookEvent::Update) {
            Ok(()) => RenameOutcome::Done { renamed },
            Err(e) => RenameOutcome::Error(e),
        }
    }

    /// Add `+name` to the task, or remove it when already present.
    pub fn toggle_project(&mut self, abs: usize, name: &str) -> TagOutcome {
        self.toggle_tag(abs, name, true)
    }

    /// Add `@name` to the task, or remove it when already present.
    pub fn toggle_context(&mut self, abs: usize, name: &str) -> TagOutcome {
        self.toggle_tag(abs, name, false)
    }

    fn toggle_tag(&mut self, abs: usize, name: &str, project: bool) -> TagOutcome {
        let name = name.trim();
        match self.reconcile() {
            Reconcile::Unchanged => {}
            other => return TagOutcome::Aborted(other),
        }
        if abs >= self.tasks.len() {
            return TagOutcome::OutOfRange;
        }
        let tags = if project {
            &self.tasks[abs].projects
        } else {
            &self.tasks[abs].contexts
        };
        let has = tags.iter().any(|t| t == name);
        let mut task = self.tasks[abs].clone();
        let result = match (project, has) {
            (true, true) => task.remove_project(name),
            (true, false) => task.add_project(name),
            (false, true) => task.remove_context(name),
            (false, false) => task.add_context(name),
        };
        match result {
            Ok(_) => {
                self.push_history();
                self.tasks[abs] = task;
                if let Err(e) = self.persist_with_hook(HookEvent::Update) {
                    return TagOutcome::Error(e);
                }
                if has {
                    TagOutcome::Removed {
                        abs,
                        name: name.to_string(),
                    }
                } else {
                    TagOutcome::Added {
                        abs,
                        name: name.to_string(),
                    }
                }
            }
            Err(TagError::Invalid) => TagOutcome::InvalidName,
            Err(TagError::Parse(e)) => TagOutcome::Error(StoreError::Parse(e)),
        }
    }

    /// Bulk-complete the given task indices, spawning recurring successors.
    /// Indices that are out of range or already done are skipped.
    pub fn complete_many(&mut self, indices: &[usize]) -> BulkCompleteOutcome {
        match self.reconcile() {
            Reconcile::Unchanged => {}
            other => return BulkCompleteOutcome::Aborted(other),
        }
        let to_complete: Vec<usize> = indices
            .iter()
            .copied()
            .filter(|&i| i < self.tasks.len() && !self.tasks[i].done)
            .collect();
        if to_complete.is_empty() {
            return BulkCompleteOutcome::NothingToComplete;
        }
        self.push_history();
        // Pass 1: complete in place, collecting spawn lines by original index.
        let mut spawns: Vec<(usize, todo::Task)> = Vec::new();
        for abs in to_complete.iter().copied() {
            let t = &self.tasks[abs];
            let raw = t.raw.clone();
            let due = t.due.clone();
            let rec_spec = t.rec.as_deref().and_then(recurrence::parse_rec_spec);
            // `mark_done` only fails if the rewritten line won't parse; the
            // task is then left as-is, like before.
            let _ = self.tasks[abs].mark_done(&self.today);
            if let Some(spec) = rec_spec
                && let Some(next_raw) =
                    build_next_instance(&raw, due.as_deref(), &spec, &self.today)
                && let Ok(next) = todo::parse_line(&next_raw)
            {
                spawns.push((abs, next));
            }
        }
        // Pass 2: insert spawns at original_abs+1, descending, so later inserts
        // can't shift earlier indices.
        spawns.sort_by_key(|s| std::cmp::Reverse(s.0));
        let spawned = spawns.len();
        for (abs, parsed) in spawns {
            self.tasks.insert(abs + 1, parsed);
        }
        let completed = to_complete.len();
        match self.persist_with_hook(HookEvent::Complete) {
            Ok(()) => BulkCompleteOutcome::Done { completed, spawned },
            Err(e) => BulkCompleteOutcome::Error(e),
        }
    }

    /// Bulk-delete the given task indices.
    pub fn delete_many(&mut self, indices: &[usize]) -> BulkDeleteOutcome {
        match self.reconcile() {
            Reconcile::Unchanged => {}
            other => return BulkDeleteOutcome::Aborted(other),
        }
        let mut indices: Vec<usize> = indices
            .iter()
            .copied()
            .filter(|&i| i < self.tasks.len())
            .collect();
        if indices.is_empty() {
            return BulkDeleteOutcome::Nothing;
        }
        indices.sort_by(|a, b| b.cmp(a));
        self.push_history();
        let deleted = indices.len();
        for abs in indices {
            self.tasks.remove(abs);
        }
        match self.persist_with_hook(HookEvent::Delete) {
            Ok(()) => BulkDeleteOutcome::Done { deleted },
            Err(e) => BulkDeleteOutcome::Error(e),
        }
    }

    /// Add `@name` to every task at `indices`. Upsert: a task that already
    /// carries the context is counted as `unchanged` and left alone — this
    /// never removes. One history entry covers the whole batch.
    pub fn add_context_many(&mut self, indices: &[usize], name: &str) -> BulkTagOutcome {
        self.add_tag_many(indices, name, TagKind::Context)
    }

    /// Add `+name` to every task at `indices`. Upsert, like
    /// [`Store::add_context_many`].
    pub fn add_project_many(&mut self, indices: &[usize], name: &str) -> BulkTagOutcome {
        self.add_tag_many(indices, name, TagKind::Project)
    }

    fn add_tag_many(&mut self, indices: &[usize], name: &str, kind: TagKind) -> BulkTagOutcome {
        // Validate once, before touching anything: a bad name must cost zero
        // mutations (and zero history entries).
        let name = name.trim();
        if !todo::is_valid_tag_name(name) {
            return BulkTagOutcome::InvalidName;
        }
        match self.reconcile() {
            Reconcile::Unchanged => {}
            other => return BulkTagOutcome::Aborted(other),
        }
        let mut indices: Vec<usize> = indices
            .iter()
            .copied()
            .filter(|&i| i < self.tasks.len())
            .collect();
        indices.sort_unstable();
        indices.dedup();
        if indices.is_empty() {
            return BulkTagOutcome::Nothing;
        }

        // Build every rewritten task before committing any of them, so a
        // parse failure cannot leave a half-applied batch behind.
        let targeted = indices.len();
        let mut updates: Vec<(usize, todo::Task)> = Vec::with_capacity(targeted);
        for abs in indices {
            let mut task = self.tasks[abs].clone();
            let added = match kind {
                TagKind::Project => task.add_project(name),
                TagKind::Context => task.add_context(name),
            };
            match added {
                Ok(true) => updates.push((abs, task)),
                Ok(false) => {}
                Err(TagError::Invalid) => return BulkTagOutcome::InvalidName,
                Err(TagError::Parse(e)) => return BulkTagOutcome::Error(StoreError::Parse(e)),
            }
        }
        if updates.is_empty() {
            return BulkTagOutcome::Nothing;
        }
        let changed = updates.len();
        let unchanged = targeted - changed;

        self.push_history();
        for (abs, task) in updates {
            self.tasks[abs] = task;
        }
        match self.persist_with_hook(HookEvent::Update) {
            Ok(()) => BulkTagOutcome::Done { changed, unchanged },
            Err(e) => BulkTagOutcome::Error(e),
        }
    }
}

/// Identity of a recurring task for duplicate-spawn detection: the body with
/// the `due:` and `t:` tokens removed and whitespace normalized. Two
/// occurrences of the same recurrence share this identity regardless of their
/// due and threshold dates.
fn recurrence_identity(raw: &str) -> String {
    todo::body_after_priority(raw)
        .split_whitespace()
        .filter(|tok| !tok.starts_with("due:") && !tok.starts_with("t:"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Build the raw line for the next occurrence of a recurring task.
///
/// Inputs are the pre-completion `raw`, the pre-completion `due:` value
/// (strict-mode anchor), the parsed `RecSpec`, and `today`. Strict mode anchors
/// on the previous due date when present and parseable, else today + interval.
///
/// An absolute `t:YYYY-MM-DD` threshold moves with the task: with a parseable
/// `due:` it keeps its gap to the due date; without one it advances by the
/// interval itself, from the old threshold (strict) or from today. Relative
/// thresholds (`t:-3d`) already follow `due:` and are copied verbatim.
/// Date overflow returns `None` so the caller skips spawning.
fn build_next_instance(
    raw: &str,
    due: Option<&str>,
    spec: &RecSpec,
    today: &str,
) -> Option<String> {
    use chrono::NaiveDate;
    let today_date = NaiveDate::parse_from_str(today, "%Y-%m-%d").ok()?;
    let due_date = due.and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok());
    let anchor = if spec.strict {
        due_date.unwrap_or(today_date)
    } else {
        today_date
    };
    let next_due = recurrence::advance(anchor, spec)?;
    let next_due_str = next_due.format("%Y-%m-%d").to_string();

    let body = todo::body_after_priority(raw);

    // The task's threshold is its first `t:` value; only an absolute one moves.
    let threshold = body
        .split_whitespace()
        .find_map(|tok| tok.strip_prefix("t:").filter(|v| !v.is_empty()));
    let next_threshold = match threshold.and_then(|v| NaiveDate::parse_from_str(v, "%Y-%m-%d").ok())
    {
        Some(t) => Some(match due_date {
            Some(d) => next_due.checked_add_signed(t.signed_duration_since(d))?,
            None => recurrence::advance(if spec.strict { t } else { today_date }, spec)?,
        }),
        None => None,
    };

    // Substitute the first `due:` with the new value, drop later `due:` dups,
    // and replace the threshold token when it moved.
    let mut out_tokens: Vec<String> = Vec::new();
    let mut due_seen = false;
    let mut threshold_seen = false;
    for tok in body.split_whitespace() {
        if let Some(rest) = tok.strip_prefix("due:")
            && !rest.is_empty()
        {
            if !due_seen {
                out_tokens.push(format!("due:{next_due_str}"));
                due_seen = true;
            }
            continue;
        }
        if let Some(next) = next_threshold
            && !threshold_seen
            && tok.strip_prefix("t:").is_some_and(|v| !v.is_empty())
        {
            out_tokens.push(format!("t:{}", next.format("%Y-%m-%d")));
            threshold_seen = true;
            continue;
        }
        out_tokens.push(tok.to_string());
    }
    if !due_seen {
        out_tokens.push(format!("due:{next_due_str}"));
    }

    let prefix = match todo::parse_line(raw).ok().and_then(|t| t.priority) {
        Some(p) => format!("({p}) {today} "),
        None => format!("{today} "),
    };
    Some(format!("{prefix}{}", out_tokens.join(" ")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::outcome::CompleteOutcome;
    use crate::core::test_support::build_store;
    use crate::hooks::{HookConfig, HookEvent, HookExecution};

    #[test]
    fn generic_hook_covers_all_live_mutations() {
        let generic = std::path::PathBuf::from("/definitely/not/a/generic-hook");
        let mut store = build_store("first\nsecond\n");
        store.set_hooks(HookConfig {
            after_mutation: Some(generic.clone()),
        });

        store.add_finalized("third");
        let report = store.run_pending_hook().expect("create report").report;
        assert_eq!(report.event, HookEvent::Create);
        assert_eq!(report.script, generic);
        assert_eq!(report.execution, HookExecution::SpawnFailed);

        store.append_at(0, "updated");
        let report = store.run_pending_hook().expect("update report").report;
        assert_eq!(report.event, HookEvent::Update);

        store.complete_many(&[0, 1]);
        let report = store.run_pending_hook().expect("complete report").report;
        assert_eq!(report.event, HookEvent::Complete);

        store.toggle_complete(0);
        let report = store.run_pending_hook().expect("uncomplete report").report;
        assert_eq!(report.event, HookEvent::Uncomplete);

        store.delete_many(&[0, 1]);
        let report = store.run_pending_hook().expect("hook run").report;
        assert_eq!(report.event, HookEvent::Delete);
        assert!(store.run_pending_hook().is_none(), "hook runs once");

        store.undo();
        let report = store.run_pending_hook().expect("undo report").report;
        assert_eq!(report.event, HookEvent::Undo);
    }

    #[test]
    fn set_my_day_stamps_context_and_date() {
        let mut store = build_store("Practice sidecar +homelab\n");
        assert!(matches!(
            store.set_my_day(0, "2026-05-06"),
            TagOutcome::Added { .. }
        ));
        let raw = &store.tasks()[0].raw;
        assert_eq!(raw, "Practice sidecar +homelab @today myday:2026-05-06");
        assert_eq!(store.tasks()[0].myday.as_deref(), Some("2026-05-06"));
        assert!(store.tasks()[0].contexts.iter().any(|c| c == "today"));
    }

    #[test]
    fn set_my_day_overrides_a_previous_day() {
        let mut store = build_store("Carried over myday:2026-05-01 @today\n");
        assert!(matches!(
            store.set_my_day(0, "2026-05-06"),
            TagOutcome::Added { .. }
        ));
        // One token, new value, same position; the stale context isn't doubled.
        assert_eq!(store.tasks()[0].raw, "Carried over myday:2026-05-06 @today");
        assert_eq!(store.tasks()[0].myday.as_deref(), Some("2026-05-06"));
    }

    #[test]
    fn set_my_day_is_a_no_op_when_already_today() {
        let mut store = build_store("Task @today myday:2026-05-06\n");
        assert!(matches!(
            store.set_my_day(0, "2026-05-06"),
            TagOutcome::Unchanged
        ));
    }

    #[test]
    fn clear_my_day_removes_tag_and_context() {
        let mut store = build_store("Task +work @today myday:2026-05-06\n");
        assert!(matches!(store.clear_my_day(0), TagOutcome::Removed { .. }));
        assert_eq!(store.tasks()[0].raw, "Task +work");
        assert!(store.tasks()[0].myday.is_none());
        // Toggling again is a no-op, not an error.
        assert!(matches!(store.clear_my_day(0), TagOutcome::Unchanged));
    }

    #[test]
    fn toggle_complete_marks_pending_task_done() {
        let mut store = build_store("a\n");
        assert!(matches!(
            store.toggle_complete(0),
            CompleteOutcome::Completed { .. }
        ));
        assert!(store.tasks()[0].done);
    }

    #[test]
    fn toggle_complete_undoes_done_task() {
        let mut store = build_store("x 2026-05-05 2026-05-01 finish report\n");
        assert!(store.tasks()[0].done);
        assert!(matches!(
            store.toggle_complete(0),
            CompleteOutcome::Uncompleted { .. }
        ));
        assert!(!store.tasks()[0].done);
        assert_eq!(store.tasks()[0].raw, "2026-05-01 finish report");
    }

    #[test]
    fn toggle_complete_spawns_next_for_strict_monthly() {
        let mut store = build_store("(A) 2026-04-15 Pay rent due:2026-04-15 rec:+1m\n");
        assert!(matches!(
            store.toggle_complete(0),
            CompleteOutcome::CompletedSpawned { .. }
        ));
        assert_eq!(store.tasks().len(), 2);
        assert!(store.tasks()[0].done);
        assert!(!store.tasks()[1].done);
        assert_eq!(store.tasks()[1].due.as_deref(), Some("2026-05-15"));
        assert_eq!(store.tasks()[1].rec.as_deref(), Some("+1m"));
        assert_eq!(store.tasks()[1].priority, Some('A'));
        assert!(!store.tasks()[1].raw.contains("pri:"));
        assert!(store.tasks()[0].raw.ends_with(" pri:A"));
    }

    #[test]
    fn toggle_complete_spawns_next_for_normal_weekly_no_due() {
        let mut store = build_store("Water plants rec:1w\n");
        store.set_today("2026-05-09".to_string());
        store.toggle_complete(0);
        assert_eq!(store.tasks().len(), 2);
        assert_eq!(store.tasks()[1].due.as_deref(), Some("2026-05-16"));
        assert_eq!(store.tasks()[1].rec.as_deref(), Some("1w"));
    }

    #[test]
    fn toggle_complete_clamps_month_end() {
        let mut store = build_store("Pay bill due:2026-01-31 rec:+1m\n");
        store.set_today("2026-01-31".to_string());
        store.toggle_complete(0);
        assert_eq!(store.tasks()[1].due.as_deref(), Some("2026-02-28"));
    }

    #[test]
    fn toggle_complete_no_rec_does_not_spawn() {
        let mut store = build_store("a\n");
        store.toggle_complete(0);
        assert_eq!(store.tasks().len(), 1);
    }

    #[test]
    fn toggle_complete_invalid_rec_completes_without_spawn() {
        let mut store = build_store("a rec:bogus\n");
        assert!(matches!(
            store.toggle_complete(0),
            CompleteOutcome::Completed { .. }
        ));
        assert_eq!(store.tasks().len(), 1);
        assert!(store.tasks()[0].done);
    }

    #[test]
    fn complete_failed_tags_reason_and_completes() {
        let mut store = build_store("deploy release +work\n");
        assert!(matches!(
            store.complete_failed(0, Some("bank down")),
            CompleteOutcome::Completed { .. }
        ));
        assert_eq!(
            store.tasks()[0].raw,
            "x 2026-05-06 2026-05-06 deploy release +work @failed fail:\"bank down\""
        );
        assert!(store.tasks()[0].done);
        assert!(store.tasks()[0].contexts.iter().any(|c| c == "failed"));
        // One undo reverts the tag, the token, and the completion together.
        store.undo();
        assert_eq!(store.tasks()[0].raw, "deploy release +work");
    }

    #[test]
    fn complete_failed_without_reason_omits_the_token() {
        let mut store = build_store("a\n");
        assert!(matches!(
            store.complete_failed(0, Some("   ")),
            CompleteOutcome::Completed { .. }
        ));
        assert_eq!(store.tasks()[0].raw, "x 2026-05-06 2026-05-06 a @failed");
        assert!(!store.tasks()[0].raw.contains("fail:"));
    }

    #[test]
    fn complete_failed_annotates_an_already_done_task() {
        let mut store = build_store("x 2026-05-05 2026-05-01 ship it\n");
        assert!(matches!(
            store.complete_failed(0, Some("reverted")),
            CompleteOutcome::FailedMarked { .. }
        ));
        assert!(store.tasks()[0].done);
        assert_eq!(
            store.tasks()[0].raw,
            "x 2026-05-05 2026-05-01 ship it @failed fail:\"reverted\""
        );
    }

    #[test]
    fn complete_failed_successor_drops_the_failure_tags() {
        let mut store = build_store("Pay rent due:2026-04-15 rec:+1m\n");
        assert!(matches!(
            store.complete_failed(0, Some("card declined")),
            CompleteOutcome::CompletedSpawned { .. }
        ));
        assert_eq!(store.tasks().len(), 2);
        assert!(store.tasks()[0].contexts.iter().any(|c| c == "failed"));
        assert!(
            !store.tasks()[1].contexts.iter().any(|c| c == "failed"),
            "the next occurrence must not inherit @failed"
        );
        assert!(
            !store.tasks()[1].raw.contains("fail:"),
            "the next occurrence must not inherit fail:"
        );
    }

    #[test]
    fn complete_failed_is_idempotent_on_an_annotated_done_task() {
        let mut store = build_store("x 2026-05-05 2026-05-01 ship it @failed fail:\"reverted\"\n");
        assert!(matches!(
            store.complete_failed(0, Some("reverted")),
            CompleteOutcome::FailedMarked { .. }
        ));
        // No write, so undo has nothing to roll back.
        assert!(matches!(store.undo(), crate::core::UndoOutcome::Nothing));
    }

    #[test]
    fn complete_failed_out_of_range_is_a_no_op() {
        let mut store = build_store("a\n");
        assert!(matches!(
            store.complete_failed(9, Some("x")),
            CompleteOutcome::OutOfRange
        ));
        assert_eq!(store.tasks()[0].raw, "a");
    }

    #[test]
    fn toggle_complete_strict_with_bad_due_falls_back_to_today() {
        let mut store = build_store("Stretch due:tomorrow rec:+2d\n");
        store.set_today("2026-05-09".to_string());
        store.toggle_complete(0);
        assert_eq!(store.tasks().len(), 2);
        assert_eq!(store.tasks()[1].due.as_deref(), Some("2026-05-11"));
    }

    #[test]
    fn toggle_complete_undo_rolls_back_completion_and_spawn() {
        let mut store = build_store("Do thing due:2026-05-15 rec:+1w\n");
        store.toggle_complete(0);
        assert_eq!(store.tasks().len(), 2);
        store.undo();
        assert_eq!(store.tasks().len(), 1);
        assert!(!store.tasks()[0].done);
    }

    #[test]
    fn toggle_complete_does_not_respawn_when_live_successor_exists() {
        let mut store = build_store("Water plants due:2026-05-15 rec:1d\n");
        store.set_today("2026-05-15".to_string());
        store.toggle_complete(0);
        assert_eq!(store.tasks().len(), 2);
        store.toggle_complete(0);
        assert_eq!(store.tasks().len(), 2);
        assert!(!store.tasks()[0].done);
        assert!(matches!(
            store.toggle_complete(0),
            CompleteOutcome::Completed { .. }
        ));
        assert_eq!(store.tasks().len(), 2);
    }

    #[test]
    fn toggle_complete_drops_duplicate_due_tokens_in_spawn() {
        let mut store = build_store("Bug due:2026-05-15 due:2026-09-09 rec:+1d\n");
        store.toggle_complete(0);
        let next_raw = &store.tasks()[1].raw;
        assert_eq!(next_raw.matches("due:").count(), 1);
        assert!(next_raw.contains("due:2026-05-16"));
    }

    fn spawned_raw(line: &str, today: &str) -> String {
        let mut store = build_store(&format!("{line}\n"));
        store.set_today(today.to_string());
        assert!(matches!(
            store.toggle_complete(0),
            CompleteOutcome::CompletedSpawned { .. }
        ));
        store.tasks()[1].raw.clone()
    }

    #[test]
    fn spawn_shifts_absolute_threshold_with_due_strict() {
        let raw = spawned_raw("test due:2026-09-02 t:2026-09-01 rec:+1y", "2026-09-05");
        assert_eq!(raw, "2026-09-05 test due:2027-09-02 t:2027-09-01 rec:+1y");
    }

    #[test]
    fn spawn_keeps_threshold_gap_to_due_non_strict() {
        // Completed late: the new due is today + 1y; t: stays one day before it.
        let raw = spawned_raw("test due:2026-09-02 t:2026-09-01 rec:1y", "2026-09-05");
        assert_eq!(raw, "2026-09-05 test due:2027-09-05 t:2027-09-04 rec:1y");
    }

    #[test]
    fn spawn_keeps_threshold_gap_across_month_end_clamp() {
        let raw = spawned_raw("Pay t:2026-01-21 due:2026-01-31 rec:+1m", "2026-01-31");
        assert_eq!(raw, "2026-01-31 Pay t:2026-02-18 due:2026-02-28 rec:+1m");
    }

    #[test]
    fn spawn_advances_threshold_without_due_strict_from_old_threshold() {
        let raw = spawned_raw("Review t:2026-05-01 rec:+1m", "2026-05-20");
        assert_eq!(raw, "2026-05-20 Review t:2026-06-01 rec:+1m due:2026-06-20");
    }

    #[test]
    fn spawn_advances_threshold_without_due_non_strict_from_today() {
        let raw = spawned_raw("Review t:2026-05-01 rec:1w", "2026-05-20");
        assert_eq!(raw, "2026-05-20 Review t:2026-05-27 rec:1w due:2026-05-27");
    }

    #[test]
    fn spawn_leaves_relative_threshold_untouched() {
        let raw = spawned_raw("Rent due:2026-06-01 t:-3d rec:+1m", "2026-05-30");
        assert_eq!(raw, "2026-05-30 Rent due:2026-07-01 t:-3d rec:+1m");
    }

    #[test]
    fn complete_many_shifts_absolute_threshold() {
        let mut store = build_store("test due:2026-09-02 t:2026-09-01 rec:+1y\n");
        store.complete_many(&[0]);
        assert_eq!(store.tasks()[1].threshold.as_deref(), Some("2027-09-01"));
    }

    #[test]
    fn completing_prioritized_recurrence_stashes_pri_shifts_threshold_once() {
        let line = "(B) 2026-09-01 test due:2026-09-02 t:2026-09-01 rec:1y";
        let mut store = build_store(&format!("{line}\n"));
        store.set_today("2026-09-05".to_string());
        assert!(matches!(
            store.toggle_complete(0),
            CompleteOutcome::CompletedSpawned { .. }
        ));
        assert!(store.tasks()[0].raw.ends_with(" pri:B"));
        assert_eq!(
            store.tasks()[1].raw,
            "(B) 2026-09-05 test due:2027-09-05 t:2027-09-04 rec:1y"
        );
        // Reopen and complete again: the live successor (different `t:` and
        // `due:` from what this pass would build) blocks a second spawn.
        store.toggle_complete(0);
        assert_eq!(store.tasks()[0].raw, line);
        store.set_today("2026-09-10".to_string());
        assert!(matches!(
            store.toggle_complete(0),
            CompleteOutcome::Completed { .. }
        ));
        assert_eq!(store.tasks().len(), 2);
    }

    #[test]
    fn add_line_runs_natural_language() {
        let mut store = build_store("");
        assert!(matches!(
            store.add_line("Buy milk tomorrow"),
            AddOutcome::Added { .. }
        ));
        assert_eq!(store.tasks().len(), 1);
        assert!(store.tasks()[0].raw.contains("Buy milk"));
        // build_store today = 2026-05-06.
        assert_eq!(store.tasks()[0].due.as_deref(), Some("2026-05-07"));
    }

    #[test]
    fn add_finalized_does_not_reinterpret_prose() {
        let mut store = build_store("");
        store.add_finalized("Buy milk tomorrow");
        assert_eq!(store.tasks().len(), 1);
        // No NL pass: "tomorrow" stays literal, no due assigned.
        assert!(store.tasks()[0].due.is_none());
    }

    #[test]
    fn add_line_joins_todays_my_day() {
        let mut store = build_store("");
        assert!(matches!(
            store.add_line("Buy milk"),
            AddOutcome::Added { .. }
        ));
        let task = &store.tasks()[0];
        assert_eq!(task.myday.as_deref(), Some("2026-05-06"));
        assert!(task.contexts.iter().any(|c| c == "today"));
        assert!(task.raw.ends_with("Buy milk @today myday:2026-05-06"));
    }

    #[test]
    fn add_finalized_joins_todays_my_day() {
        let mut store = build_store("");
        store.add_finalized("Buy milk");
        let task = &store.tasks()[0];
        assert_eq!(task.myday.as_deref(), Some("2026-05-06"));
        assert!(task.contexts.iter().any(|c| c == "today"));
        assert!(task.raw.ends_with("Buy milk @today myday:2026-05-06"));
    }

    #[test]
    fn add_keeps_an_explicit_my_day_stamp() {
        let mut store = build_store("");
        store.add_finalized("Carried over myday:2026-05-01");
        let task = &store.tasks()[0];
        // Another day was chosen explicitly; no mirror for today is added.
        assert_eq!(task.myday.as_deref(), Some("2026-05-01"));
        assert!(!task.contexts.iter().any(|c| c == "today"));
    }

    #[test]
    fn add_mirrors_an_explicit_todays_stamp_once() {
        let mut store = build_store("");
        store.add_finalized("Planned myday:2026-05-06");
        let task = &store.tasks()[0];
        assert_eq!(task.myday.as_deref(), Some("2026-05-06"));
        assert!(task.contexts.iter().any(|c| c == "today"));
        assert_eq!(task.raw.matches("myday:").count(), 1);
    }

    #[test]
    fn adding_to_my_day_is_one_undo_step() {
        let mut store = build_store("a\n");
        store.add_line("b");
        assert_eq!(store.tasks().len(), 2);
        store.undo();
        assert_eq!(store.tasks().len(), 1);
        assert_eq!(store.tasks()[0].raw, "a");
    }

    #[test]
    fn set_priority_refuses_done_task() {
        let raw = "x 2026-05-05 2026-05-01 report pri:A";
        let mut store = build_store(&format!("{raw}\n"));
        assert!(matches!(
            store.set_priority_at(0, Some('B')),
            PriorityOutcome::TaskDone
        ));
        assert!(matches!(
            store.set_priority_at(0, None),
            PriorityOutcome::TaskDone
        ));
        assert_eq!(store.tasks()[0].raw, raw);
    }

    #[test]
    fn complete_stashes_priority_and_uncomplete_restores_it() {
        let mut store = build_store("(A) 2026-05-01 report @work\n");
        store.toggle_complete(0);
        let t = &store.tasks()[0];
        assert!(t.done);
        assert_eq!(t.priority, None);
        assert!(t.raw.starts_with("x "));
        assert!(
            t.raw.ends_with(" 2026-05-01 report @work pri:A"),
            "{}",
            t.raw
        );
        store.toggle_complete(0);
        assert_eq!(store.tasks()[0].raw, "(A) 2026-05-01 report @work");
        assert_eq!(store.tasks()[0].priority, Some('A'));
    }

    #[test]
    fn complete_without_priority_adds_no_tag() {
        let mut store = build_store("2026-05-01 report\n");
        store.toggle_complete(0);
        assert!(!store.tasks()[0].raw.contains("pri:"));
        store.toggle_complete(0);
        assert_eq!(store.tasks()[0].raw, "2026-05-01 report");
    }

    #[test]
    fn undo_of_prioritized_completion_is_exact() {
        let mut store = build_store("(B) 2026-05-01 report\n");
        store.toggle_complete(0);
        store.undo();
        assert_eq!(store.tasks()[0].raw, "(B) 2026-05-01 report");
    }

    #[test]
    fn complete_many_stashes_priority_and_spawn_keeps_it() {
        let mut store = build_store("(C) 2026-05-01 water rec:1w\n");
        store.complete_many(&[0]);
        assert!(store.tasks()[0].raw.ends_with(" pri:C"));
        assert_eq!(store.tasks()[1].priority, Some('C'));
        assert!(!store.tasks()[1].raw.contains("pri:"));
    }

    #[test]
    fn set_priority_and_depri() {
        let mut store = build_store("buy milk\n");
        assert!(matches!(
            store.set_priority_at(0, Some('A')),
            PriorityOutcome::Changed {
                priority: Some('A'),
                ..
            }
        ));
        assert_eq!(store.tasks()[0].priority, Some('A'));
        store.set_priority_at(0, None);
        assert_eq!(store.tasks()[0].priority, None);
    }

    #[test]
    fn move_task_persists_and_undoes() {
        let mut store = build_store("first\nsecond\nthird\n");
        assert!(matches!(
            store.move_tasks(&[(1, 2), (0, 1)]),
            MoveOutcome::Moved
        ));
        assert_eq!(
            store
                .tasks()
                .iter()
                .map(|task| task.raw.as_str())
                .collect::<Vec<_>>(),
            ["third", "first", "second"]
        );
        assert_eq!(
            std::fs::read_to_string(&store.file_path).expect("read todo.txt"),
            "third\nfirst\nsecond\n"
        );
        store.undo();
        assert_eq!(
            store
                .tasks()
                .iter()
                .map(|task| task.raw.as_str())
                .collect::<Vec<_>>(),
            ["first", "second", "third"]
        );
    }

    #[test]
    fn move_tasks_rolls_back_when_persist_fails() {
        let mut store = build_store("first\nsecond\n");
        let tmp_path = store.file_path.with_extension("tmp");
        let _ = std::fs::remove_file(&tmp_path);
        let _ = std::fs::remove_dir_all(&tmp_path);
        std::fs::create_dir(&tmp_path).expect("create blocking temp directory");
        let history_len = store.history.len();

        assert!(matches!(store.move_tasks(&[(0, 1)]), MoveOutcome::Error(_)));
        assert_eq!(
            store
                .tasks()
                .iter()
                .map(|task| task.raw.as_str())
                .collect::<Vec<_>>(),
            ["first", "second"]
        );
        assert_eq!(store.history.len(), history_len);
        assert_eq!(
            std::fs::read_to_string(&store.file_path).expect("read todo.txt"),
            "first\nsecond\n"
        );

        std::fs::remove_dir(&tmp_path).expect("remove blocking temp directory");
    }

    #[test]
    fn move_tasks_aborts_after_external_edit() {
        let mut store = build_store("first\nsecond\n");
        std::fs::write(&store.file_path, "external\nfirst\nsecond\n")
            .expect("write external change");

        assert!(matches!(
            store.move_tasks(&[(0, 1)]),
            MoveOutcome::Aborted(Reconcile::Reloaded)
        ));
        assert_eq!(
            store
                .tasks()
                .iter()
                .map(|task| task.raw.as_str())
                .collect::<Vec<_>>(),
            ["external", "first", "second"]
        );
    }

    #[test]
    fn append_and_prepend_and_replace() {
        let mut store = build_store("(A) 2026-05-01 do thing\n");
        store.append_at(0, "+work");
        assert!(store.tasks()[0].projects.iter().any(|p| p == "work"));
        store.prepend_at(0, "URGENT");
        // Prepend lands after the priority + creation date.
        assert!(store.tasks()[0].raw.starts_with("(A) 2026-05-01 URGENT"));
        store.edit_line(0, "completely new");
        assert_eq!(store.tasks()[0].raw, "completely new");
    }

    #[test]
    fn remove_term_removes_token_or_reports_missing() {
        let mut store = build_store("call mom +family @phone\n");
        assert!(matches!(
            store.remove_term_at(0, "+family"),
            EditOutcome::Saved { .. }
        ));
        assert!(!store.tasks()[0].projects.iter().any(|p| p == "family"));
        assert!(matches!(
            store.remove_term_at(0, "+nope"),
            EditOutcome::TermNotFound
        ));
    }

    #[test]
    fn toggle_project_adds_removes_and_rejects_invalid() {
        let mut store = build_store("a\n");
        assert!(matches!(
            store.toggle_project(0, "health"),
            TagOutcome::Added { .. }
        ));
        assert_eq!(store.tasks()[0].projects, vec!["health"]);
        assert!(matches!(
            store.toggle_project(0, "two words"),
            TagOutcome::InvalidName
        ));
        assert!(matches!(
            store.toggle_project(0, "health"),
            TagOutcome::Removed { .. }
        ));
        assert!(store.tasks()[0].projects.is_empty());
        assert_eq!(store.tasks()[0].raw, "a");
    }

    #[test]
    fn complete_many_marks_and_spawns() {
        let mut store = build_store("a\nPay rent due:2026-04-15 rec:+1m\nb\nWater plants rec:1w\n");
        store.set_today("2026-05-09".to_string());
        let out = store.complete_many(&[1, 3]);
        assert!(matches!(
            out,
            BulkCompleteOutcome::Done {
                completed: 2,
                spawned: 2
            }
        ));
        assert_eq!(store.tasks().len(), 6);
        assert!(store.tasks()[1].done);
        assert_eq!(store.tasks()[2].due.as_deref(), Some("2026-05-15"));
        assert_eq!(store.tasks()[3].raw, "b");
        assert!(store.tasks()[4].done);
        assert_eq!(store.tasks()[5].due.as_deref(), Some("2026-05-16"));
    }

    #[test]
    fn complete_many_skips_already_done() {
        let mut store = build_store("a\nx 2026-05-05 2026-05-01 b\nc\n");
        store.complete_many(&[0, 1, 2]);
        assert!(store.tasks()[0].done);
        assert_eq!(store.tasks()[1].done_date.as_deref(), Some("2026-05-05"));
        assert!(store.tasks()[2].done);
    }

    #[test]
    fn delete_many_removes_all() {
        let mut store = build_store("a\nb\nc\nd\n");
        assert!(matches!(
            store.delete_many(&[1, 3]),
            BulkDeleteOutcome::Done { deleted: 2 }
        ));
        assert_eq!(store.tasks().len(), 2);
        assert_eq!(store.tasks()[0].raw, "a");
        assert_eq!(store.tasks()[1].raw, "c");
    }

    fn raws(store: &Store) -> Vec<&str> {
        store.tasks().iter().map(|task| task.raw.as_str()).collect()
    }

    #[test]
    fn add_context_many_tags_and_leaves_already_tagged_alone() {
        let mut store = build_store("a @home\nb\nc @home\n");
        assert!(matches!(
            store.add_context_many(&[0, 1, 2], "home"),
            BulkTagOutcome::Done {
                changed: 1,
                unchanged: 2
            }
        ));
        assert_eq!(raws(&store), ["a @home", "b @home", "c @home"]);
        assert_eq!(
            std::fs::read_to_string(&store.file_path).expect("read todo.txt"),
            "a @home\nb @home\nc @home\n"
        );
    }

    #[test]
    fn add_project_many_is_one_undo_step() {
        let mut store = build_store("a\nb\nc\n");
        assert!(matches!(
            store.add_project_many(&[0, 2], "home"),
            BulkTagOutcome::Done {
                changed: 2,
                unchanged: 0
            }
        ));
        assert_eq!(raws(&store), ["a +home", "b", "c +home"]);
        assert!(matches!(store.undo(), crate::core::UndoOutcome::Undone));
        assert_eq!(raws(&store), ["a", "b", "c"]);
        assert_eq!(
            std::fs::read_to_string(&store.file_path).expect("read todo.txt"),
            "a\nb\nc\n"
        );
    }

    #[test]
    fn add_tag_many_trims_the_name() {
        let mut store = build_store("a\n");
        assert!(matches!(
            store.add_context_many(&[0], "  home  "),
            BulkTagOutcome::Done {
                changed: 1,
                unchanged: 0
            }
        ));
        assert_eq!(raws(&store), ["a @home"]);
    }

    #[test]
    fn add_tag_many_rejects_invalid_name_without_mutating() {
        let mut store = build_store("a\nb\n");
        let history_len = store.history.len();
        for bad in ["", "   ", "two words", "@at", "pl:us"] {
            assert!(matches!(
                store.add_context_many(&[0, 1], bad),
                BulkTagOutcome::InvalidName
            ));
            assert!(matches!(
                store.add_project_many(&[0], bad),
                BulkTagOutcome::InvalidName
            ));
        }
        assert_eq!(raws(&store), ["a", "b"]);
        assert_eq!(store.history.len(), history_len);
    }

    #[test]
    fn add_tag_many_ignores_out_of_range_and_duplicate_indices() {
        let mut store = build_store("a\nb\n");
        assert!(matches!(
            store.add_context_many(&[1, 1, 99], "home"),
            BulkTagOutcome::Done {
                changed: 1,
                unchanged: 0
            }
        ));
        assert_eq!(raws(&store), ["a", "b @home"]);
    }

    #[test]
    fn add_tag_many_all_duplicates_is_nothing_with_no_history() {
        let mut store = build_store("a @home\nb @home\n");
        let history_len = store.history.len();
        assert!(matches!(
            store.add_context_many(&[0, 1], "home"),
            BulkTagOutcome::Nothing
        ));
        assert_eq!(store.history.len(), history_len);
        assert_eq!(raws(&store), ["a @home", "b @home"]);
    }

    #[test]
    fn add_tag_many_aborts_after_external_edit() {
        let mut store = build_store("a\nb\n");
        std::fs::write(&store.file_path, "a\nb\nexternal\n").expect("write external change");
        assert!(matches!(
            store.add_context_many(&[0, 1], "home"),
            BulkTagOutcome::Aborted(Reconcile::Reloaded)
        ));
        assert_eq!(raws(&store), ["a", "b", "external"]);
    }
}
