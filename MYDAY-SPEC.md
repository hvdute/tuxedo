# MYDAY-SPEC — normative My Day behaviour of this fork

Source: `main` @ `5924eaa`. Every rule cites `file:line` at that commit; rules
that exist **only** in code and are absent from `README.md` are marked
**[code-only]**. §4.7 is a fork extension added after `5924eaa` (`feat: put new
tasks in My Day automatically`); its citations are at that commit. `today` = cached ISO date string. Baseline prefs are the
defaults: `show_done=false`, `show_future=false`, `sort=priority`,
`hide_unknown_keys=true` (`src/app/prefs.rs:66-76`).

> **Addendum (myday-only simplification):** `set_my_day`/`seed_my_day` no
> longer stamp the `@today` mirror context — `myday:<today>` is the sole
> marker written (`src/core/mutations.rs`). `set_my_day` strips a legacy
> `@today` on rewrite; `clear_my_day` still removes both. §4 and the §7
> vectors describe the pre-simplification pair shape: read `@today myday:X`
> in expected outputs for SET/ADD operations as `myday:X`. Membership,
> daily reset (value compared to today), and stale-stamp retention are
> unchanged.

## 1. DATA MODEL

### 1.1 Parse order (`src/todo.rs:66-119`)

1. `let line = raw.trim();` — leading/trailing whitespace and a trailing `\r`
   are dropped; the stored `raw` is the trimmed string (`:67`, `:106`). **[code-only]**
2. Done prefix: `x` + space/tab, then an optional ISO date → `done_date`
   (`:75-82`, `:122-130`).
3. Priority: `(` + ASCII uppercase + `)` + space/tab (`:84-88`, `:152-163`);
   `(a)`, `(AB)`, `(A)x` do not parse.
4. Creation date: ISO date after that prefix (`:90-94`).
5. The rest is tokenised by `split_whitespace`, so any run of spaces/tabs is one
   separator (`:96-102`).

An ISO date must be a real calendar date, so `9999-99-99` is not a date and stays
body text (`src/todo.rs:137-150`, test `rejects_invalid_calendar_dates`
`:844-851`).

### 1.2 Tag fields

| field | finder | citation | validation |
| --- | --- | --- | --- |
| `due` | `find_kv(rest,"due")` | `src/todo.rs:98`, `:209-223` | non-empty; **not** date-validated |
| `rec` | `find_kv(rest,"rec")` | `:99` | round-trip (`:50-53`); validated by `parse_rec_spec` |
| `t` | `find_kv(rest,"t")` | `:100` | round-trip (`:54-57`) |
| `myday` | `find_kv(rest,"myday")` | `:101` | **none**, stored verbatim (`:58-62`) |
| `note:"…"` | `find_quoted_kv` | `:102`, `:225-245` | quoted, spaces allowed, split on `". "` (`:244`) **[code-only]** |
| `fail:"…"` | `set_quoted_kv` | `:586-629` | `"`→`'`, `\n\r\t`→space (`:596-601`) |

`find_kv` (`:209-223`) requires: token contains `:`, key valid (ASCII alpha first,
then alnum/`_`/`-`, `:267-276`), value non-empty, value not starting with `"`, and
`k == "myday"` **byte-exact** (case-sensitive, unlike display metadata at
`:201`). **First hit wins.** Rows hide `myday:` — `KNOWN_KEYS =
&["due","rec","t","note"]` (`:183`) plus `hide_unknown_keys` (README 748-759);
display only, the file is untouched.

### 1.3 Where `myday:` may appear, and what it may contain

- Any whitespace-delimited body token, first token included (`find_kv` scans all
  of `rest`, `:210`). Position never affects membership but does affect mutation
  bytes (§4.1).
- Not recognised: `MyDay:…`, `mydays:…`, `myday:` (empty), `myday:"…"`,
  `Taskmyday:…`.
