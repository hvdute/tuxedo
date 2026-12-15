use std::borrow::Cow;
use std::path::{Path, PathBuf};

/// Why a line couldn't be parsed into a `Task`. Only `Empty` exists today —
/// the parser is permissive enough that almost anything else produces a
/// (possibly weird) `Task`. Kept as an enum so we can add reasons later
/// without changing every call site.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseError {
    Empty,
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            ParseError::Empty => "empty",
        })
    }
}

/// Why a `+project` / `@context` mutation was rejected. `Invalid` covers
/// names that would break tokenization (whitespace, sigils, colons); `Parse`
/// would fire only if a constructed line failed to re-parse, which the
/// validators ensure cannot happen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TagError {
    Invalid,
    Parse(ParseError),
}

impl std::fmt::Display for TagError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TagError::Invalid => f.write_str("invalid name"),
            TagError::Parse(e) => write!(f, "{}", e),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Task {
    pub raw: String,
    pub clean_raw: String,
    pub done: bool,
    pub done_date: Option<String>,
    pub priority: Option<char>,
    pub created_date: Option<String>,
    pub projects: Vec<String>,
    pub contexts: Vec<String>,
    /// Date part of the `due:` tag (`YYYY-MM-DD`), or its raw value when it
    /// isn't a recognised date/date-time. Date-only consumers (grouping,
    /// range search, thresholds) keep reading this unchanged.
    pub due: Option<String>,
    /// `HH:MM` (24h) when the tag is `due:YYYY-MM-DDTHH:MM`, else `None`.
    pub due_time: Option<String>,
    /// Raw value of the `rec:` tag if present, e.g. `"+1m"` or `"3b"`. Stored
    /// as the unparsed string so a malformed value round-trips intact through
    /// `serialize_eol` — only the spawn-on-complete code path needs to parse it.
    pub rec: Option<String>,
    /// Raw value of the `t:` (threshold) tag if present, e.g. `"2026-08-01"`
    /// or `"-3d"`. Stored unparsed for round-trip integrity; the visibility
    /// filter parses it on demand via `crate::threshold`.
    pub threshold: Option<String>,
    /// Raw value of the `myday:` tag (a `YYYY-MM-DD` date) if present. Purely a
    /// membership marker for the My Day view: the task belongs to that day's
    /// list when the value equals today. Stored unparsed so a hand-written or
    /// malformed value round-trips intact.
    pub myday: Option<String>,
    pub notes: Vec<String>,
    /// Value of the first `id:` tag, if present. Dependency target: this task
    /// is blocked while any undone task carries a matching `p:` (topydo
    /// convention). Later `id:` tags are ignored.
    pub id: Option<String>,
    /// Values of every `p:` tag, in order. Each names the `id:` of a task
    /// that waits on this one.
    pub parents: Vec<String>,
    /// Value of the first `status:` tag, if present: the task's board
    /// column. Later duplicates are ignored, like `due:`.
    pub status: Option<String>,
}

pub fn parse_line(raw: &str) -> Result<Task, ParseError> {
    let line = raw.trim();
    if line.is_empty() {
        return Err(ParseError::Empty);
    }
    let mut rest: &str = line;
    let mut done = false;
    let mut done_date: Option<String> = None;

    if let Some(stripped) = strip_prefix_x(rest) {
        done = true;
        rest = stripped;
        if let Some((date, after)) = take_iso_date_prefix(rest) {
            done_date = Some(date);
            rest = after;
        }
    }

    let mut priority: Option<char> = None;
    if let Some((c, after)) = take_priority_prefix(rest) {
        priority = Some(c);
        rest = after;
    }

    let mut created_date: Option<String> = None;
    if let Some((date, after)) = take_iso_date_prefix(rest) {
        created_date = Some(date);
        rest = after;
    }

    let projects = collect_tokens(rest, '+');
    let contexts = collect_tokens(rest, '@');
    let (due, due_time) = match find_kv(rest, "due") {
        Some(v) => {
            let (date, time) = split_due(&v);
            (Some(date.to_string()), time.map(str::to_string))
        }
        None => (None, None),
    };
    let rec = find_kv(rest, "rec");
    let threshold = find_kv(rest, "t");
    let myday = find_kv(rest, "myday");
    let notes = find_quoted_kv(rest, "note");
    let id = find_kv(rest, "id");
    let parents = find_kv_all(rest, "p");
    let status = find_kv(rest, "status");
    let clean_raw = body_after_quoted_kv(line);

    Ok(Task {
        raw: line.to_string(),
        clean_raw,
        done,
        done_date,
        priority,
        created_date,
        projects,
        contexts,
        due,
        due_time,
        rec,
        threshold,
        myday,
        notes,
        id,
        parents,
        status,
    })
}

/// Split a `due:` value into its date and optional `HH:MM` time. Only a
/// real calendar date followed by `T` and a valid 24h `HH:MM` splits;
/// anything else comes back whole with no time, so malformed values keep
/// round-tripping exactly as before.
pub fn split_due(value: &str) -> (&str, Option<&str>) {
    if value.len() == 16
        && let (Some(date), Some("T"), Some(time)) =
            (value.get(..10), value.get(10..11), value.get(11..))
        && chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d").is_ok()
        && time.as_bytes()[2] == b':'
        && chrono::NaiveTime::parse_from_str(time, "%H:%M").is_ok()
    {
        return (date, Some(time));
    }
    (value, None)
}

/// Join a date and optional time back into a `due:` value.
pub fn join_due(date: &str, time: Option<&str>) -> String {
    match time {
        Some(t) => format!("{date}T{t}"),
        None => date.to_string(),
    }
}

fn strip_prefix_x(s: &str) -> Option<&str> {
    let mut chars = s.chars();
    if chars.next()? == 'x' {
        let rest = chars.as_str();
        if rest.starts_with(' ') || rest.starts_with('\t') {
            return Some(rest.trim_start());
        }
    }
    None
}

/// Strip a leading `YYYY-MM-DD` token. Returns `(date_string, rest)` only if
/// the prefix is a *real* calendar date — `9999-99-99` and other invalid
/// month/day combos are rejected so they don't poison sort/grouping code that
/// later trusts the value.
fn take_iso_date_prefix(s: &str) -> Option<(String, &str)> {
    let candidate = s.get(..10)?;
    if chrono::NaiveDate::parse_from_str(candidate, "%Y-%m-%d").is_err() {
        return None;
    }
    if s.len() == 10 {
        return Some((candidate.to_string(), ""));
    }
    let bytes = s.as_bytes();
    if bytes[10] == b' ' || bytes[10] == b'\t' {
        return Some((candidate.to_string(), s[11..].trim_start()));
    }
    None
}

fn take_priority_prefix(s: &str) -> Option<(char, &str)> {
    let bytes = s.as_bytes();
    if bytes.len() >= 4
        && bytes[0] == b'('
        && bytes[1].is_ascii_uppercase()
        && bytes[2] == b')'
        && (bytes[3] == b' ' || bytes[3] == b'\t')
    {
        return Some((bytes[1] as char, s[4..].trim_start()));
    }
    None
}

fn collect_tokens(s: &str, sigil: char) -> Vec<String> {
    let mut out = Vec::new();
    for tok in s.split_whitespace() {
        if let Some(rest) = tok.strip_prefix(sigil)
            && !rest.is_empty()
        {
            out.push(rest.to_string());
        }
    }
    out
}

/// `key:value` extension keys tuxedo understands. Used only to whitelist row
/// rendering under `hide_unknown_keys`; parsing stays independent.
///
/// `myday` is deliberately absent: it is bookkeeping, hidden in rows; the
/// `M` view (and the header's `filter:MY DAY` label) report membership. It is
/// still parsed (`Task::myday`) and still listed in the detail pane. A legacy
/// `@today` context on an untouched line renders as an ordinary context.
pub const KNOWN_KEYS: &[&str] = &["due", "rec", "t", "note"];

