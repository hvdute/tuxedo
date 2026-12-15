use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

use crate::config::Config;
use crate::todo::{self, Task};

pub const DEFAULT_NOTES_SUBDIR: &str = "projects/tuxedo-tasks";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteTarget {
    pub rel: String,
    pub path: PathBuf,
    pub existed_in_task: bool,
}

/// Resolved note settings: base directory, generated-note subdirectory,
/// and optional custom template file. Built from [`Config`] by
/// [`settings_from_config`]; rebuilt on config hot-reload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteSettings {
    pub dir: PathBuf,
    pub subdir: String,
    pub template_path: Option<PathBuf>,
}

impl NoteSettings {
    /// Resolve from the process environment (`NOTES_DIR`, `HOME`).
    /// `config_dir` is the directory holding `config.toml`, used to
    /// resolve a relative `note_template` path.
    pub fn from_config(cfg: &Config, config_dir: Option<&Path>) -> Self {
        Self::resolve(
            cfg,
            config_dir,
            std::env::var_os("NOTES_DIR"),
            std::env::var_os("HOME"),
        )
    }

    fn resolve(
        cfg: &Config,
        config_dir: Option<&Path>,
        env_notes_dir: Option<OsString>,
        home: Option<OsString>,
    ) -> Self {
        let dir = notes_dir_from(
            cfg.notes_dir.as_deref(),
            env_notes_dir.as_deref(),
            home.as_deref(),
        );
        let subdir = cfg
            .notes_subdir
            .as_deref()
            .and_then(valid_subdir)
            .unwrap_or_else(|| DEFAULT_NOTES_SUBDIR.to_string());
        let template_path = cfg
            .note_template
            .as_deref()
            .and_then(|v| resolve_template_path(v, config_dir, home.as_deref()));
        Self {
            dir,
            subdir,
            template_path,
        }
    }
}

/// Resolve note settings from config plus explicit environment values.
/// Split out from [`NoteSettings::from_config`] so tests never mutate
/// process env.
pub fn settings_from_config(
    cfg: &Config,
    config_dir: Option<&Path>,
    env_notes_dir: Option<OsString>,
    home: Option<OsString>,
) -> NoteSettings {
    NoteSettings::resolve(cfg, config_dir, env_notes_dir, home)
}

fn notes_dir_from(
    configured: Option<&str>,
    env_notes_dir: Option<&std::ffi::OsStr>,
    home: Option<&std::ffi::OsStr>,
) -> PathBuf {
    if let Some(value) = configured.map(str::trim).filter(|s| !s.is_empty()) {
        return expand_tilde_with_home(value, home);
    }
    if let Some(value) = env_notes_dir.filter(|s| !s.is_empty()) {
        // Tilde-expand the env fallback too, matching the config path.
        return expand_tilde_with_home(&value.to_string_lossy(), home);
    }
    if let Some(home) = home {
        return PathBuf::from(home).join("notes");
    }
    PathBuf::from("notes")
}

pub fn notes_dir_from_config(configured: Option<&str>) -> PathBuf {
    notes_dir_from(
        configured,
        std::env::var_os("NOTES_DIR").as_deref(),
        std::env::var_os("HOME").as_deref(),
    )
}