- No value validation: `myday:soon` → `Some("soon")` (test
  `myday_tag_parsed_and_round_trips` `:1018-1025`); `myday:2026-13-01` likewise.
  Only equality with `today` matters (§2.1).
- Duplicates are legal; first non-empty non-quoted token wins.

### 1.4 Completion and archive

`mark_done` writes `x {today} {created} {body}` (`src/todo.rs:409-420`) with
`body = body_after_priority(raw)` (`:738-753`), stripping only `x `+done date,
priority and creation date — so `@today` and `myday:` survive verbatim.
**[code-only]** (README 587-591 shows a plain example). `archive_completed` moves
each done `raw` line into `done.txt` unmodified (`src/core/archive.rs:176-214`);
the archive view applies `passes_user_filter` only (`src/app/visibility.rs:82-90`,
test `archive_ignores_the_my_day_view_filter` `:328-338`), so `myday:` there is
inert metadata.

## 2. SELECTION

### 2.1 Exact predicate (`src/core/filter.rs:174-201`), verbatim

```rust
    if t.done && !show_done {
        // `@failed` is written as part of completing a task, so skipping done
        // rows would make a `@failed` filter a guaranteed dead end. Let the
        // explicitly filtered failures through.
        let failed_filter = filter.context.as_deref() == Some(super::FAILED_CONTEXT);
        if !(failed_filter && is_failed(t)) {
            return false;
        }
    }
    if !show_future && is_future_threshold(t, today) {
        return false;
    }
    // My Day membership is the `myday:` value matching today, not the
    // `@today` context: a stale `@today` left by another tool must not pull a
    // task into today's list.
    if filter.my_day && t.myday.as_deref() != Some(today) {
        return false;
    }
    passes_user_filter(t, filter, needle)
```

For the widget (My Day on, no project/context/search filter, defaults):
`member(t) = !t.done && !isFutureThreshold(t, today) && t.myday == Some(today)`.
`@today` is never consulted (`:194-199`, test
`my_day_filter_matches_only_todays_stamp` `:535-556`);
`FAILED_CONTEXT = "failed"` (`src/core/mod.rs:32`).

### 2.2 Threshold

`is_future_threshold` (`src/core/filter.rs:207-218`): `t:` must parse
(`src/threshold.rs:48-89`) and resolve (`:95-108`; relative offsets anchor on
`due:` else `created_date`, no anchor ⇒ ignored) to a date **strictly after**
`today`; malformed values stay visible (`src/core/filter.rs:208-216`).

### 2.3 What "today" means

- Startup: `chrono::Local::now().format("%Y-%m-%d")` (`src/main.rs:74`; CLI
  `src/cmd/mod.rs:94`). Local clock, local timezone; **no config, no `TZ`
  handling anywhere** in `src/`. Nothing can override it.
- Midnight: the run loop re-reads the clock each iteration and calls
  `refresh_today` (`src/main.rs:189-191` → `src/app/mod.rs:584-591` →
  `src/core/mod.rs:129-136`), recomputing the visible cache iff the string
  changed. Poll interval is 250 ms (`src/main.rs:24`, `:318-329`); there is no
  timer, so rollover lands within ~250 ms of local midnight.
- Effect: a task stamped for the old day leaves My Day, one stamped for the new
  day enters it; threshold-hidden tasks also re-reveal
  (`src/app/visibility.rs:270-277`).
- `start_in_my_day` (`src/config.rs:59-62`, README 514-520) does **not** change
  "today" — it seeds `Filter::my_day` at startup only
  (`src/app/mod.rs:203-213`, `src/app/prefs.rs:47-48`), session-only.

### 2.4 Done tasks and `@failed`

The done gate runs **before** the My Day gate (`src/core/filter.rs:179-199`), so a
completed row stamped `myday:<today>` is *not* in My Day while `show_done=false`,
even with `M` on. The `@failed` escape fires only when the user picked the
`@failed` context explicitly, and the `my_day` gate still applies. Sidebar count
uses the same shape: `!t.done && t.myday == Some(today)` (`src/ui/filters.rs:39-43`).