/// True when `k`/`v` look like a todo.txt `key:value` extension tag rather than
/// ordinary prose that merely contains a colon. The shape gate keeps body text
/// like `09:30` and `C:/logs/app.txt` from being treated as metadata: a tag key
/// starts with an ASCII letter and is otherwise alphanumeric/`-`/`_`, and its
/// value is non-empty and doesn't start with a path separator. Keys may contain
/// digits, so `v1:beta` is a tag — intended, since `f2:` is a legitimate key.
pub fn is_tag_shaped_kv(k: &str, v: &str) -> bool {
    is_valid_key(k) && !v.is_empty() && !v.starts_with('/') && !v.starts_with('\\')
}

/// Append a `(key, value)` pair unless it can't be metadata or is already
/// recorded. First occurrence wins, matching `find_kv`'s dedupe rule.
fn push_metadata(out: &mut Vec<(String, String)>, key: String, value: String) {
    if !is_valid_key(&key) {
        return;
    }
    if out.iter().any(|(k, _)| k.eq_ignore_ascii_case(&key)) {
        return;
    }
    out.push((key, value));
}

/// Find the value of `key:value` for a specific key. Returns the first hit;
/// later duplicates are ignored.
fn find_kv(s: &str, key: &str) -> Option<String> {
    kv_values(s, key).next().map(str::to_string)
}

/// Every value of `key:value` for a specific key, in order of appearance.
fn find_kv_all(s: &str, key: &str) -> Vec<String> {
    kv_values(s, key).map(str::to_string).collect()
}

fn kv_values<'a>(s: &'a str, key: &'a str) -> impl Iterator<Item = &'a str> {
    s.split_whitespace().filter_map(move |tok| {
        let (k, v) = tok.split_once(':')?;
        (is_valid_key(k) && !v.is_empty() && !v.starts_with('"') && k == key).then_some(v)
    })
}

/// Find the value of `key:"value" where value can contain spaces and is enclosed in double quotes.
/// Returns the first hit; later duplicates are ignored.
fn find_quoted_kv(s: &str, key: &str) -> Vec<String> {
    let culprit = format!(r#"{key}:""#);
    let Some(st) = s.find(&culprit) else {
        return vec![];
    };
    if s[..st]
        .chars()
        .next_back()
        .is_some_and(|c| !c.is_whitespace())
    {
        return vec![];
    }
    if !is_valid_key(key) {
        return vec![];
    }
    let v_st = st + culprit.len();
    let rest = &s[v_st..];
    let Some(end) = rest.find('"') else {
        return vec![];
    };
    rest[..end].split(". ").map(str::to_owned).collect()
}

/// Byte span of the first quoted `key:"…"` token at or after `from`, with both
/// boundaries exclusive of surrounding whitespace (the span starts at the key
/// and ends just past the closing quote).
fn find_quoted_kv_span(s: &str, key: &str, from: usize) -> Option<(usize, usize)> {
    let prefix = format!("{key}:");
    let mut search = from;
    while let Some(rel) = s[search..].find(&prefix) {
        let start = search + rel;
        search = start + prefix.len();
        let boundary = start == 0 || s.as_bytes()[start - 1].is_ascii_whitespace();
        if !boundary || !s[start + prefix.len()..].starts_with('"') {
            continue;
        }
        let value_start = start + prefix.len() + 1;
        let rel_end = s[value_start..].find('"')?;
        return Some((start, value_start + rel_end + 1));
    }
    None
}

fn is_valid_key(k: &str) -> bool {
    let mut chars = k.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_ascii_alphabetic() {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// Set the single-valued `key:value` tag on `raw`. Replaces the first
/// `key:` token in place, drops later duplicates, and appends the token when
/// none exists; `None` removes every one. Quoted values (`note:"..."`) are
/// not `key:value` tokens and stay untouched. Whitespace between tokens is
/// normalized to single spaces.
pub fn set_kv(raw: &str, key: &str, value: Option<&str>) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut placed = false;
    for tok in raw.split_whitespace() {
        let is_key = tok
            .split_once(':')
            .is_some_and(|(k, v)| k == key && !v.is_empty() && !v.starts_with('"'));
        if !is_key {
            out.push(tok.to_string());
        } else if !placed {
            placed = true;
            if let Some(v) = value {
                out.push(format!("{key}:{v}"));
            }
        }
    }
    if !placed && let Some(v) = value {
        out.push(format!("{key}:{v}"));
    }
    out.join(" ")
}

pub fn parse_file(s: &str) -> Vec<Task> {
    s.lines().filter_map(|line| parse_line(line).ok()).collect()
}

/// `s` with every control character except tab (`\r`, `\n`, ESC, NUL, DEL,
/// C1 controls) replaced by a single space, so caller text can't split one
/// task across several lines of todo.txt or smuggle terminal escapes into
/// it. Borrows when there is nothing to replace.
pub fn single_line(s: &str) -> Cow<'_, str> {
    let stray = |c: char| c.is_control() && c != '\t';
    if !s.chars().any(stray) {
        return Cow::Borrowed(s);
    }
    Cow::Owned(s.chars().map(|c| if stray(c) { ' ' } else { c }).collect())
}

/// The line terminator `body` uses: CRLF when its first line ends in
/// `\r\n`, LF otherwise, including for an empty body. Rewrites keep a
/// file's existing convention.
pub fn line_ending(body: &str) -> &'static str {
    match body.find('\n') {
        Some(i) if body[..i].ends_with('\r') => "\r\n",
        _ => "\n",
    }
}

/// One task per line, each ended by `eol` (see [`line_ending`]).
pub fn serialize_eol(tasks: &[Task], eol: &str) -> String {
    let mut out = String::with_capacity(tasks.iter().map(|t| t.raw.len() + eol.len()).sum());
    for t in tasks {
        out.push_str(&t.raw);
        out.push_str(eol);
    }
    out
}

