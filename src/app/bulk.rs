use super::App;
use super::types::Mode;
use crate::core::{BulkCompleteOutcome, BulkDeleteOutcome, BulkTagOutcome, TagKind};

impl App {
    /// Bulk-complete every task in the selection that isn't already done.
    /// Clears the selection and exits Visual mode on success. Recurring tasks
    /// also spawn their next instance (handled by the store).
    pub fn complete_selected(&mut self) {
        if self.selection.is_empty() {
            return;
        }
        let indices: Vec<usize> = self.selection.iter().collect();
        match self.store.complete_many(&indices) {
            BulkCompleteOutcome::Done { completed, spawned } => {
                self.selection.clear();
                self.mode = Mode::Normal;
                self.flash(if spawned > 0 {
                    format!("completed {completed} (+{spawned} recurring)")
                } else {
                    format!("completed {completed}")
                });
                self.recompute_visible();
                self.clamp_cursor();
            }
            BulkCompleteOutcome::NothingToComplete => {
                self.flash("nothing to complete");
                self.selection.clear();
                self.mode = Mode::Normal;
            }
            BulkCompleteOutcome::Aborted(r) => self.handle_reconcile_abort(r),
            BulkCompleteOutcome::Error(e) => self.flash(format!("complete failed: {e}")),
        }
    }

    /// Bulk-delete every task in the selection.
    pub fn delete_selected(&mut self) {
        if self.selection.is_empty() {
            return;
        }
        let indices: Vec<usize> = self.selection.iter().collect();
        match self.store.delete_many(&indices) {
            BulkDeleteOutcome::Done { deleted } => {
                self.selection.clear();
                self.mode = Mode::Normal;
                self.flash(format!("deleted {deleted}"));
                self.recompute_visible();
                self.clamp_cursor();
            }
            BulkDeleteOutcome::Nothing => {
                self.selection.clear();
                self.mode = Mode::Normal;
            }
            BulkDeleteOutcome::Aborted(r) => self.handle_reconcile_abort(r),
            BulkDeleteOutcome::Error(e) => self.flash(format!("write failed: {e}")),
        }
    }

    /// Bulk-add one `@context` to every selected task. Add-if-missing only:
    /// tasks that already carry the context are left untouched and reported as
    /// already tagged. The whole batch is one undo step.
    pub fn add_context_to_selected(&mut self, name: &str) {
        self.add_tag_to_selected(name, TagKind::Context);
    }

    /// Bulk-add one `+project` to every selected task. See
    /// [`App::add_context_to_selected`].
    pub fn add_project_to_selected(&mut self, name: &str) {
        self.add_tag_to_selected(name, TagKind::Project);
    }