## 3. ORDERING

My Day is a filter, not a sort; membership never reorders rows
(`src/app/visibility.rs:39-80`). `sort_by_prefs` (`src/core/filter.rs:80-87`) with
`Sort::Priority` by default (`src/app/prefs.rs:66`). Chain, verbatim
(`src/core/filter.rs:220-234`):

```rust
        let pa = ta.priority.unwrap_or('Z');
        let pb = tb.priority.unwrap_or('Z');
        pa.cmp(&pb).then_with(|| {
            ta.due
                .as_deref()
                .unwrap_or("z")
                .cmp(tb.due.as_deref().unwrap_or("z"))
        })
```

`Priority` = priority asc ("none" = `'Z'`), then `due` asc ("none" = `"z"`), plain
lexicographic compare (`:221-234`). `Due` = `due` asc, missing last (`:237-245`);
`Created` = newest first, undated last (`:251-261`); `File` = file order (`:85`).
**Stability is the last tie-breaker**: `slice::sort_by` is stable, so full ties
keep file order (`:81-84`, comment `:247-250`). Config `sort =
priority|due|created|file` (`src/config.rs:161`, `:222`).

## 4. MUTATIONS

Each edit runs on a clone, commits only if the bytes changed, then persists by
rewriting the whole file (§7.13). All reconcile first (§5.2).

### 4.1 `set_my_day(today)` — `src/core/mutations.rs:441-472`

1. `add_context("today")` (`src/todo.rs:477-479` → `:670-685`): no-op if `today`
   is already a context, else `raw.trim_end() + " @today"` — appended at the end.
2. `set_kv("myday", today)` (`src/todo.rs:547-579`), four cases on `kv_value` =
   first token with key exactly `myday`, non-empty, not starting with `"`
   (`:653-658`):
   - **absent** → `raw.trim_end() + " myday:<today>"`; appends and **does not**
     collapse existing whitespace (test `set_kv_appends_when_absent_and_is_idempotent`
     `:1036-1041`);
   - **equal and exactly one such token** → `Ok(false)`, no write (same test
     `:1040`);
   - **present** → rebuild from `raw.split_whitespace()`: first `myday:` token
     becomes `myday:<today>` in place, later `myday:` tokens dropped, whitespace
     collapsed, then `trim()` (`:564-578`).

So an old stamp keeps its position and `@today` lands at the end (test
`set_my_day_overrides_a_previous_day` `src/core/mutations.rs:849-858`).
Already-correct line → byte-identical, no write (`:861-867`); plain single-spaced
line → `m`+`m` restores the original bytes (test `src/main.rs:2163-2181`,
README 501-506). A hand-written `@today` is not protected — it is
indistinguishable from a stamp (§4.2).

### 4.2 `clear_my_day` — `src/core/mutations.rs:476-507`

1. `remove_kv("myday")` (`src/todo.rs:633-649`): if `kv_value` is `None` it
   returns without touching the line; else drop every token starting with
   `myday:` and `join(" ")`.
2. `remove_context("today")` (`:483-499`): if absent, no-op; else drop every token
   equal to `@today` and `join(" ")`.

Off-toggle removes **all** `myday:` and **all** `@today` tokens wherever they sit
and collapses whitespace, so byte-identical round-trip holds only for
single-spaced lines without pre-existing duplicates.

### 4.3 `toggle_complete` — `src/core/mutations.rs:40-84`

Direction from `t.done`: not done → `mark_done(&self.today)`, done →
`unmark_done()` (`:61-65`). `mark_done` (`src/todo.rs:409-420`):

```
created = created_date ?? today
new_raw = format!("x {today} {created} {body}")   // body = body_after_priority(raw)
```

Priority is **stripped** (part of the prefix, `:738-753`). Missing creation date →
`today` written twice (`x 2026-05-06 2026-05-06 …`). Malformed creation date
(`9999-99-99`) → `created_date = None` and the token is not a prefix, so it stays
in the body: `x 2026-05-06 2026-05-06 9999-99-99 not a date`. Already done →
early return, no write (`:410-412`).