/// Atomically write `body` to `path`: write a uniquely named hidden temp
/// file next to it, then rename it over `path`. If `path` is a symlink, the
/// link's target is replaced, so the write stays atomic while the link
/// survives. The temp file gets the replaced file's permissions before any
/// byte is written (so a private todo.txt is never exposed, even briefly),
/// the data is flushed before the rename so a crash can't leave an empty or
/// partial file behind, and the temp file is removed if anything fails.
pub fn write_atomic(path: &Path, body: &str) -> std::io::Result<()> {
    #[cfg(any(test, debug_assertions))]
    if write_blocked_for_test(path) {
        return Err(std::io::Error::other("write blocked by test"));
    }
    let target = if path.is_symlink() {
        match std::fs::canonicalize(path) {
            Ok(target) => target,
            // Dangling link: the target doesn't exist yet, so there's nothing
            // to replace atomically. Write through the link to create it.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return std::fs::write(path, body);
            }
            Err(e) => return Err(e),
        }
    } else {
        path.to_path_buf()
    };
    let permissions = match std::fs::metadata(&target) {
        Ok(meta) => Some(meta.permissions()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    let (tmp, file) = create_temp_sibling(&target, permissions.is_some())?;
    let written = fill_and_rename(file, &tmp, &target, permissions, body);
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

#[cfg(any(test, debug_assertions))]
thread_local! {
    static BLOCKED_WRITES: std::cell::RefCell<Vec<PathBuf>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(any(test, debug_assertions))]
fn write_blocked_for_test(path: &Path) -> bool {
    BLOCKED_WRITES.with_borrow(|blocked| blocked.iter().any(|p| p == path))
}

/// Test seam: [`write_atomic`] to exactly `path` fails on this thread while
/// the returned guard lives. Reading the file keeps working, and unlike a
/// read-only directory this also fails when tests run as root. Compiled
/// into debug builds only so the binary's own tests can reach it.
#[cfg(any(test, debug_assertions))]
#[doc(hidden)]
pub fn block_writes_for_test(path: &Path) -> BlockedWrite {
    BLOCKED_WRITES.with_borrow_mut(|blocked| blocked.push(path.to_path_buf()));
    BlockedWrite(path.to_path_buf())
}

#[cfg(any(test, debug_assertions))]
#[doc(hidden)]
pub struct BlockedWrite(PathBuf);

#[cfg(any(test, debug_assertions))]
impl Drop for BlockedWrite {
    fn drop(&mut self) {
        BLOCKED_WRITES.with_borrow_mut(|blocked| {
            if let Some(i) = blocked.iter().position(|p| *p == self.0) {
                blocked.swap_remove(i);
            }
        });
    }
}

/// Create `.<target name>.<pid>.<n>.tmp` next to `target`, never reusing an
/// existing file. The name can't equal `target` (it is strictly longer than
/// any name it is derived from) and is unique per process and call. When
/// `private`, the file starts out owner-only until the caller copies the
/// replaced file's permissions over.
fn create_temp_sibling(target: &Path, private: bool) -> std::io::Result<(PathBuf, std::fs::File)> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let name = target.file_name().unwrap_or(std::ffi::OsStr::new("todo"));
    loop {
        let mut tmp_name = std::ffi::OsString::from(".");
        tmp_name.push(name);
        tmp_name.push(format!(
            ".{}.{}.tmp",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let tmp = target.with_file_name(tmp_name);
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        if private {
            use std::os::unix::fs::OpenOptionsExt as _;
            options.mode(0o600);
        }
        #[cfg(not(unix))]
        let _ = private;
        match options.open(&tmp) {
            Ok(file) => return Ok((tmp, file)),
            // A leftover from an earlier process with the same pid: take
            // the next number rather than clobbering it.
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
}

fn fill_and_rename(
    mut file: std::fs::File,
    tmp: &Path,
    target: &Path,
    permissions: Option<std::fs::Permissions>,
    body: &str,
) -> std::io::Result<()> {
    use std::io::Write as _;
    if let Some(permissions) = permissions {
        file.set_permissions(permissions)?;
    }
    file.write_all(body.as_bytes())?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(tmp, target)?;
    sync_parent_dir(target);
    Ok(())
}

/// Follow a chain of symlinks to the path that should actually be written.
/// Returns `path` when it isn't a link. A dangling link resolves to the
/// missing target it points at, so the first write creates that file and the
/// link keeps working. The hop limit stops a symlink cycle from hanging here
/// (the eventual `rename` fails loudly instead).
pub fn resolve_symlink(path: &Path) -> PathBuf {
    let mut current = path.to_path_buf();
    for _ in 0..16 {
        let Ok(meta) = std::fs::symlink_metadata(&current) else {
            // Missing (or dangling): write where the last hop pointed.
            return current;
        };
        if !meta.file_type().is_symlink() {
            return current;
        }
        let Ok(dest) = std::fs::read_link(&current) else {
            return current;
        };
        current = if dest.is_absolute() {
            dest
        } else {
            current.parent().unwrap_or(Path::new(".")).join(dest)
        };
    }
    current
}

/// Best-effort fsync of `path`'s directory so a completed rename survives a
/// crash. Windows can't open a directory as a file; there it's a no-op.
fn sync_parent_dir(path: &Path) {
    #[cfg(unix)]
    {
        let dir = match path.parent() {
            Some(p) if !p.as_os_str().is_empty() => p,
            _ => Path::new("."),
        };
        if let Ok(dir) = std::fs::File::open(dir) {
            let _ = dir.sync_all();
        }
    }
    #[cfg(not(unix))]
    let _ = path;
}

impl Task {
    /// Extension `key:value` pairs for the detail pane's METADATA section, in
    /// appearance order. Quoted values (`k:"two words"`) are included. Keys
    /// that already render elsewhere are skipped: `due` has its own row, and a
    /// quoted `note:"…"` is already a bullet in the notes list.
    ///
    /// Display-only: scans `raw`, never mutates it.
    pub fn metadata(&self) -> Vec<(String, String)> {
        let body = body_after_priority(&self.raw);
        // Offset is kept so the two passes below can be merged back into
        // appearance order.
        let mut found: Vec<(usize, String, String)> = Vec::new();
        // Quoted values can contain spaces, so a whitespace token walk can't
        // see them. Pull them out first, then blank the span (same byte length,
        // so recorded offsets stay valid) so the plain pass can't resurrect a
        // `key:` fragment.
        let mut scan = body.to_string();
        while let Some(colon) = scan.find(":\"") {
            let key_start = scan[..colon]
                .rfind(char::is_whitespace)
                .map_or(0, |i| i + 1);
            let value_start = colon + 2;
            let Some(rel_end) = scan[value_start..].find('"') else {
                break; // unterminated quote: let the plain pass below handle it
            };
            let span_end = value_start + rel_end + 1;
            found.push((
                key_start,
                scan[key_start..colon].to_string(),
                scan[value_start..value_start + rel_end].to_string(),
            ));
            scan.replace_range(key_start..span_end, &" ".repeat(span_end - key_start));
        }
        // Plain pass. Byte indexing is safe here: every boundary comes from an
        // ASCII whitespace byte, and UTF-8 continuation bytes never satisfy
        // `is_ascii_whitespace`.
        let bytes = scan.as_bytes();
        let mut i = 0usize;
        while i < bytes.len() {
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            let start = i;
            while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if start == i {
                break;
            }
            if let Some((k, v)) = scan[start..i].split_once(':')
                && is_tag_shaped_kv(k, v)
            {
                found.push((start, k.to_string(), v.to_string()));
            }
        }
        found.sort_by_key(|(pos, _, _)| *pos);
        let mut out: Vec<(String, String)> = Vec::new();
        for (_, key, value) in found {
            // `due` has its own row; a quoted `note:"…"` is already a bullet.
            if key.eq_ignore_ascii_case("due") {
                continue;
            }
            if key.eq_ignore_ascii_case("note") && self.notes.iter().any(|n| n == &value) {
                continue;
            }
            push_metadata(&mut out, key, value);
        }
        out
    }

    /// Human-readable due value: `2026-07-01 14:30` for a timed due, the
    /// bare date otherwise.
    pub fn due_display(&self) -> Option<String> {
        let due = self.due.as_deref()?;
        Some(match self.due_time.as_deref() {
            Some(t) => format!("{due} {t}"),
            None => due.to_string(),
        })
    }

    /// Mark this task complete as of `today`. No-op if already done.
    /// The serialized line follows todo.txt convention: `x DONE CREATED BODY`,
    /// where `BODY` has had any leading priority/created-date stripped. A
    /// priority is kept as a trailing `pri:X` tag (the spec forbids `(X)` on a
    /// done line) so `unmark_done` can restore it. If the task carried no
    /// creation date, `today` is used so the line stays well-formed.
    pub fn mark_done(&mut self, today: &str) -> Result<(), ParseError> {
        if self.done {
            return Ok(());
        }
        let created = self
            .created_date
            .clone()
            .unwrap_or_else(|| today.to_string());
        let body = body_after_priority(&self.raw);
        let new_raw = match self.priority {
            Some(p) => format!("x {today} {created} {body} pri:{p}"),
            None => format!("x {today} {created} {body}"),
        };
        self.replace_from_raw(&new_raw)
    }

    /// Reverse `mark_done`: drop the leading `x` and the done-date token, and
    /// turn a `pri:X` tag back into a leading `(X)` priority. Separators are
    /// read the way the parser reads them (spaces or tabs, any number).
    pub fn unmark_done(&mut self) -> Result<(), ParseError> {
        if !self.done {
            return Ok(());
        }
        let after_x = strip_prefix_x(&self.raw).unwrap_or(&self.raw);
        // A line that is only `x <date>` keeps the date as its body rather
        // than becoming empty.
        let body = take_iso_date_prefix(after_x)
            .filter(|(_, rest)| !rest.trim().is_empty())
            .map_or(after_x, |(_, rest)| rest);
        let is_pri = |tok: &str| {
            tok.strip_prefix("pri:")
                .is_some_and(|v| v.len() == 1 && v.as_bytes()[0].is_ascii_uppercase())
        };
        let new_raw = match body.split_whitespace().rfind(|t| is_pri(t)) {
            None => body.to_string(),
            Some(pri) => {
                let rest: Vec<&str> = body.split_whitespace().filter(|t| !is_pri(t)).collect();
                format!("({}) {}", &pri[4..], rest.join(" "))
            }
        };
        self.replace_from_raw(&new_raw)
    }

    /// Set or clear this task's priority. The leading `(X)` token (and the
    /// whitespace after it) is replaced; the rest of the line is unchanged.
    pub fn set_priority(&mut self, priority: Option<char>) -> Result<(), ParseError> {
        let body = strip_priority(&self.raw);
        let new_raw = match priority {
            Some(p) => format!("({p}) {body}"),
            None => body.to_string(),
        };
        self.replace_from_raw(&new_raw)
    }

    /// Append `+name` to the line. Returns `Ok(true)` if added, `Ok(false)`
    /// if the project was already present.
    pub fn add_project(&mut self, name: &str) -> Result<bool, TagError> {
        self.add_tag(name, '+', |t| &t.projects)
    }

    /// Append `@name` to the line. Returns `Ok(true)` if added, `Ok(false)`
    /// if the context was already present.
    pub fn add_context(&mut self, name: &str) -> Result<bool, TagError> {
        self.add_tag(name, '@', |t| &t.contexts)
    }

    /// Remove every `@name` token from the line. Returns `Ok(true)` if any
    /// was removed, `Ok(false)` if the context was absent.
    pub fn remove_context(&mut self, name: &str) -> Result<bool, TagError> {
        if !is_valid_tag_name(name) {
            return Err(TagError::Invalid);
        }
        if !self.contexts.iter().any(|c| c == name) {
            return Ok(false);
        }
        let needle = format!("@{name}");
        let new_raw = self
            .raw
            .split_whitespace()
            .filter(|tok| *tok != needle)
            .collect::<Vec<_>>()
            .join(" ");
        self.replace_from_raw(&new_raw).map_err(TagError::Parse)?;
        Ok(true)
    }

    /// Remove every `+name` token from the line. Returns `Ok(true)` if any
    /// was removed, `Ok(false)` if the project was absent.
    pub fn remove_project(&mut self, name: &str) -> Result<bool, TagError> {
        if !is_valid_tag_name(name) {
            return Err(TagError::Invalid);
        }
        if !self.projects.iter().any(|p| p == name) {
            return Ok(false);
        }
        let needle = format!("+{name}");
        let new_raw = self
            .raw
            .split_whitespace()
            .filter(|tok| *tok != needle)
            .collect::<Vec<_>>()
            .join(" ");
        self.replace_from_raw(&new_raw).map_err(TagError::Parse)?;
        Ok(true)
    }

    /// Rename every `@name` token from the line. Returns `Ok(true)` if every
    /// @name was renamed, `Ok(false)` if the context was absent.
    pub fn rename_context(&mut self, name: &str, new_name: &str) -> Result<bool, TagError> {
        if !self.remove_context(name)? {
            return Ok(false);
        };
        self.add_context(new_name)?;
        Ok(true)
    }

    /// Rename every `+name` token from the line. Returns `Ok(true)` if every
    /// +name was renamed, `Ok(false)` if the project was absent.
    pub fn rename_project(&mut self, name: &str, new_name: &str) -> Result<bool, TagError> {
        if !self.remove_project(name)? {
            return Ok(false);
        };
        self.add_project(new_name)?;
        Ok(true)
    }

    /// Set `key:value`, overwriting any existing `key:` token in place (first
    /// occurrence keeps its position, later duplicates are dropped) or
    /// appending when the key is absent. Used for single-valued markers like
    /// `myday:`, where a second token would be ambiguous — `find_kv` is
    /// first-wins, so leaving both would silently ignore the newer one.
    /// Returns `Ok(true)` when the line changed.
    pub fn set_kv(&mut self, key: &str, value: &str) -> Result<bool, TagError> {
        if !is_valid_tag_name(key) {
            return Err(TagError::Invalid);
        }
        if value.is_empty() || value.chars().any(char::is_whitespace) || value.contains('"') {
            return Err(TagError::Invalid);
        }
        let prefix = format!("{key}:");
        let Some((k, old_value)) = self.kv_value(key) else {
            let new_raw = format!("{} {key}:{value}", self.raw.trim_end());
            self.replace_from_raw(&new_raw).map_err(TagError::Parse)?;
            return Ok(true);
        };
        debug_assert_eq!(k, key);
        if old_value == value && self.count_kv(key) == 1 {
            return Ok(false);
        }
        let mut replaced = false;
        let mut tokens: Vec<String> = Vec::with_capacity(8);
        for tok in self.raw.split_whitespace() {
            if tok.starts_with(&prefix) {
                if !replaced {
                    tokens.push(format!("{key}:{value}"));
                    replaced = true;
                }
                continue;
            }
            tokens.push(tok.to_string());
        }
        let new_raw = tokens.join(" ");
        self.replace_from_raw(&new_raw).map_err(TagError::Parse)?;
        Ok(true)
    }

    /// Set a quoted `key:"value"` token, overwriting the first existing one in
    /// place and dropping later duplicates (or appending when absent). Unlike
    /// [`Task::set_kv`], the value may contain whitespace; a delimiter quote or
    /// line break in the input is folded so the field always closes. Returns
    /// `Ok(true)` when the line changed.
    pub fn set_quoted_kv(&mut self, key: &str, value: &str) -> Result<bool, TagError> {
        if !is_valid_tag_name(key) {
            return Err(TagError::Invalid);
        }
        let value = value.trim();
        if value.is_empty() {
            return Err(TagError::Invalid);
        }
        let value: String = value
            .chars()
            .map(|c| match c {
                '"' => '\'',
                '\n' | '\r' | '\t' => ' ',
                c => c,
            })
            .collect();
        let token = format!("{key}:\"{value}\"");

        // Span edits keep the first token's position, matching `set_kv`. A
        // whitespace-token walk can't do this: the value itself contains
        // spaces, so the token boundary is only visible via the quotes.
        let mut raw = self.raw.clone();
        match find_quoted_kv_span(&raw, key, 0) {
            None => raw = format!("{} {token}", raw.trim_end()),
            Some((start, end)) => {
                if raw[start..end] == token && find_quoted_kv_span(&raw, key, end).is_none() {
                    return Ok(false);
                }
                let mut out = String::with_capacity(raw.len() + token.len());
                out.push_str(&raw[..start]);
                out.push_str(&token);
                let mut rest = end;
                while let Some((s, e)) = find_quoted_kv_span(&raw, key, rest) {
                    out.push_str(&raw[rest..s]);
                    rest = e;
                }
                out.push_str(&raw[rest..]);
                raw = out;
            }
        }
        let raw = raw.split_whitespace().collect::<Vec<_>>().join(" ");
        self.replace_from_raw(&raw).map_err(TagError::Parse)?;
        Ok(true)
    }

    /// Remove every `key:*` token from the line. Returns `Ok(true)` when the
    /// line changed.
    pub fn remove_kv(&mut self, key: &str) -> Result<bool, TagError> {
        if !is_valid_tag_name(key) {
            return Err(TagError::Invalid);
        }
        if self.kv_value(key).is_none() {
            return Ok(false);
        }
        let prefix = format!("{key}:");
        let tokens: Vec<&str> = self
            .raw
            .split_whitespace()
            .filter(|tok| !tok.starts_with(&prefix))
            .collect();
        let new_raw = tokens.join(" ");
        self.replace_from_raw(&new_raw).map_err(TagError::Parse)?;
        Ok(true)
    }

    /// First `key:value` pair on the line for `key`, ignoring quoted values
    /// (which belong to `note:"…"`-style fields, not scalar marks).
    fn kv_value(&self, key: &str) -> Option<(&str, &str)> {
        self.raw
            .split_whitespace()
            .filter_map(|tok| tok.split_once(':'))
            .find(|(k, v)| *k == key && !v.is_empty() && !v.starts_with('"'))
    }

    /// How many `key:*` tokens the line carries. Duplicates are legal todo.txt
    /// but meaningless for single-valued marks, hence `set_kv`'s cleanup.
    fn count_kv(&self, key: &str) -> usize {
        let prefix = format!("{key}:");
        self.raw
            .split_whitespace()
            .filter(|tok| tok.starts_with(&prefix))
            .count()
    }

    fn add_tag(
        &mut self,
        name: &str,
        sigil: char,
        existing: impl Fn(&Task) -> &Vec<String>,
    ) -> Result<bool, TagError> {
        if !is_valid_tag_name(name) {
            return Err(TagError::Invalid);
        }
        if existing(self).iter().any(|x| x == name) {
            return Ok(false);
        }
        let new_raw = format!("{} {sigil}{name}", self.raw.trim_end());
        self.replace_from_raw(&new_raw).map_err(TagError::Parse)?;
        Ok(true)
    }

    /// Re-parse `raw` and overwrite self. Only mutates on success, so a
    /// failed parse leaves the task untouched.
    fn replace_from_raw(&mut self, raw: &str) -> Result<(), ParseError> {
        *self = parse_line(raw)?;
        Ok(())
    }
}

/// Next priority in the `presets` ring: each preset in order, then clear,
/// then wrap. A priority outside the ring is cleared.
pub fn next_in_cycle(current: Option<char>, presets: &[char]) -> Option<char> {
    let Some(c) = current else {
        return presets.first().copied();
    };
    match presets.iter().position(|&p| p == c) {
        Some(i) if i + 1 < presets.len() => Some(presets[i + 1]),
        _ => None,
    }
}

/// True if `s` begins with a `(X)` priority token followed by whitespace,
/// as the parser reads it.
pub fn starts_with_priority(s: &str) -> bool {
    take_priority_prefix(s).is_some()
}

/// True if `s` begins with a `YYYY-MM-DD` token (followed by EOL or whitespace
/// is not required here — callers use this as a hint, not a tokenizer).
pub fn starts_with_iso_date(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() >= 10
        && b[0].is_ascii_digit()
        && b[1].is_ascii_digit()
        && b[2].is_ascii_digit()
        && b[3].is_ascii_digit()
        && b[4] == b'-'
        && b[5].is_ascii_digit()
        && b[6].is_ascii_digit()
        && b[7] == b'-'
        && b[8].is_ascii_digit()
        && b[9].is_ascii_digit()
}

/// Strip a leading `(X)` priority token and the whitespace after it if
/// present, otherwise return the input unchanged.
pub fn strip_priority(raw: &str) -> &str {
    take_priority_prefix(raw).map_or(raw, |(_, rest)| rest)
}

/// A project/context name is valid if non-empty and contains no characters
/// that would break the todo.txt tokenization: whitespace splits a tag in
/// half, and `+`/`@`/`:` collide with the format's own sigils.
pub fn is_valid_tag_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| !c.is_whitespace() && c != '+' && c != '@' && c != ':')
}

pub fn body_after_priority(raw: &str) -> &str {
    let mut s = raw;
    if let Some(stripped) = strip_prefix_x(s) {
        s = stripped;
        if let Some((_, after)) = take_iso_date_prefix(s) {
            s = after;
        }
    }
    if let Some((_, after)) = take_priority_prefix(s) {
        s = after;
    }
    if let Some((_, after)) = take_iso_date_prefix(s) {
        s = after;
    }
    s
}

pub fn body_after_quoted_kv(raw: &str) -> String {
    let mut body = raw.to_string();
    while let Some(st) = body.find(r#":""#) {
        let before = &body[..st];
        let after = &body[st + 2..];
        // Byte just past the last whitespace character; that character may
        // be several bytes long (NBSP, ideographic space).
        let st_key = before
            .char_indices()
            .rev()
            .find(|(_, c)| c.is_whitespace())
            .map_or(0, |(i, c)| i + c.len_utf8());
        if let Some(second_aps) = after.find('"') {
            let after = after[second_aps + 1..].trim_start();
            body = format!("{}{}", &before[..st_key], after);
        } else {
            break;
        }
    }
    body.trim().to_string()
}

/// Description text only: strip the leading `x `, done/created dates, and
/// priority via `body_after_priority`, then drop every `+project`,
/// `@context`, and `key:value` token from what remains. Whitespace between
/// surviving words collapses to single spaces. Returns an owned `String`
/// because we're filtering tokens, not slicing a prefix.
pub fn body_only(raw: &str) -> String {
    let new_body = body_after_quoted_kv(raw);
    body_after_priority(&new_body)
        .split_whitespace()
        .filter(|tok| !is_meta_token(tok))
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn is_meta_token(tok: &str) -> bool {
    if let Some(rest) = tok.strip_prefix('+')
        && !rest.is_empty()
    {
        return true;
    }
    if let Some(rest) = tok.strip_prefix('@')
        && !rest.is_empty()
    {
        return true;
    }
    // `is_tag_shaped_kv` (not just `is_valid_key`) so `https://…` — whose
    // value starts with `//` — and paths like `C:/logs` stay body text.
    if let Some((k, v)) = tok.split_once(':')
        && is_tag_shaped_kv(k, v)
    {
        return true;
    }
    false
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    #[test]
    fn status_is_the_first_status_tag() {
        let t = super::parse_line("fix it status:in_review status:done").unwrap();
        assert_eq!(t.status.as_deref(), Some("in_review"));
        let t = super::parse_line("no column").unwrap();
        assert_eq!(t.status, None);
    }

    #[test]
    fn set_kv_replaces_in_place_and_drops_duplicates() {
        assert_eq!(
            super::set_kv("a status:todo b status:done", "status", Some("doing")),
            "a status:doing b"
        );
    }

    #[test]
    fn set_kv_appends_when_absent() {
        assert_eq!(
            super::set_kv("(A) task +x", "status", Some("todo")),
            "(A) task +x status:todo"
        );
    }

    #[test]
    fn set_kv_none_removes_every_token() {
        assert_eq!(
            super::set_kv("a status:todo b status:done", "status", None),
            "a b"
        );
    }

    #[test]
    fn set_kv_leaves_quoted_values_and_other_keys_alone() {
        assert_eq!(
            super::set_kv(r#"a note:"x" mystatus:1"#, "note", Some("y")),
            r#"a note:"x" mystatus:1 note:y"#
        );
    }

    use super::*;

    #[cfg(unix)]
    fn symlink_scratch(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("tuxedo-symlink-{}-{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[cfg(unix)]
    #[test]
    fn write_atomic_preserves_symlink_and_updates_target() {
        let dir = symlink_scratch("live");
        let target = dir.join("real.txt");
        let link = dir.join("todo.txt");
        std::fs::write(&target, "old\n").unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();

        write_atomic(&link, "new\n").unwrap();

        assert!(link.is_symlink(), "link must survive the write");
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "new\n");
        assert_eq!(
            dir_entries(&dir),
            ["real.txt", "todo.txt"],
            "tmp renamed away"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    fn dir_entries(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[cfg(unix)]
    #[test]
    fn write_atomic_temp_never_is_the_target_or_a_neighbour() {
        let dir = symlink_scratch("tmpname");
        // `x.tmp`: the old `with_extension("tmp")` temp was the target.
        let target = dir.join("x.tmp");
        std::fs::write(&target, "old\n").unwrap();
        // `todo.tmp`: an unrelated file the old temp name would clobber.
        std::fs::write(dir.join("todo.tmp"), "keep\n").unwrap();
        write_atomic(&target, "new\n").unwrap();
        write_atomic(&dir.join("todo.txt"), "fresh\n").unwrap();
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "new\n");
        assert_eq!(
            std::fs::read_to_string(dir.join("todo.tmp")).unwrap(),
            "keep\n"
        );
        assert_eq!(dir_entries(&dir), ["todo.tmp", "todo.txt", "x.tmp"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn write_atomic_removes_its_temp_file_when_the_rename_fails() {
        let dir = symlink_scratch("tmpfail");
        // Renaming a file over a non-empty directory fails.
        let target = dir.join("todo.txt");
        std::fs::create_dir_all(target.join("child")).unwrap();
        assert!(write_atomic(&target, "new\n").is_err());
        assert_eq!(dir_entries(&dir), ["todo.txt"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn multibyte_whitespace_before_a_quoted_value_does_not_panic() {
        let t = parse_line("call\u{a0}note:\"hi there\"").unwrap();
        assert_eq!(t.clean_raw, "call");
        assert_eq!(t.notes, ["hi there"]);
        let t = parse_line("買い物\u{3000}メモ:\"牛乳\" 後で").unwrap();
        assert_eq!(t.clean_raw, "買い物\u{3000}後で");
        assert_eq!(body_only("buy\u{3000}note:\"x\" milk"), "buy milk");
    }

    #[test]
    fn single_line_spaces_out_control_characters_but_keeps_tabs() {
        assert!(matches!(
            single_line("plain\ttext"),
            Cow::Borrowed("plain\ttext")
        ));
        assert_eq!(single_line("buy milk\ncall mom"), "buy milk call mom");
        assert_eq!(single_line("a\r\nb"), "a  b");
        assert_eq!(
            single_line("x\u{1b}[2Jy\u{0}z\u{7f}w\u{85}v"),
            "x [2Jy z w v"
        );
    }

    #[test]
    fn serialize_eol_follows_the_files_line_ending() {
        assert_eq!(line_ending("a\r\nb\r\n"), "\r\n");
        assert_eq!(line_ending("a\nb\r\n"), "\n");
        assert_eq!(line_ending(""), "\n");
        assert_eq!(line_ending("no newline"), "\n");
        let tasks = parse_file("a\r\nb\r\n");
        assert_eq!(tasks[0].raw, "a");
        assert_eq!(serialize_eol(&tasks, "\r\n"), "a\r\nb\r\n");
    }

    #[test]
    fn unmark_done_reads_separators_like_the_parser() {
        for (raw, want) in [
            ("x  2026-05-05 2026-05-01 foo", "2026-05-01 foo"),
            ("x\t2026-05-05 2026-05-01 foo", "2026-05-01 foo"),
            ("x 2026-05-05\t2026-05-01 foo pri:B", "(B) 2026-05-01 foo"),
            ("x 2026-05-05 2026-05-01 foo", "2026-05-01 foo"),
        ] {
            let mut t = parse_line(raw).unwrap();
            t.unmark_done().unwrap();
            assert!(!t.done, "{raw}");
            assert_eq!(t.raw, want, "{raw}");
            assert_eq!(t.created_date.as_deref(), Some("2026-05-01"), "{raw}");
        }
    }

    #[test]
    fn unmark_done_keeps_a_lone_completion_date_as_the_body() {
        let mut t = parse_line("x 2026-05-05").unwrap();
        t.unmark_done().unwrap();
        assert!(!t.done);
        assert_eq!(t.raw, "2026-05-05");
    }

    #[test]
    fn set_priority_replaces_a_tab_separated_priority() {
        let mut t = parse_line("(A)\tfoo").unwrap();
        t.set_priority(Some('B')).unwrap();
        assert_eq!(t.raw, "(B) foo");
        assert_eq!(t.priority, Some('B'));

        let mut t = parse_line("(A)\tfoo").unwrap();
        t.set_priority(None).unwrap();
        assert_eq!(t.raw, "foo");
        assert_eq!(t.priority, None);

        let mut t = parse_line("(A)   2026-05-01 foo").unwrap();
        t.set_priority(Some('C')).unwrap();
        assert_eq!(t.raw, "(C) 2026-05-01 foo");
        assert_eq!(t.created_date.as_deref(), Some("2026-05-01"));
    }

    #[cfg(unix)]
    #[test]
    fn write_atomic_through_dangling_symlink_creates_target() {
        let dir = symlink_scratch("dangling");
        let target = dir.join("real.txt");
        let link = dir.join("done.txt");
        std::os::unix::fs::symlink(&target, &link).unwrap();

        write_atomic(&link, "x done\n").unwrap();

        assert!(link.is_symlink(), "link must survive the write");
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "x done\n");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn write_atomic_keeps_the_replaced_files_permissions() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let dir = symlink_scratch("mode");
        let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        // 0o700: a mode a freshly created file never gets (no x bits).
        let plain = dir.join("todo.txt");
        std::fs::write(&plain, "old\n").unwrap();
        std::fs::set_permissions(&plain, std::fs::Permissions::from_mode(0o700)).unwrap();
        write_atomic(&plain, "new\n").unwrap();
        assert_eq!(std::fs::read_to_string(&plain).unwrap(), "new\n");
        assert_eq!(mode(&plain), 0o700);

        // Through a symlink the link target's mode is the one kept.
        let target = dir.join("real.txt");
        let link = dir.join("done.txt");
        std::fs::write(&target, "old\n").unwrap();
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o700)).unwrap();
        symlink(&target, &link).unwrap();
        write_atomic(&link, "new\n").unwrap();
        assert!(link.is_symlink());
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "new\n");
        assert_eq!(mode(&target), 0o700);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn parse_line_empty_returns_err() {
        assert!(matches!(parse_line(""), Err(ParseError::Empty)));
        assert!(matches!(parse_line("   "), Err(ParseError::Empty)));
        assert!(matches!(parse_line("\n"), Err(ParseError::Empty)));
    }

    #[test]
    fn parse_line_simple_input_returns_ok() {
        assert!(parse_line("Hello").is_ok());
    }

    #[test]
    fn parse_error_displays_human_message() {
        assert_eq!(format!("{}", ParseError::Empty), "empty");
    }

    #[test]
    fn parses_line_starting_with_non_ascii_after_single_byte() {
        // Regression: `take_iso_date_prefix` used byte indexing (`&s[..10]`)
        // after a byte-length check, which panicked when byte 10 fell inside
        // a multi-byte UTF-8 character. Triggered by tasks like the one
        // below, where '2' is 1 byte and the following Cyrillic chars are
        // 2 bytes each, putting byte 10 inside 'с'.
        let t = parse_line("2Написать задачи на день due:2026-05-11 rec:+1d").unwrap();
        assert_eq!(t.created_date, None);
        assert_eq!(t.due.as_deref(), Some("2026-05-11"));
        assert_eq!(t.rec.as_deref(), Some("+1d"));
    }

    #[test]
    fn rejects_invalid_calendar_dates() {
        // `9999-99-99` is well-formed lexically but not a real date —
        // earlier versions accepted it and let the bogus value flow into
        // sort/grouping code as a string. The parser now refuses.
        let t = parse_line("9999-99-99 not a date").unwrap();
        assert_eq!(t.created_date, None);
        assert!(t.raw.starts_with("9999-99-99"));
    }

    #[test]
    fn parses_priority_and_dates() {
        let t = parse_line("(A) 2026-04-28 Call dentist @phone +health due:2026-05-08").unwrap();
        assert_eq!(t.priority, Some('A'));
        assert_eq!(t.created_date.as_deref(), Some("2026-04-28"));
        assert_eq!(t.due.as_deref(), Some("2026-05-08"));
        assert_eq!(t.projects, vec!["health"]);
        assert_eq!(t.contexts, vec!["phone"]);
        assert!(!t.done);
        assert_eq!(t.rec, None);
    }

    #[test]
    fn parses_due_with_time() {
        let t = parse_line("Standup due:2026-07-01T14:30 +work").unwrap();
        assert_eq!(t.due.as_deref(), Some("2026-07-01"));
        assert_eq!(t.due_time.as_deref(), Some("14:30"));
        assert_eq!(t.due_display().as_deref(), Some("2026-07-01 14:30"));
        assert_eq!(
            serialize_eol(&[t], "\n"),
            "Standup due:2026-07-01T14:30 +work\n"
        );

        let t = parse_line("Standup due:2026-07-01").unwrap();
        assert_eq!(t.due_time, None);
        assert_eq!(t.due_display().as_deref(), Some("2026-07-01"));
    }

    #[test]
    fn malformed_due_time_keeps_raw_value() {
        for v in [
            "2026-07-01T25:00",
            "2026-07-01T9:30",
            "2026-07-01T09:30:00",
            "2026-13-01T09:30",
            "2026-07-01T09-30",
        ] {
            let t = parse_line(&format!("a due:{v}")).unwrap();
            assert_eq!(t.due.as_deref(), Some(v));
            assert_eq!(t.due_time, None, "{v}");
        }
    }

    #[test]
    fn parses_rec_tag() {
        let t = parse_line("2026-05-09 Pay rent due:2026-05-15 rec:+1m").unwrap();
        assert_eq!(t.rec.as_deref(), Some("+1m"));
        assert_eq!(t.due.as_deref(), Some("2026-05-15"));
    }

    #[test]
    fn parses_absolute_threshold_tag() {
        let t = parse_line("2026-04-01 Renew passport t:2026-08-01 +personal").unwrap();
        assert_eq!(t.threshold.as_deref(), Some("2026-08-01"));
    }

    #[test]
    fn parses_relative_threshold_tag() {
        let t = parse_line("Pay rent due:2026-06-01 t:-3d +finance").unwrap();
        assert_eq!(t.threshold.as_deref(), Some("-3d"));
        assert_eq!(t.due.as_deref(), Some("2026-06-01"));
    }

    #[test]
    fn body_only_strips_threshold_token() {
        // The "no chip" rendering choice relies on body_only filtering `t:`
        // out via is_meta_token. Asserting it here so a future change to
        // is_valid_key can't regress this without an explicit test failure.
        assert_eq!(
            body_only("2026-04-01 Renew passport t:2026-08-01 +personal"),
            "Renew passport",
        );
        assert_eq!(
            body_only("Pay rent due:2026-06-01 t:-3d +finance"),
            "Pay rent",
        );
    }

    #[test]
    fn parses_completed() {
        let t = parse_line("x 2026-05-05 2026-05-01 Submit expense report +work @laptop").unwrap();
        assert!(t.done);
        assert_eq!(t.done_date.as_deref(), Some("2026-05-05"));
        assert_eq!(t.created_date.as_deref(), Some("2026-05-01"));
        assert_eq!(t.projects, vec!["work"]);
    }

    #[test]
    fn parses_all_sample_lines() {
        let parsed = parse_file(crate::sample::TODO_RAW);
        assert_eq!(parsed.len(), 19);
        let done = parsed.iter().filter(|t| t.done).count();
        assert_eq!(done, 3);
        let with_due = parsed.iter().filter(|t| t.due.is_some()).count();
        assert_eq!(with_due, 7);
        let with_rec = parsed.iter().filter(|t| t.rec.is_some()).count();
        assert_eq!(with_rec, 1);
        let with_threshold = parsed.iter().filter(|t| t.threshold.is_some()).count();
        assert_eq!(with_threshold, 1);
    }

    #[test]
    fn body_strips_metadata() {
        let raw = "(A) 2026-05-01 Hello world";
        assert_eq!(body_after_priority(raw), "Hello world");
        let raw2 = "x 2026-05-05 2026-05-01 Hello world";
        assert_eq!(body_after_priority(raw2), "Hello world");
    }

    #[test]
    fn body_only_drops_tags_and_kv_pairs() {
        // Plain description survives unchanged.
        assert_eq!(body_only("Hello world"), "Hello world");
        // Priority + creation date prefix are stripped, +project / @context /
        // due:... are filtered out, words collapse to single spaces.
        assert_eq!(
            body_only("(A) 2026-04-28 Call dentist @phone +health due:2026-05-08"),
            "Call dentist",
        );
        // Completed lines lose `x` + done date + creation date as well.
        assert_eq!(
            body_only("x 2026-05-05 2026-05-01 Submit expense report +work @laptop"),
            "Submit expense report",
        );
        // Sigils inside a word (not at the start of a token) are not tags
        // and must be preserved.
        assert_eq!(body_only("email a+b@example.com"), "email a+b@example.com");
        // Lone sigils with no name are not valid tags either.
        assert_eq!(body_only("type @ then context"), "type @ then context");
        // Unknown key:value tokens still drop — todo.txt treats any
        // alphanumeric `key:value` as an extension, so we mirror that.
        assert_eq!(body_only("backup id:abc-123 nightly"), "backup nightly");
    }

    #[test]
    fn body_only_keeps_urls() {
        // Regression: `https://…` split at the first `:` looks like a
        // `https` key:value pair, so a URL-only body copied with `yb`
        // came out empty. URLs (value starts with `//`) and paths are
        // body text, not metadata — same gate `metadata()` uses via
        // `is_tag_shaped_kv`.
        assert_eq!(body_only("https://example.com"), "https://example.com");
        assert_eq!(
            body_only("http://example.com/x?a=1"),
            "http://example.com/x?a=1"
        );
        assert_eq!(
            body_only("(A) 2026-04-28 See https://example.com @phone +work due:2026-05-08"),
            "See https://example.com",
        );
        assert_eq!(
            body_only("copy C:/logs/app.txt nightly"),
            "copy C:/logs/app.txt nightly"
        );
    }

    #[test]
    fn round_trip_preserves_raw() {
        let parsed = parse_file(crate::sample::TODO_RAW);
        let serialized = serialize_eol(&parsed, "\n");
        let reparsed = parse_file(&serialized);
        assert_eq!(parsed.len(), reparsed.len());
        for (a, b) in parsed.iter().zip(reparsed.iter()) {
            assert_eq!(a.raw, b.raw);
        }
    }

    #[test]
    fn myday_tag_parsed_and_round_trips() {
        let t = parse_line("(B) 2026-11-05 Practice sidecar @today myday:2026-11-16").unwrap();
        assert_eq!(t.myday.as_deref(), Some("2026-11-16"));
        // Unparsed storage keeps a malformed value intact through serialize.
        let bad = parse_line("Task myday:soon").unwrap();
        assert_eq!(bad.myday.as_deref(), Some("soon"));
        assert_eq!(serialize_eol(&[bad], "\n"), "Task myday:soon\n");
    }

    #[test]
    fn set_kv_replaces_existing_value_in_place() {
        let mut t = parse_line("Task alpha myday:2026-11-10 omega").unwrap();
        assert!(t.set_kv("myday", "2026-11-16").unwrap());
        assert_eq!(t.raw, "Task alpha myday:2026-11-16 omega");
        assert_eq!(t.myday.as_deref(), Some("2026-11-16"));
    }

    #[test]
    fn set_kv_appends_when_absent_and_is_idempotent() {
        let mut t = parse_line("Task alpha").unwrap();
        assert!(t.set_kv("myday", "2026-11-16").unwrap());
        assert_eq!(t.raw, "Task alpha myday:2026-11-16");
        assert!(!t.set_kv("myday", "2026-11-16").unwrap());
    }

    #[test]
    fn set_quoted_kv_keeps_spaces_in_position() {
        let mut t = parse_line("Pay rent due:2026-05-15 tail").unwrap();
        assert!(t.set_quoted_kv("fail", "bank  was down").unwrap());
        // Inner whitespace collapses like every other raw edit.
        assert_eq!(t.raw, "Pay rent due:2026-05-15 tail fail:\"bank was down\"");
        // The token is metadata, not body text.
        assert_eq!(body_only(&t.raw), "Pay rent tail");
        assert_eq!(
            t.metadata(),
            vec![("fail".to_string(), "bank was down".to_string())]
        );
    }

    #[test]
    fn set_quoted_kv_replaces_first_and_drops_duplicates() {
        let mut t = parse_line("a fail:\"old\" b fail:\"older\" c").unwrap();
        assert!(t.set_quoted_kv("fail", "new").unwrap());
        assert_eq!(t.raw, "a fail:\"new\" b c");
        assert!(!t.set_quoted_kv("fail", "new").unwrap());
    }

    #[test]
    fn set_quoted_kv_folds_delimiter_and_rejects_empty() {
        let mut t = parse_line("a").unwrap();
        assert!(t.set_quoted_kv("fail", "it said \"no\"").unwrap());
        assert_eq!(t.raw, "a fail:\"it said 'no'\"");
        assert!(matches!(
            t.set_quoted_kv("fail", "   "),
            Err(TagError::Invalid)
        ));
    }

    #[test]
    fn set_quoted_kv_ignores_key_prefix_inside_a_word() {
        // `myfail:"x"` is not a `fail:` token.
        let mut t = parse_line("a myfail:\"x\"").unwrap();
        assert!(t.set_quoted_kv("fail", "y").unwrap());
        assert_eq!(t.raw, "a myfail:\"x\" fail:\"y\"");
    }

    #[test]
    fn set_kv_collapses_duplicate_keys() {
        // Two `myday:` tokens would be ambiguous (`find_kv` is first-wins), so
        // the setter keeps one: the called value, at the first position.
        let mut t = parse_line("Task myday:2026-11-10 myday:2026-11-12").unwrap();
        assert!(t.set_kv("myday", "2026-11-16").unwrap());
        assert_eq!(t.raw, "Task myday:2026-11-16");
    }

    #[test]
    fn set_kv_rejects_whitespace_and_bad_keys() {
        let mut t = parse_line("Task").unwrap();
        assert!(matches!(
            t.set_kv("my day", "2026-11-16"),
            Err(TagError::Invalid)
        ));
        assert!(matches!(
            t.set_kv("myday", "2026 11 16"),
            Err(TagError::Invalid)
        ));
    }

    #[test]
    fn remove_kv_drops_every_occurrence() {
        let mut t = parse_line("Task myday:2026-11-10 keep myday:2026-11-12").unwrap();
        assert!(t.remove_kv("myday").unwrap());
        assert_eq!(t.raw, "Task keep");
        assert!(t.myday.is_none());
        assert!(!t.remove_kv("myday").unwrap());
    }

    #[test]
    fn metadata_lists_extension_tags_in_order() {
        let t = parse_line("Call dentist @phone +health uid:abc rec:+1w t:2026-05-01").unwrap();
        assert_eq!(
            t.metadata(),
            vec![
                ("uid".to_string(), "abc".to_string()),
                ("rec".to_string(), "+1w".to_string()),
                ("t".to_string(), "2026-05-01".to_string()),
            ]
        );
    }

    #[test]
    fn metadata_skips_due_and_quoted_note() {
        // `due` has its own detail row and a quoted `note` is already a bullet.
        let t = parse_line("Pay rent due:2026-05-15 note:\"see chart\" uid:9 naz:on").unwrap();
        assert_eq!(
            t.metadata(),
            vec![
                ("uid".to_string(), "9".to_string()),
                ("naz".to_string(), "on".to_string()),
            ]
        );
    }

    #[test]
    fn metadata_keeps_quoted_values_intact() {
        let t = parse_line("Deploy src:\"two words\" uid:1").unwrap();
        assert_eq!(
            t.metadata(),
            vec![
                ("src".to_string(), "two words".to_string()),
                ("uid".to_string(), "1".to_string()),
            ]
        );
    }

    #[test]
    fn metadata_ignores_prose_that_merely_has_a_colon() {
        // Times, paths, URLs and bare values are not tags.
        let t = parse_line("Standup 09:30 copy C:/logs uid:1 see https://x.dev/y").unwrap();
        assert_eq!(t.metadata(), vec![("uid".to_string(), "1".to_string())]);
    }

    #[test]
    fn metadata_first_occurrence_wins_case_insensitively() {
        let t = parse_line("Task uid:first UID:second").unwrap();
        assert_eq!(t.metadata(), vec![("uid".to_string(), "first".to_string())]);
    }

    #[test]
    fn metadata_strips_done_and_priority_prefixes() {
        let t = parse_line("x 2026-05-05 2026-05-01 (A) Submit report uid:7").unwrap();
        assert_eq!(t.metadata(), vec![("uid".to_string(), "7".to_string())]);
    }

    #[test]
    fn metadata_keeps_appearance_order_across_quoted_values() {
        // The quoted pass runs first but must not hoist its pair: the pane
        // shows keys in the order they appear on the line.
        let t = parse_line("Deploy uid:1 src:\"two words\" naz:on").unwrap();
        assert_eq!(
            t.metadata(),
            vec![
                ("uid".to_string(), "1".to_string()),
                ("src".to_string(), "two words".to_string()),
                ("naz".to_string(), "on".to_string()),
            ]
        );
    }

    #[test]
    fn metadata_empty_without_extension_tags() {
        let t = parse_line("(A) 2026-05-01 Call dentist +health @phone").unwrap();
        assert!(t.metadata().is_empty());
    }

    #[test]
    fn parses_id_and_every_p_value() {
        let t = parse_line("Pour foundation id:1 p:2 p:wall").unwrap();
        assert_eq!(t.id.as_deref(), Some("1"));
        assert_eq!(t.parents, vec!["2".to_string(), "wall".to_string()]);
    }

    #[test]
    fn next_in_cycle_walks_the_default_ring() {
        let ring = ['A', 'B', 'C'];
        assert_eq!(next_in_cycle(None, &ring), Some('A'));
        assert_eq!(next_in_cycle(Some('A'), &ring), Some('B'));
        assert_eq!(next_in_cycle(Some('B'), &ring), Some('C'));
        assert_eq!(next_in_cycle(Some('C'), &ring), None);
    }

    #[test]
    fn next_in_cycle_walks_a_custom_ring_in_order() {
        let ring = ['A', 'C', 'E'];
        assert_eq!(next_in_cycle(None, &ring), Some('A'));
        assert_eq!(next_in_cycle(Some('A'), &ring), Some('C'));
        assert_eq!(next_in_cycle(Some('C'), &ring), Some('E'));
        assert_eq!(next_in_cycle(Some('E'), &ring), None);
    }

    #[test]
    fn next_in_cycle_single_element_ring_toggles() {
        let ring = ['A'];
        assert_eq!(next_in_cycle(None, &ring), Some('A'));
        assert_eq!(next_in_cycle(Some('A'), &ring), None);
    }

    #[test]
    fn next_in_cycle_off_ring_priority_clears() {
        let ring = ['A', 'B', 'C'];
        assert_eq!(next_in_cycle(Some('Z'), &ring), None);
        assert_eq!(next_in_cycle(Some('B'), &['A', 'C']), None);
    }

    #[test]
    fn next_in_cycle_empty_ring_clears() {
        assert_eq!(next_in_cycle(Some('A'), &[]), None);
        assert_eq!(next_in_cycle(None, &[]), None);
    }
}