/// A `notes_subdir` is usable only when relative and free of `..`
/// components; anything else falls back to the default.
fn valid_subdir(value: &str) -> Option<String> {
    let trimmed = value.trim().trim_end_matches('/');
    let trimmed = trimmed.strip_prefix("./").unwrap_or(trimmed);
    if trimmed.is_empty() {
        return None;
    }
    let path = Path::new(trimmed);
    if path.is_absolute()
        || path.components().any(|c| {
            matches!(
                c,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        return None;
    }
    Some(trimmed.to_string())
}

fn resolve_template_path(
    value: &str,
    config_dir: Option<&Path>,
    home: Option<&std::ffi::OsStr>,
) -> Option<PathBuf> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    let expanded = expand_tilde_with_home(value, home);
    if expanded.is_absolute() {
        Some(expanded)
    } else if let Some(dir) = config_dir {
        Some(dir.join(expanded))
    } else {
        Some(expanded)
    }
}

pub fn target_for_task(task: &Task, settings: &NoteSettings) -> NoteTarget {
    if let Some(rel) = note_rel_from_raw(&task.raw) {
        let path = path_for_rel(&settings.dir, &rel);
        return NoteTarget {
            rel,
            path,
            existed_in_task: true,
        };
    }

    let title = todo::body_only(&task.raw);
    let slug = slugify(if title.is_empty() { "task" } else { &title });
    let rel = format!("{}/{slug}.md", settings.subdir);
    let path = settings.dir.join(&rel);
    NoteTarget {
        rel,
        path,
        existed_in_task: false,
    }
}

/// The `note:<path>` token's path. An inline quoted note (`note:"…"`) is
/// text, not a path, and never names a note file.
pub fn note_rel_from_raw(raw: &str) -> Option<String> {
    raw.split_whitespace()
        .find_map(|token| {
            token
                .strip_prefix("note:")
                .filter(|v| !v.is_empty() && !v.starts_with('"'))
        })
        .map(str::to_string)
}

pub fn note_template(task: &Task) -> String {
    let title = todo::body_only(&task.raw);
    let title = if title.is_empty() { "Task" } else { &title };
    let mut out = String::new();
    out.push_str("# ");
    out.push_str(title);
    out.push_str("\n\n");
    out.push_str("## Metadata\n\n");
    out.push_str(&metadata_lines(task));
    out.push_str("\n## Task\n\n```todo.txt\n");
    out.push_str(&task.raw);
    out.push_str("\n```\n\n## My notes\n\n");
    out
}

/// The built-in template's Metadata lines, each ending in `\n`.
/// Empty when the task carries no metadata fields.
fn metadata_lines(task: &Task) -> String {
    let mut out = String::new();
    if let Some(priority) = task.priority {
        out.push_str(&format!("- Priority: {priority}\n"));
    }
    if let Some(created) = &task.created_date {
        out.push_str(&format!("- Created: {created}\n"));
    }
    if let Some(due) = task.due_display() {
        out.push_str(&format!("- Due: {due}\n"));
    }
    if !task.projects.is_empty() {
        out.push_str("- Projects: ");
        out.push_str(
            &task
                .projects
                .iter()
                .map(|p| format!("+{p}"))
                .collect::<Vec<_>>()
                .join(" "),
        );
        out.push('\n');
    }
    if !task.contexts.is_empty() {
        out.push_str("- Contexts: ");
        out.push_str(
            &task
                .contexts
                .iter()
                .map(|c| format!("@{c}"))
                .collect::<Vec<_>>()
                .join(" "),
        );
        out.push('\n');
    }
    for key in ["clickup", "clickup_status"] {
        if let Some(value) = kv_from_raw(&task.raw, key) {
            let label = match key {
                "clickup" => "ClickUp",
                "clickup_status" => "ClickUp status",
                _ => key,
            };
            out.push_str(&format!("- {label}: {value}\n"));
        }
    }
    if let Some(url) = first_url(&task.raw) {
        out.push_str(&format!("- URL: {url}\n"));
    }
    out
}

fn first_url(raw: &str) -> Option<&str> {
    raw.split_whitespace()
        .find(|token| token.starts_with("http://") || token.starts_with("https://"))
}

/// Render the body for a new note file. With no custom template this is
/// the built-in [`note_template`]. With `note_template` configured the
/// file is read fresh and `{{var}}` placeholders are substituted;
/// read errors and unknown/unclosed placeholders are `Err` so the
/// caller can abort creation before writing anything.
pub fn render_note(
    task: &Task,
    settings: &NoteSettings,
    target: &NoteTarget,
    today: &str,
) -> Result<String, String> {
    let Some(path) = &settings.template_path else {
        return Ok(note_template(task));
    };
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let vars = template_vars(task, target, today);
    substitute(&text, &vars)
}

fn template_vars(task: &Task, target: &NoteTarget, today: &str) -> Vec<(&'static str, String)> {
    let title = todo::body_only(&task.raw);
    let title = if title.is_empty() {
        "Task".to_string()
    } else {
        title
    };
    let slug = slugify(&title);
    vec![
        ("title", title),
        ("slug", slug),
        (
            "priority",
            task.priority.map(|p| p.to_string()).unwrap_or_default(),
        ),
        ("created", task.created_date.clone().unwrap_or_default()),
        ("due", task.due.clone().unwrap_or_default()),
        ("rec", task.rec.clone().unwrap_or_default()),
        ("threshold", task.threshold.clone().unwrap_or_default()),
        ("myday", task.myday.clone().unwrap_or_default()),
        (
            "projects",
            task.projects
                .iter()
                .map(|p| format!("+{p}"))
                .collect::<Vec<_>>()
                .join(" "),
        ),
        (
            "contexts",
            task.contexts
                .iter()
                .map(|c| format!("@{c}"))
                .collect::<Vec<_>>()
                .join(" "),
        ),
        ("raw", task.raw.clone()),
        ("today", today.to_string()),
        ("note_rel", target.rel.clone()),
        ("note_path", target.path.display().to_string()),
        ("url", first_url(&task.raw).unwrap_or_default().to_string()),
        (
            "clickup",
            kv_from_raw(&task.raw, "clickup").unwrap_or_default(),
        ),
        (
            "clickup_status",
            kv_from_raw(&task.raw, "clickup_status").unwrap_or_default(),
        ),
        ("metadata_lines", metadata_lines(task)),
    ]
}

/// Replace `{{name}}` placeholders (inner whitespace ignored) from
/// `vars`. Unknown names and an unclosed `{{` are errors; a lone `{`
/// is left alone.
fn substitute(template: &str, vars: &[(&str, String)]) -> Result<String, String> {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            return Err("unclosed {{ in note template".to_string());
        };
        let name = after[..end].trim();
        let Some((_, value)) = vars.iter().find(|(k, _)| *k == name) else {
            return Err(format!(
                "unknown placeholder {{{{{name}}}}} in note template"
            ));
        };
        out.push_str(value);
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    Ok(out)
}