### 4.4 Recurrence (spawn on completion)

Forms `rec:[+]N{d,b,w,m,y}` — days, business days (Mon-Fri), weeks, months, years;
`+` = strict (`src/recurrence.rs:1-18`, README 579-586). Rejected: empty, `0d`,
`-1d`, `1z`, `1.5d`, digits-only, lone `+` (`:44-77`). Spawn
(`src/core/mutations.rs:157-178`, builder `:784-827`):

- anchor = pre-completion `due:` if it parses, else `today` (strict); always
  `today` (non-strict) — `:792-797`;
- `advance` clamps month-end (`2026-01-31 +1m = 2026-02-28`, `src/recurrence.rs:94`),
  skips Sat/Sun and rolls a weekend start forward (`:100-113`); overflow ⇒ no
  spawn, completion still lands (`src/core/mutations.rs:164`);
- line = `[(P) ]{today} ` + all body tokens of the pre-completion line, first
  `due:` replaced, later `due:` duplicates dropped, one appended if absent
  (`:803-820`);
- inserted at `abs + 1` (`:175-176`); completion + spawn are one history entry and
  one persist, no intermediate write (`:60-75`, `:137-146`; README 599-601);
- duplicate guard: no spawn if another **live** row has the same
  `recurrence_identity` = body minus every `due:` token, whitespace normalised
  (`:770-776`, `:167-173`).

Inherited: everything `body_after_priority` keeps — `@today`, `myday:`, `note:`,
and `fail:` if already present. `complete_failed` builds the successor from the
**pre-tag** raw, so `@failed`/`fail:` are deliberately not inherited
(`src/core/mutations.rs:100-108`, test `complete_failed_successor_drops_the_failure_tags`
`:996-1012`) while `myday:`/`@today` are. **[code-only]**

### 4.5 `X` (fail) — the fork extension

`complete_failed` (`src/core/mutations.rs:91-152`): append `@failed`, then
`fail:"<reason>"` if non-blank after trim, then complete unless already done; one
undo step. `@failed` counts done-inclusive so the sidebar and `fc` survive
completion (`src/core/mod.rs:28-32`, `src/core/filter.rs:269-289`; README 415-424).
Repeating `X` with the same reason on an annotated row changes nothing and records
no undo entry (`src/core/mutations.rs:131-135`, test `complete_failed_is_idempotent_on_an_annotated_done_task`
`:1015-1023`).

### 4.6 Idempotency

| op | second application |
| --- | --- |
| `set_my_day(T)` on a line already stamped `T` | no change, no write (`src/core/mutations.rs:861-867`) |
| `set_my_day(T)` with a bare `myday:` present | **not** idempotent: run 1 appends a second token, run 2 collapses (§7.2) |
| `clear_my_day` twice | no change, no write (`src/core/mutations.rs:870-877`) |
| `clear_my_day` with only `myday:` and no `@today` | no change; the dead token stays (§7.3) |
| `toggle_complete` twice | toggles off; priority not restored (`src/todo.rs:425-443`) — not a round trip |
| `mark_done` on a done line | early return, no write (`src/todo.rs:410-412`) |

### 4.7 `add` — new tasks join My Day (fork extension)

`Store::add_with` (`src/core/mutations.rs:276-311`) seeds every newly parsed task
through `seed_my_day` (`:313-330`) **before** the history snapshot and the insert,
so add and stamp share one undo entry and one persist (vector 35). Applies to the
`n` prompt, its natural-language rewrite (`add_finalized`) and `tuxedo add`
(`add_line`):

- `myday` absent → the §4.1 shape, `@today` appended then `myday:<today>`:
  `Buy milk` → `2026-05-06 Buy milk @today myday:2026-05-06`.
- `myday == today`, typed explicitly → `@today` is appended if missing; the stamp
  keeps its position and duplicate `myday:` tokens are **not** collapsed.
