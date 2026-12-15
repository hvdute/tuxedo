# Changelog

Notable changes to tuxedo, newest first. Versions follow the release tags
(`vYYYY.M.PATCH`); GitHub releases additionally auto-generate their notes from
the commits in each tag.

## [Unreleased] — 2026-12-09

Upstream integration build (not published): merges `webstonehq/tuxedo`
through PR #239 (2026-12-09) into the fork, then follows upstream to
`4f6ad86` (release 2026.12.1, PRs #240–#254). Upstream features below are
new to the fork; fork features from the entry below are carried over onto
the new upstream systems, with behaviour changes called out under Changed.

### Added (upstream, 2026.12.1 sync)

- **Link picker**: `Ctrl-O` on a task with several links opens a chooser
  instead of grabbing the first one.
- **Per-directory config**: `[dir."<path>"]` tables override `link.*`
  templates for todo files under that path.
- **Safer writes**: todo.txt writes are fsynced and guarded by an advisory
  lock, failed mutations roll back instead of leaving partial files, config
  saves preserve comments and unknown keys, and the phone-capture server
  validates and bounds its inputs.
- **Fixes**: natural-language date parsing no longer invents dates or eats
  words, CLI output/exit codes are accurate for partial failures, vdir sync
  no longer mass-deletes or drops remote rules, and config hot-reload keeps
  the pending own-save hash.

### Added (upstream)

- **Calendar view** (`C`): month grid of tasks by `due:` date with day
  navigation (`h`/`j`/`k`/`l`, `<`/`>`, `t` for today); `Enter` lists the
  selected day. The grid follows project/context/`fd` filters and the
  show-done/future/blocked toggles (not `/`-search), and My Day filtering
  carries into it.
- **Grouping and folds** (`fg` picker, `za` fold): group by priority, due
  date or `status:` independent of sort (`group_by` config), with
  collapsible groups. Subtask trees fold the same way.
- **Subtasks and dependencies**: `id:`/`p:` tags, `N` new subtask,
  blocked-task hiding (`B`, `show_blocked`), and optional
  `complete_parent_with_subtasks`.
- **Status board columns**: `status:` values with configurable board order
  (`statuses`, `default_status`, `done_status`), `fm` picker, `>`/`<` to
  cycle status, status markers, and `Sort::Status`.
- **Links**: `link.<key>` URL templates opened with `Ctrl-O`, plus the `#`
  GitHub-issue prompt (`github:123`). The system opener is used, not `gh`.
- **Due times, relative dates, date formats**: `due:YYYY-MM-DDTHH:MM`,
  `R` toggles relative rendering (`relative_dates`), and `date_format`
  controls display.
- **Redo and repeat**: `Ctrl-r` redoes, and `.` repeats the last change
  (tag edits, priority, complete, delete, reschedule) on the current task
  or a visual selection.
- **Richer filtering**: multi-value `fp`/`fc`/`fm` pickers (`space` pins
  more values, match-any), `fd` due-date filter, `search_mode`
  (fuzzy/substring), and a configurable sidebar order
  (`filter_order`, `filter_sections`).
- **Automation**: `hook.before_mutation` (veto) and `hook.after_mutation`
  plugin hooks, todo.txt-cli add-ons (`listaddons`, `tuxedo ACTION`),
  two-way CalDAV sync (`tuxedo sync-vdir`), and a background phone-capture
  server daemon (`tuxedo serve start|stop|status`).
- **Editor integrations**: `tuxedo edit N` on the CLI and whole-file
  editing from the palette, both via `$VISUAL`/`$EDITOR`.
- **Priority presets** (`priorities` ring for `p`), **count prefixes**
  (`12j`, `5G`), task-count toggle, chord hints in the status bar, mouse
  support, and a help overlay generated from the effective keybindings
  (scrollable on short terminals).
- **Real TOML config** for config/keybinds/themes, with
  `docs/config.example.toml` documenting every key.

### Added (fork, carried over)

- **Filter-entry history**: `/`, the picker `/`-filter box, and the command
  palette query remember what you committed (50 entries, newest first, saved
  to `$XDG_STATE_HOME/tuxedo/filter_history`). `↑`/`↓` cycle those entries
  inside the input — narrowed by the text already typed, and back to your own
  draft at the end. The filters sidebar gets its own **HISTORY** section
  (`filter_sections` name `history`), kept apart from the project/context/
  status/saved rows, with live match counts and click-to-apply.
- **`E` edits the current task in place**: opens `todo.txt` at the task's
  line in `$VISUAL`/`$EDITOR` (line jump for vim-family editors; editor
  strings like `code --wait` are split). Upstream's one-line temp-file
  editor stays available as `launch_editor` from the palette or a rebind.
- **Settings overlay scrolls** (`j`/`k`, paging, `g`/`G`) like the help
  overlay, so the fork's NOTES/VERSION sections plus upstream's DISPLAY
  rows no longer clip BEHAVIOR/KEYBINDINGS unreachable on short terminals.
- **Sidebar scrolls and is text-filterable**: a project/context list longer
  than the terminal no longer pushes the CONTEXTS section (and everything
  below it) off screen unreachable — `fp`/`fc`/`fm`/`ff` stepping keeps the
  previewed row visible, the wheel over the sidebar scrolls it, and clicks
  resolve through the offset. Pressing `/` inside those pickers types a
  case-insensitive substring filter that narrows the sidebar list in place
  (order unchanged; `filter_sections`/`filter_order` are untouched).
  The synthetic MY DAY sidebar section is removed — the `M` view and
  the header already report it, and `myday` is no longer a
  `filter_sections` name.
- **`@today` as its own sidebar section** (`filter_sections` name `myday`),
  shown while My Day is on or tasks are stamped for today, instead of an
  injected context row. The archive still ignores My Day membership.
- Carried over from the previous entry: My Day (`m`/`M`, auto-stamp new
  tasks, `start_in_my_day`), mark-failed (`X`), configurable note
  templates (`notes_subdir`/`note_template`, now on the TOML parser),
  `hide_unknown_keys` with detail-pane METADATA, `created` sort, and
  local-build version suffixes (`--version` shows the commit).

### Changed

- **Archive filtering is per-view now** (upstream design replaces the
  fork's shared filter): the archive keeps its own filter, swapped on
  view switch; saved filters are list-only there. The fork's
  `{visible}/{total} archived` status and “no archived tasks match”
  empty state are kept.
- **Visual bulk tags toggle** (upstream): `c`/`+` remove the tag when
  every selected task already has it, otherwise add it to the missing
  ones, and stay in Visual mode. This replaces the fork's add-only bulk
  add. `p`/`r`/`#` are bulk too, all one undo step.
- **Notes keep the fork's two keys**: `o` opens an existing note only
  (flashing “no note; press O to create”), `O` creates (rendering the
  template) and opens. Upstream's single create-or-open `o` was not
  adopted.
- **`m` is plain-My-Day, `fm` is the status picker**: upstream's plain-`m`
  status prompt moved to the palette/rebinds so the fork's My Day key
  keeps working.
- **Sort cycle** is now priority → due → created → status → file.
- **Config saves preserve the file**: existing TOML keeps its comments,
  order and unknown keys; legacy files migrate to TOML on save. String
  values are quoted; the legacy reader still loads pre-TOML files.
- Mark-failed now runs the `before_mutation` hook and `updated:` stamping
  like other completions, and new tasks are stamped for My Day *before*
  the create hook sees the line.
- **My Day is a single token**: `m`, new tasks, and `tuxedo add` now stamp
  only `myday:<today>`; the mirror `@today` context is no longer written
  (it never granted membership — the `myday:` value is the source of
  truth). Untouched legacy lines keep their `@today`; re-adding or removing
  a task strips it. The MY DAY sidebar row now toggles the My Day filter
  instead of filtering on a literal `@today` context. Since the row no
  longer shows any token for membership, tasks on today's list carry a
  `☀` gutter marker in the list (themeable via `list.my_day_marker`),
  visible under any filter except the My Day view itself.

### Fixed

- Upstream: undo after archive keeps `done.txt` in sync; priority is kept
  as `pri:` across completion and refused on done tasks; unprioritized
  tasks sort after `(Z)`; recurring thresholds advance on respawn;
  calendar `w`/`W` week stepping; inbox lock file cleanup; clean exit
  with no TTY; CJK wrapping in the detail pane; flaky Linux CI lock/hook
  tests.
- Fork: copying a task body no longer eats URLs (`https://…` is body
  text, not a `https:` tag); saving a config through a dangling symlink
  creates the target's parent directory; the mark-failed prompt's status
  hint no longer falls through to the normal-mode hint.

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