fn expand_tilde_with_home(value: &str, home: Option<&std::ffi::OsStr>) -> PathBuf {
    if value == "~"
        && let Some(home) = home
    {
        return PathBuf::from(home);
    }
    if let Some(rest) = value.strip_prefix("~/")
        && let Some(home) = home
    {
        return PathBuf::from(home).join(rest);
    }
    PathBuf::from(value)
}

/// Expand a leading `~` / `~/` to `$HOME`.
pub fn expand_tilde(value: &str) -> PathBuf {
    if value == "~"
        && let Some(home) = std::env::var_os("HOME")
    {
        return PathBuf::from(home);
    }
    if let Some(rest) = value.strip_prefix("~/")
        && let Some(home) = std::env::var_os("HOME")
    {
        return PathBuf::from(home).join(rest);
    }
    PathBuf::from(value)
}

fn path_for_rel(notes_dir: &Path, rel: &str) -> PathBuf {
    let path = Path::new(rel);
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        notes_dir.join(path)
    }
}

fn kv_from_raw(raw: &str, key: &str) -> Option<String> {
    let prefix = format!("{key}:");
    raw.split_whitespace()
        .find_map(|token| token.strip_prefix(&prefix))
        .map(str::to_string)
        .filter(|s| !s.is_empty())
}