- any other `myday` value (an older or future day) → the line is stored exactly as
  typed; no `@today` is added, because the mirror means "today's list".
- a `today` that is not a valid ISO date (tests only) → no stamp at all.
- `drain_inbox` bypasses `add_with` and stamps nothing (§7.16).

The creation-date prefix still comes from `inbox::finalize_line`
(`src/inbox.rs:101-126`), so an explicit creation date is kept.

## 5. CONCURRENCY

### 5.1 `reconcile()` — `src/core/external.rs:16-35`

Reads the whole todo file, compares `on_disk == self.last_disk` as **bytes** (not
mtime):

| case | result | effect |
| --- | --- | --- |
| equal | `Unchanged` | proceed |
| differ | `Reloaded` | `tasks = parse_file(on_disk)`, `last_disk = on_disk`, `history.clear()` (undo lost); caller aborts |
| `NotFound` | as above, empty body | in-memory tasks become empty |
| other I/O error | `ReadError` | memory preserved; caller aborts |

`last_disk` is refreshed by every successful `persist`
(`src/core/archive.rs:286-295`). `reconcile` does **not** drain the inbox
(`src/core/external.rs:11-19`).

### 5.2 Which mutations abort

Every store mutation begins with `match self.reconcile() { Unchanged => {},
other => return <Outcome>::Aborted(other) }` — **all of them**:
`toggle_complete` (`src/core/mutations.rs:41-44`), `complete_failed` (`:92-95`),
priorities (`:181-184`, `:200-203`), `move_tasks` (`:218-221`), `delete`
(`:248-251`), add (`:281-284`), `edit_line`/`append_at`/`prepend_at`/
`remove_term_at` (`:315-318`, `:331-334`, `:349-352`, `:374-377`), tag/rename
(`:411-414`, `:510-513`, `:546-549`, `:583-586`), `set_my_day` (`:442-445`),
`clear_my_day` (`:477-480`), bulk (`:624-627`, `:674-677`, `:718-721`),
`archive_completed`/`unarchive` (`src/core/archive.rs:177-180`, `:219-222`),
`undo` (`src/core/history.rs:44-47`). `drain_inbox` is the only writer that does
not reconcile (§5.3).

Callers see `Reconcile` in the outcome (`src/core/outcome.rs:39-45`). TUI:
`Reloaded` → clear selection, recompute, flash `"file changed on disk — reloaded"`
(`src/app/mod.rs:612-632`), keystroke consumed (`src/main.rs:337-342`);
`ReadError` → `"read failed"`.

### 5.3 Locking

`inbox::acquire_lock` holds an exclusive `std::fs::File::lock` (`flock`) on the
sibling `inbox.txt.tuxedo-lock` (`src/inbox.rs:19`, `:50-69`). Scope is
`inbox.txt` + its `staging` sibling only; the drain holds it across
rename → read → todo write → cleanup — the guard is bound at
`src/core/external.rs:62-66` and lives until `drain_inbox` returns. **`todo.txt`
itself is never locked**: `persist` is `write_atomic` (write `todo.tmp`, then
`rename`; `src/core/archive.rs:286-295`, `src/todo.rs:292-311`). The
reconcile-then-rename window is not a compare-and-swap; last writer wins. Advisory,
same-host, sibling-path. The TUI also reconciles before **every** keystroke and
drains the inbox there (`src/app/mod.rs:680-690`), so the per-mutator abort rarely
fires in the TUI — the reload consumes the key instead.

## 6. GOLDEN VECTORS

`input` is one line as stored in the file (before parsing). `expectedOutput` is the
line after the op; `\n` separates two lines when the op spawns a successor.
`isMember` is §2.1 under default prefs, evaluated on the first output line (a
differing sibling is called out inline). `NONE` writes nothing but still reports
membership.