    fn add_tag_to_selected(&mut self, name: &str, kind: TagKind) {
        if self.selection.is_empty() {
            return;
        }
        let indices: Vec<usize> = self.selection.iter().collect();
        let outcome = match kind {
            TagKind::Project => self.store.add_project_many(&indices, name),
            TagKind::Context => self.store.add_context_many(&indices, name),
        };
        let sigil = kind.sigil();
        let label = kind.label();
        match outcome {
            BulkTagOutcome::Done { changed, unchanged } => {
                let name = name.trim();
                self.selection.clear();
                self.mode = Mode::Normal;
                self.flash(if unchanged > 0 {
                    format!("{sigil}{name} ×{changed} ({unchanged} already tagged)")
                } else {
                    format!("{sigil}{name} ×{changed}")
                });
                self.recompute_visible();
                self.clamp_cursor();
            }
            BulkTagOutcome::Nothing => {
                self.selection.clear();
                self.mode = Mode::Normal;
                self.flash("nothing to tag");
                self.recompute_visible();
                self.clamp_cursor();
            }
            // Keep the selection so the user can retype without reselecting.
            BulkTagOutcome::InvalidName => self.flash(format!("invalid {label} name")),
            BulkTagOutcome::Aborted(r) => self.handle_reconcile_abort(r),
            BulkTagOutcome::Error(e) => self.flash(format!("write failed: {e}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::test_support::build_app;

    #[test]
    fn complete_selected_clears_selection_and_flashes() {
        let mut app = build_app("a\nb\nc\n");
        app.selection.toggle(0);
        app.selection.toggle(2);
        app.mode = Mode::Visual;
        app.complete_selected();
        assert!(app.tasks()[0].done);
        assert!(!app.tasks()[1].done);
        assert!(app.tasks()[2].done);
        assert!(app.selection.is_empty());
        assert_eq!(app.mode, Mode::Normal);
        assert_eq!(app.flash_active(), Some("completed 2"));
    }

    #[test]
    fn complete_selected_reports_recurring_spawns() {
        let mut app = build_app("a\nPay rent due:2026-04-15 rec:+1m\nb\nWater plants rec:1w\n");
        app.refresh_today("2026-05-09".into());
        app.selection.toggle(1);
        app.selection.toggle(3);
        app.mode = Mode::Visual;
        app.complete_selected();
        assert_eq!(app.tasks().len(), 6);
        assert_eq!(app.flash_active(), Some("completed 2 (+2 recurring)"));
    }

    #[test]
    fn delete_selected_removes_all_in_selection() {
        let mut app = build_app("a\nb\nc\nd\n");
        app.selection.toggle(1);
        app.selection.toggle(3);
        app.mode = Mode::Visual;
        app.delete_selected();
        assert_eq!(app.tasks().len(), 2);
        assert_eq!(app.tasks()[0].raw, "a");
        assert_eq!(app.tasks()[1].raw, "c");
        assert!(app.selection.is_empty());
        assert_eq!(app.mode, Mode::Normal);
    }

    fn raws(app: &App) -> Vec<&str> {
        app.tasks().iter().map(|task| task.raw.as_str()).collect()
    }

    #[test]
    fn add_context_to_selected_flashes_and_exits_visual() {
        let mut app = build_app("a\nb\nc\n");
        app.selection.toggle(0);
        app.selection.toggle(2);
        app.mode = Mode::Visual;
        app.add_context_to_selected("home");
        assert_eq!(raws(&app), ["a @home", "b", "c @home"]);
        assert!(app.selection.is_empty());
        assert_eq!(app.mode, Mode::Normal);
        assert_eq!(app.flash_active(), Some("@home ×2"));
    }

    #[test]
    fn add_project_to_selected_reports_already_tagged() {
        let mut app = build_app("a +home\nb\nc\n");
        app.selection.toggle(0);
        app.selection.toggle(1);
        app.mode = Mode::Visual;
        app.add_project_to_selected("home");
        assert_eq!(raws(&app), ["a +home", "b +home", "c"]);
        assert!(app.selection.is_empty());
        assert_eq!(app.mode, Mode::Normal);
        assert_eq!(app.flash_active(), Some("+home ×1 (1 already tagged)"));
    }

    #[test]
    fn one_undo_reverts_the_whole_bulk_tag() {
        let mut app = build_app("a\nb\nc\n");
        app.selection.toggle(0);
        app.selection.toggle(1);
        app.selection.toggle(2);
        app.mode = Mode::Visual;
        app.add_context_to_selected("home");
        assert_eq!(raws(&app), ["a @home", "b @home", "c @home"]);
        app.undo();
        assert_eq!(raws(&app), ["a", "b", "c"]);
    }

    #[test]
    fn bulk_tag_works_under_a_project_filter() {
        let mut app = build_app("a +work\nb +work\nc +home\n");
        app.set_project_filter(Some("work".into()));
        app.selection.toggle(0);
        app.selection.toggle(1);
        app.mode = Mode::Visual;
        app.add_context_to_selected("office");
        assert_eq!(
            raws(&app),
            ["a +work @office", "b +work @office", "c +home"]
        );
        assert_eq!(app.visible_indices().len(), 2);
        assert!(app.selection.is_empty());
        assert_eq!(app.flash_active(), Some("@office ×2"));
    }

    #[test]
    fn bulk_tag_invalid_name_keeps_the_selection() {
        let mut app = build_app("a\nb\n");
        app.selection.toggle(0);
        app.mode = Mode::Visual;
        app.add_context_to_selected("two words");
        assert_eq!(app.flash_active(), Some("invalid context name"));
        assert_eq!(app.selection.len(), 1);
        assert_eq!(raws(&app), ["a", "b"]);

        app.add_project_to_selected("pl:us");
        assert_eq!(app.flash_active(), Some("invalid project name"));
        assert_eq!(app.selection.len(), 1);
    }
}