fn slugify(s: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for ch in s.chars() {
        let folded = fold_char(ch);
        for folded_ch in folded.chars() {
            if folded_ch.is_ascii_alphanumeric() {
                out.push(folded_ch.to_ascii_lowercase());
                last_dash = false;
            } else if !last_dash {
                out.push('-');
                last_dash = true;
            }
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "task".to_string()
    } else {
        trimmed
    }
}

fn fold_char(c: char) -> String {
    match c {
        'á' | 'à' | 'ã' | 'â' | 'ä' | 'Á' | 'À' | 'Ã' | 'Â' | 'Ä' => "a".into(),
        'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' | 'Ê' | 'Ë' => "e".into(),
        'í' | 'ì' | 'î' | 'ï' | 'Í' | 'Ì' | 'Î' | 'Ï' => "i".into(),
        'ó' | 'ò' | 'õ' | 'ô' | 'ö' | 'Ó' | 'Ò' | 'Õ' | 'Ô' | 'Ö' => "o".into(),
        'ú' | 'ù' | 'û' | 'ü' | 'Ú' | 'Ù' | 'Û' | 'Ü' => "u".into(),
        'ç' | 'Ç' => "c".into(),
        'ñ' | 'Ñ' => "n".into(),
        _ => c.to_string(),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::todo::parse_line;

    #[test]
    fn notes_dir_prefers_configured_value() {
        let dir = notes_dir_from_config(Some("/tmp/custom-notes"));
        assert_eq!(dir, PathBuf::from("/tmp/custom-notes"));
    }

    #[test]
    fn notes_dir_expands_configured_tilde() {
        let Some(home) = std::env::var_os("HOME") else {
            return;
        };
        let dir = notes_dir_from_config(Some("~/notes-work"));
        assert_eq!(dir, PathBuf::from(home).join("notes-work"));
    }

    fn settings(dir: &str) -> NoteSettings {
        NoteSettings {
            dir: PathBuf::from(dir),
            subdir: DEFAULT_NOTES_SUBDIR.to_string(),
            template_path: None,
        }
    }

    #[test]
    fn uses_existing_unquoted_note_token_relative_to_notes_dir() {
        let task = parse_line("Do thing +Proj @ctx note:projects/clickup-tasks/86abc.md").unwrap();
        let target = target_for_task(&task, &settings("/home/me/notes"));

        assert_eq!(target.rel, "projects/clickup-tasks/86abc.md");
        assert_eq!(
            target.path,
            PathBuf::from("/home/me/notes/projects/clickup-tasks/86abc.md")
        );
        assert!(target.existed_in_task);
    }

    #[test]
    fn inline_quoted_note_is_not_a_note_path() {
        let task = parse_line(r#"Call mom note:"ask about june""#).unwrap();
        assert_eq!(note_rel_from_raw(&task.raw), None);
        let target = target_for_task(&task, &settings("/home/me/notes"));
        assert!(!target.existed_in_task);
        assert_eq!(target.rel, "projects/tuxedo-tasks/call-mom.md");

        // A path token after an inline note still wins.
        let task = parse_line(r#"Call note:"hi" note:mom.md"#).unwrap();
        assert_eq!(note_rel_from_raw(&task.raw).as_deref(), Some("mom.md"));
    }

    #[test]
    fn creates_default_slug_path_when_task_has_no_note_token() {
        let task = parse_line("(A) 2026-06-25 Reformular relatório diário/eventos para Slack +Event_Graphs @charlie due:2026-06-30").unwrap();
        let target = target_for_task(&task, &settings("/home/me/notes"));

        assert_eq!(
            target.rel,
            "projects/tuxedo-tasks/reformular-relatorio-diario-eventos-para-slack.md"
        );
        assert_eq!(
            target.path,
            PathBuf::from(
                "/home/me/notes/projects/tuxedo-tasks/reformular-relatorio-diario-eventos-para-slack.md"
            )
        );
        assert!(!target.existed_in_task);
    }

    #[test]
    fn settings_prefer_config_then_env_then_home_notes() {
        let home = Some(OsString::from("/home/me"));
        let env = Some(OsString::from("/env/notes"));

        let cfg = Config {
            notes_dir: Some("/cfg/notes".into()),
            ..Config::default()
        };
        assert_eq!(
            settings_from_config(&cfg, None, env.clone(), home.clone()).dir,
            PathBuf::from("/cfg/notes")
        );

        let cfg = Config::default();
        assert_eq!(
            settings_from_config(&cfg, None, env.clone(), home.clone()).dir,
            PathBuf::from("/env/notes")
        );
        // Env values get the same tilde expansion as config values.
        let tilde_env = Some(OsString::from("~/env-notes"));
        assert_eq!(
            settings_from_config(&cfg, None, tilde_env, home.clone()).dir,
            PathBuf::from("/home/me/env-notes")
        );

        assert_eq!(
            settings_from_config(&cfg, None, None, home).dir,
            PathBuf::from("/home/me/notes")
        );
        assert_eq!(
            settings_from_config(&cfg, None, None, None).dir,
            PathBuf::from("notes")
        );
    }

    #[test]
    fn settings_subdir_defaults_and_rejects_unsafe_values() {
        let resolve = |subdir: Option<&str>| {
            let cfg = Config {
                notes_dir: Some("/notes".into()),
                notes_subdir: subdir.map(str::to_string),
                ..Config::default()
            };
            settings_from_config(&cfg, None, None, None).subdir
        };
        assert_eq!(resolve(None), DEFAULT_NOTES_SUBDIR);
        assert_eq!(resolve(Some("archive/tuxedo")), "archive/tuxedo");
        assert_eq!(resolve(Some("archive/tuxedo/")), "archive/tuxedo");
        assert_eq!(resolve(Some("/tmp/evil")), DEFAULT_NOTES_SUBDIR);
        assert_eq!(resolve(Some("../evil")), DEFAULT_NOTES_SUBDIR);
        assert_eq!(resolve(Some("a/../../evil")), DEFAULT_NOTES_SUBDIR);
        assert_eq!(resolve(Some("")), DEFAULT_NOTES_SUBDIR);
    }

    #[test]
    fn settings_template_path_expands_tilde_and_joins_config_dir() {
        let cfg = Config {
            note_template: Some("templates/note.md".into()),
            ..Config::default()
        };
        let s = settings_from_config(
            &cfg,
            Some(Path::new("/home/me/.config/tuxedo")),
            None,
            Some(OsString::from("/home/me")),
        );
        assert_eq!(
            s.template_path,
            Some(PathBuf::from("/home/me/.config/tuxedo/templates/note.md"))
        );

        let cfg = Config {
            note_template: Some("~/tpl.md".into()),
            ..Config::default()
        };
        let s = settings_from_config(
            &cfg,
            Some(Path::new("/unused")),
            None,
            Some(OsString::from("/home/me")),
        );
        assert_eq!(s.template_path, Some(PathBuf::from("/home/me/tpl.md")));

        let cfg = Config {
            note_template: Some("/abs/tpl.md".into()),
            ..Config::default()
        };
        let s = settings_from_config(&cfg, Some(Path::new("/unused")), None, None);
        assert_eq!(s.template_path, Some(PathBuf::from("/abs/tpl.md")));
    }

    #[test]
    fn custom_subdir_changes_generated_path() {
        let task = parse_line("Write PR summary +work").unwrap();
        let mut s = settings("/notes");
        s.subdir = "archive/tuxedo".to_string();
        let target = target_for_task(&task, &s);
        assert_eq!(target.rel, "archive/tuxedo/write-pr-summary.md");
        assert_eq!(
            target.path,
            PathBuf::from("/notes/archive/tuxedo/write-pr-summary.md")
        );
    }

    #[test]
    fn render_note_without_template_matches_builtin() {
        let task = parse_line(
            "(B) 2026-06-23 Flow +Proj @ctx due:2026-06-23 clickup:86x https://x.test/a",
        )
        .unwrap();
        let s = settings("/notes");
        let target = target_for_task(&task, &s);
        let rendered = render_note(&task, &s, &target, "2026-06-23").unwrap();
        assert_eq!(rendered, note_template(&task));
        assert!(rendered.contains("- URL: https://x.test/a\n"));
    }

    #[test]
    fn render_note_substitutes_custom_template() {
        let task = parse_line(
            "(B) 2026-06-23 Flow +Proj @ctx due:2026-06-23 clickup:86x clickup_status:open https://x.test/a",
        )
        .unwrap();
        let s = settings("/notes");
        let target = target_for_task(&task, &s);
        let vars = template_vars(&task, &target, "2026-06-24");
        let out = substitute(
            "# {{ title }} ({{slug}})\nP={{priority}} C={{created}} D={{due}} T={{today}}\n\
             {{projects}} {{contexts}} {{clickup}}/{{clickup_status}} {{url}}\n\
             rel={{note_rel}}\n{{metadata_lines}}raw={{raw}}",
            &vars,
        )
        .unwrap();
        // `body_only` keeps URLs as body text (see todo::body_only_keeps_urls),
        // so the URL is part of title/slug here; {{url}} still extracts it.
        assert!(out.starts_with(
            "# Flow https://x.test/a (flow-https-x-test-a)\nP=B C=2026-06-23 D=2026-06-23 T=2026-06-24\n"
        ));
        assert!(out.contains("+Proj @ctx 86x/open https://x.test/a\n"));
        assert!(out.contains("rel=projects/tuxedo-tasks/flow-https-x-test-a.md\n"));
        assert!(out.contains("- Priority: B\n"));
        assert!(out.contains("- ClickUp status: open\n"));
        assert!(out.ends_with(&format!("raw={}", task.raw)));
    }

    #[test]
    fn shipped_example_template_renders_builtin_output() {
        let example = include_str!("../docs/notes/example-template.md");
        for raw in [
            "(B) 2026-06-23 Flow +Proj @ctx due:2026-06-23 clickup:86x https://x.test/a",
            "Bare task",
        ] {
            let task = parse_line(raw).unwrap();
            let s = settings("/notes");
            let target = target_for_task(&task, &s);
            let vars = template_vars(&task, &target, "2026-06-23");
            assert_eq!(
                substitute(example, &vars).unwrap(),
                note_template(&task),
                "example template diverged for {raw:?}"
            );
        }
    }

    #[test]
    fn substitute_missing_optional_is_empty_and_unknown_is_error() {
        let vars: Vec<(&str, String)> = vec![("title", "Flow".to_string())];
        assert_eq!(
            substitute("[{{missing_var}}]", &vars).unwrap_err(),
            "unknown placeholder {{missing_var}} in note template"
        );
        assert_eq!(
            substitute("{{ title", &vars).unwrap_err(),
            "unclosed {{ in note template"
        );
        // Known-but-empty values and lone braces pass through.
        let vars: Vec<(&str, String)> = vec![("due", String::new())];
        assert_eq!(
            substitute("a { b } {{due}} c", &vars).unwrap(),
            "a { b }  c"
        );
    }

    #[test]
    fn render_note_missing_template_file_is_error() {
        let task = parse_line("Flow").unwrap();
        let mut s = settings("/notes");
        s.template_path = Some(PathBuf::from("/nonexistent-tuxedo-test/note-template.md"));
        let target = target_for_task(&task, &s);
        let err = render_note(&task, &s, &target, "2026-06-23").unwrap_err();
        assert!(
            err.starts_with("cannot read /nonexistent-tuxedo-test/note-template.md:"),
            "{err}"
        );
    }

    #[test]
    fn template_contains_title_metadata_and_preserved_notes_section() {
        let task = parse_line(
            "(B) Flow +EstudoViabilidade @charlie @clickup due:2026-06-23 clickup:86ahz8gcg",
        )
        .unwrap();
        let rendered = note_template(&task);

        assert!(rendered.starts_with("# Flow\n"));
        assert!(rendered.contains("- Priority: B\n"));
        assert!(rendered.contains("- Due: 2026-06-23\n"));
        assert!(rendered.contains("- Projects: +EstudoViabilidade\n"));
        assert!(rendered.contains("- Contexts: @charlie @clickup\n"));
        assert!(rendered.contains("- ClickUp: 86ahz8gcg\n"));
        assert!(rendered.contains("## My notes\n\n"));
    }
}