Vectors 01–34 were first derived by hand from the cited code, then **executed**
against `5924eaa` through a throwaway harness that drove
`Store::set_my_day`/`clear_my_day`/`toggle_complete` and
`filter::list_predicate`. 33 matched as written; vector 09 was wrong by hand and
is corrected here (a set always appends `@today`, §4.1). Vector 35 was added with
§4.7 and is covered by `add_line_joins_todays_my_day`
(`src/core/mutations.rs:1127`).

```kotlin
enum class Op { NONE, SET_MY_DAY, CLEAR_MY_DAY, TOGGLE_COMPLETE, ADD }
data class MyDayCase(val input: String, val today: String, val op: Op,
                     val expectedOutput: String, val isMember: Boolean)

val myDayVectors = listOf(
    MyDayCase("Buy milk", "2026-05-06", Op.NONE, "Buy milk", false), // 01 plain task, untouched
    MyDayCase("(A) 2026-04-28 Call dentist +health @phone due:2026-05-08", "2026-05-06", Op.NONE, "(A) 2026-04-28 Call dentist +health @phone due:2026-05-08", false), // 02 priority + due
    MyDayCase("Water plants myday:2026-05-05 @today", "2026-05-06", Op.NONE, "Water plants myday:2026-05-05 @today", false), // 03 stamped for an older day
    MyDayCase("Practice sidecar +homelab @today myday:2026-05-06", "2026-05-06", Op.NONE, "Practice sidecar +homelab @today myday:2026-05-06", true), // 04 stamped for today
    MyDayCase("Call bank @today", "2026-05-06", Op.NONE, "Call bank @today", false), // 05 stale @today, no myday:
    MyDayCase("Review PR myday:2026-05-06", "2026-05-06", Op.NONE, "Review PR myday:2026-05-06", true), // 06 correct myday:, no @today
    MyDayCase("Task myday:2026-11-10 myday:2026-11-12", "2026-11-10", Op.NONE, "Task myday:2026-11-10 myday:2026-11-12", true), // 07 duplicates, first (=today) wins
    MyDayCase("Task myday:2026-11-10 myday:2026-11-16", "2026-11-16", Op.NONE, "Task myday:2026-11-10 myday:2026-11-16", false), // 08 duplicates, only the SECOND is today
    MyDayCase("Task myday:2026-11-10 myday:2026-11-12", "2026-11-16", Op.SET_MY_DAY, "Task myday:2026-11-16 @today", true), // 09 set: in place, duplicates dropped, @today appended
    MyDayCase("Task myday:soon", "2026-05-06", Op.NONE, "Task myday:soon", false), // 10 malformed value, untouched
    MyDayCase("Task myday:soon", "2026-05-06", Op.SET_MY_DAY, "Task myday:2026-05-06 @today", true), // 11 malformed + set: in place, @today appended
    MyDayCase("x 2026-05-06 2026-05-06 Buy milk @today myday:2026-05-06", "2026-05-06", Op.NONE, "x 2026-05-06 2026-05-06 Buy milk @today myday:2026-05-06", false), // 12 completed, stamped today
    MyDayCase("x 2026-05-06 2026-05-05 Buy milk @today myday:2026-05-05", "2026-05-06", Op.NONE, "x 2026-05-06 2026-05-05 Buy milk @today myday:2026-05-05", false), // 13 completed, stamped yesterday
    MyDayCase("x 2026-05-06 2026-05-06 deploy +work myday:2026-05-06 @failed fail:\"bank down\"", "2026-05-06", Op.NONE, "x 2026-05-06 2026-05-06 deploy +work myday:2026-05-06 @failed fail:\"bank down\"", false), // 14 @failed row stamped today
    MyDayCase("(A) 2026-04-15 Pay rent due:2026-04-15 rec:+1m", "2026-05-06", Op.TOGGLE_COMPLETE, "x 2026-05-06 2026-04-15 Pay rent due:2026-04-15 rec:+1m\n(A) 2026-05-06 Pay rent due:2026-05-15 rec:+1m", false), // 15 recurring strict, spawns at abs+1
    MyDayCase("Pay rent due:2026-05-06 rec:1w @today myday:2026-05-06", "2026-05-06", Op.TOGGLE_COMPLETE, "x 2026-05-06 2026-05-06 Pay rent due:2026-05-06 rec:1w @today myday:2026-05-06\n2026-05-06 Pay rent due:2026-05-13 rec:1w @today myday:2026-05-06", false), // 16 recurring member; sibling IS a member
    MyDayCase("Deploy failover note:\"step 1. step 2\" myday:2026-05-05", "2026-05-06", Op.SET_MY_DAY, "Deploy failover note:\"step 1. step 2\" myday:2026-05-06 @today", true), // 17 note: with spaces
    MyDayCase("Buy milk   ", "2026-05-06", Op.SET_MY_DAY, "Buy milk @today myday:2026-05-06", true), // 18 trailing whitespace
    MyDayCase("Buy milk\r", "2026-05-06", Op.SET_MY_DAY, "Buy milk @today myday:2026-05-06", true), // 19 CRLF input; file rewritten LF-only
    MyDayCase("Buy milk", "2026-05-06", Op.TOGGLE_COMPLETE, "x 2026-05-06 2026-05-06 Buy milk", false), // 20 complete undated: today twice
    MyDayCase("(B) 2026-04-28 Call dentist +health", "2026-05-06", Op.TOGGLE_COMPLETE, "x 2026-05-06 2026-04-28 Call dentist +health", false), // 21 priority stripped, created kept
    MyDayCase("Buy milk @today myday:2026-05-06", "2026-05-06", Op.TOGGLE_COMPLETE, "x 2026-05-06 2026-05-06 Buy milk @today myday:2026-05-06", false), // 22 complete a member
    MyDayCase("x 2026-05-05 2026-05-01 Ship it +work", "2026-05-06", Op.TOGGLE_COMPLETE, "2026-05-01 Ship it +work", false), // 23 un-complete, priority not restored
    MyDayCase("9999-99-99 not a date", "2026-05-06", Op.TOGGLE_COMPLETE, "x 2026-05-06 2026-05-06 9999-99-99 not a date", false), // 24 malformed created date stays in body
    MyDayCase("Practice sidecar +homelab @today myday:2026-05-06", "2026-05-06", Op.CLEAR_MY_DAY, "Practice sidecar +homelab", false), // 25 clear: both tokens removed
    MyDayCase("Practice sidecar @today", "2026-05-06", Op.CLEAR_MY_DAY, "Practice sidecar", false), // 26 clear strips a hand-written @today
    MyDayCase("Task @today mid myday:2026-05-06 tail", "2026-05-06", Op.CLEAR_MY_DAY, "Task mid tail", false), // 27 clear mid-line tokens
    MyDayCase("Task myday: @today", "2026-05-06", Op.CLEAR_MY_DAY, "Task myday:", false), // 28 clear leaves the dead myday:
    MyDayCase("Task myday:", "2026-05-06", Op.SET_MY_DAY, "Task myday: @today myday:2026-05-06", true), // 29 set appends a SECOND token
    MyDayCase("Task   double   space @today myday:2026-05-05", "2026-05-06", Op.SET_MY_DAY, "Task double space @today myday:2026-05-06", true), // 30 collapses whitespace
    MyDayCase("Someday myday:2026-05-06 t:2026-06-01", "2026-05-06", Op.NONE, "Someday myday:2026-05-06 t:2026-06-01", false), // 31 future threshold hides a member
    MyDayCase("Task MyDay:2026-05-06", "2026-05-06", Op.NONE, "Task MyDay:2026-05-06", false), // 32 key is case-sensitive
    MyDayCase("Buy milk", "2026-05-06", Op.CLEAR_MY_DAY, "Buy milk", false), // 33 clear on a plain line: no-op
    MyDayCase("Task   double   space", "2026-05-06", Op.SET_MY_DAY, "Task   double   space @today myday:2026-05-06", true), // 34 no collapse when myday: absent
    MyDayCase("Buy milk", "2026-05-06", Op.ADD, "2026-05-06 Buy milk @today myday:2026-05-06", true), // 35 add: stamp + creation date, one undo step
)
```

