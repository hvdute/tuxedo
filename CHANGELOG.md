# Changelog

Notable changes to tuxedo, newest first. Versions follow the release tags
(`vYYYY.M.PATCH`); GitHub releases additionally auto-generate their notes from
the commits in each tag.

## [2026.8.1-dev] — 2026-11-16

Local development build (not published). Everything below is in `main`.

### Added

- **Mark failed with a reason.** `X` prompts for an optional failure note,
  then writes `@failed` plus a quoted `fail:"…"` token and completes the task
  in one undoable step. Enter on an empty prompt still marks it failed; on an
  already-completed task `X` only adds the annotation. Because the tag is
  written on completion, `@failed` is counted done-inclusive and the `failed`
  context filter reveals completed failures even with show-done off.
  Rebindable as `complete_failed` (`mark_failed` / `fail` are aliases).
- **New tasks join My Day.** The `n` prompt, its natural-language rewrite and
  `tuxedo add` stamp `@today` plus `myday:<today>` on the line they create, the
  same pair `m` writes, so a task created today shows up under `M` without a
  second keypress. A line typed with an explicit `myday:` keeps that date. Add
  and stamp are one undo step.
- **Bulk add context / project.** In visual mode, `c` and `+` apply one
  `@context` / `+project` to every selected task (add-if-missing, never
  removes) as a single undoable step. Tasks that already carry the tag are
  counted in the flash, e.g. `@home ×3 (1 already tagged)`.
- **The archive view honours the active filter.** `/`, `fp`, `fc`, `ff` and
  `fs` now narrow `done.txt` the same way they narrow the list instead of
  flashing "read-only in archive", and `Esc` unwinds them before leaving the
  view. One filter is shared between the views, so switching with `a` / `l`
  keeps it. Rows stay in completion-date order (`S` reports that instead of
  cycling) and the status bar shows `{visible}/{total} archived` while a
  filter is narrowing the view. The filter sidebar counts and the `fp` / `fc`
  pickers read `done.txt` in archive view, and the archive no longer claims a
  `MY DAY` chip or eats an `Esc` clearing a My Day filter it ignores.
- **My Day.** `m` toggles the current task in or out of today's list by
  stamping `@today` and `myday:YYYY-MM-DD`; `M` filters the list to the tasks
  stamped for today. Membership is the `myday:` value, so a task carried over
  from an earlier day is not silently still on the list. Toggling twice
  restores the line byte-for-byte.
- **`@today` selected in the sidebar** while the My Day view is on, including
  when no task currently carries the context, instead of a separate status-bar
  banner. `Esc` now unwinds the view like any other filter.
- **`start_in_my_day = true`** opens the TUI with the My Day view filtered on.
- **Custom `key:value` tags in the detail pane**, listed in appearance order
  above `RAW` behind a rule. `due:` and quoted `note:` keep their own rows.
- **`created` sort**, newest first with undated tasks last. `S` now cycles
  priority → due → created → file; `sort = created` in config.
- **Configurable task notes.** `notes_subdir` chooses where generated notes
  are created (default `projects/tuxedo-tasks`), and `note_template` points
  at a Markdown file rendered with `{{var}}` substitution when `O` creates
  a note — placeholders cover title/slug, priority/dates, projects and
  contexts, `raw`, note path, URL/ClickUp keys, and a composite
  `{{metadata_lines}}` matching the built-in template, which stays the
  fallback when unset. A missing/unreadable template or unknown
  placeholder aborts creation before the task line is touched. Note
  settings now hot-reload with the rest of `config.toml` (they previously
  required a restart), and the settings overlay shows the resolved
  `notes_dir` / `notes_subdir` / `note_template`.
- **`hide_unknown_keys`**, on by default: rows drop tag-shaped `key:value`
  tokens that aren't tuxedo extensions (`due`, `rec`, `t`, `note`) — including
  `myday:`, which the `@today` context already conveys. `hide_unknown_keys =
  false` renders every token. Hiding is display-only: bytes, serialization,
  search matching, the detail pane and `RAW` are untouched.

### Changed

- Stamping a task that already carries an older `myday:` **overwrites the
  value in place** instead of adding a second token, since `find_kv` is
  first-wins and duplicates would be ambiguous.
- Only tag-shaped tokens are hide candidates: `09:30`, `C:/logs/app.txt` and
  URLs are never mistaken for tags.
- Help overlay grew by two rows (29 → 31) for the new keys; the settings
  overlay reports `hide unknown tags` and `start in my day`.

### Fixed

- **Long failure reasons wrap in the mark-failed prompt.** The prompt grows
  with the wrapped reason and scrolls to keep the cursor visible, instead of
  clipping the tail at the dialog's right edge.
- **Symlinked files are written through, not replaced.** `todo.txt`,
  `done.txt` and `config.toml` deployed from a dotfiles repo or notes vault
  now keep their symlink: the writer resolves the link and does its atomic
  tmp-then-rename at the real target. Previously a `rename` swapped the link
  for a regular file and silently detached the source of truth.
- Three `unnecessary_to_owned` clippy failures in test assertions, which the
  current nightly flags and `-D warnings` turns fatal.
- **Config hot-reload now notices edits to a symlinked `config.toml`.** Load
  and save already followed/resolved the link, but the watcher only watched
  the link's directory, so edits landing on the target (the dotfiles case)
  never fired a reload on macOS. It now also watches the resolved target's
  directory.