## 7. AMBIGUITIES

1. **Whitespace collapse is asymmetric.** `set_my_day` appends without normalising
   when no `myday:` exists (vector 34, `src/todo.rs:555-558`); with an existing
   `myday:` it rebuilds from tokens and collapses (vector 30, `:564-578`); every
   `clear_my_day` collapses (`:633-649`, `:483-499`). Safe option: preserve
   original separators, document the divergence on tab/double-space lines.
2. **`set_my_day` is not idempotent with a dead `myday:`** (vector 29;
   a second run yields `Task myday:2026-05-06 @today` — the first token is
   rewritten in place, so `@today` ends up last) because `kv_value` skips empty
   values (`src/todo.rs:653-658`) while `count_kv` counts them (`:662-668`). Safe
   option: normalise to exactly one `myday:` per write.
3. **A dead `myday:` never disappears** via `clear_my_day` (vector 28): the early
   return at `src/todo.rs:637-639` skips it. Safe option: strip empty `myday:`.
4. **Priority is lost on completion** and two `toggle_complete` presses are not a
   round trip (vectors 21/23; `src/todo.rs:422-424`, admission `:426-428`)
   **[code-only]**. Toggling twice turns `(A) …` into `…`.
5. **Malformed creation dates are duplicated** into the completion line
   (vector 24): `created_date` is `None` and the token is not a prefix.
6. **`x` with no body** (`x 2026-05-05`) un-completes to `2026-05-05`, which
   re-parses as a bare creation date (`src/todo.rs:425-443`).
7. **`note:"…"` is split on `". "`** into several notes (`src/todo.rs:244`); a
   differently-built note list will disagree with the TUI.
8. **`myday` is case-sensitive** (`k == key`, `src/todo.rs:215`) while metadata
   display is case-insensitive (`:201`): `MyDay:…` is metadata, not membership
   (vector 32).
9. **`y` exists in `rec:` but not in `t:`** (`src/recurrence.rs:68-75` vs
   `src/threshold.rs:77-84`). Keep as-is.
10. **`@failed` vs My Day ordering**: the done gate precedes the `my_day` gate
    (`src/core/filter.rs:179-199`), so a failed row carrying today's stamp never
    shows in My Day. README documents the `@failed` escape only for the list.
11. **Recurrence inherits `myday:`/`@today`** (§4.4), so completing a member spawns
    a fresh same-day member. Undocumented; a consequence of
    `body_after_priority` keeping all non-prefix tokens.
12. **Spawn dedupe ignores `due:`** (`src/core/mutations.rs:770-776`), so a
    genuinely different occurrence with the same body suppresses the spawn.
13. **Whole-file rewrite side effects** **[code-only]**: every persist serialises
    all tasks (`src/todo.rs:282-289`) after `parse_file` dropped empty/comment
    lines (`:278-281`), one `\n` per line — CRLF becomes LF and blank lines
    vanish. Safe option: patch one line in place and document the divergence.
14. **`today` is a snapshot, not a live clock** (`src/main.rs:189-191`,
    `src/cmd/mod.rs:94`); no TZ handling exists. A widget must pick its own
    rollover — device-local midnight is the faithful choice.
15. **Two `myday:` tokens are legal input but the setter collapses them**
    (`src/todo.rs:564-578`), and read order decides the winner (vector 08), so a
    token written by another tool can be silently ignored.
16. **Inbox captures do not join My Day.** `drain_inbox` extends `self.tasks`
    directly (`src/core/external.rs:122`), bypassing `add_with`, so a phone or
    shell capture is stored without `myday:` while `tuxedo add` stamps one.
    Safe option: run `seed_my_day` over every drained task if a capture counts
    as a task created today.
