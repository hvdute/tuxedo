use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::app::{App, Filter, FilterTarget, View, ordered_unique, ordered_unique_any};
use crate::core::filter;
use crate::theme::{InkStyle, Theme};

pub fn render(frame: &mut Frame, area: Rect, app: &App) {
    let theme = app.theme();
    super::fill_bg(frame, area, Style::default().bg(theme.panel.color));
    app.filters_rect.set(area);

    // Count from the view's own source: `+project` / `@context` rows over
    // `done.txt` must list what the archive actually holds. The archive is
    // all-done, so it needs the done-inclusive tally.
    let source = app.filter_source();
    let archive = app.view() == View::Archive;
    let projects = if archive {
        ordered_unique_any(source, |t| &t.projects)
    } else {
        ordered_unique(source, |t| &t.projects)
    };
    let mut contexts = if archive {
        ordered_unique_any(source, |t| &t.contexts)
    } else {
        ordered_unique(source, |t| &t.contexts)
    };
    // Failure is recorded on completion, so the live tally above would drop
    // `@failed` as soon as `X` writes it. Fold in the done-inclusive row.
    filter::ensure_failed_row(source, &mut contexts);
    // My Day membership is a `myday:` value, not a `@today` tag, so a
    // hand-edited line can be on today's list without the context. Inject the
    // row anyway: the sidebar is where "which view am I in" is answered, and a
    // selected row is only meaningful if it's visible. The archive ignores
    // My Day entirely, so it gets no row.
    if !archive {
        let my_day_count = app
            .tasks()
            .iter()
            .filter(|t| !t.done && t.myday.as_deref() == Some(app.today()))
            .count();
        ensure_today_row(&mut contexts, app.filter.my_day, my_day_count);
    }

    let mut lines: Vec<Line> = Vec::new();
    let mut row_index: Vec<(usize, FilterTarget)> = Vec::new();
    lines.push(line_pad(
        theme,
        vec![Span::styled(
            " FILTERS",
            Style::default().ink(theme.dim).add_modifier(Modifier::BOLD),
        )],
    ));
    lines.push(line_pad(theme, vec![Span::raw(" ")]));
    lines.push(line_pad(
        theme,
        vec![Span::styled(
            " PROJECTS",
            Style::default()
                .ink(theme.filters_projects_heading())
                .add_modifier(Modifier::BOLD),
        )],
    ));
    if projects.is_empty() {
        lines.push(hint_row(theme, "+project", theme.project.color));
    } else {
        for (name, count) in &projects {
            let active = app.filter.project.as_deref() == Some(name.as_str());
            row_index.push((lines.len(), FilterTarget::Project(name.clone())));
            lines.push(filter_row(
                theme,
                "+",
                name,
                *count,
                active,
                theme.project.color,
            ));
        }
    }
    lines.push(line_pad(theme, vec![Span::raw(" ")]));
    lines.push(line_pad(
        theme,
        vec![Span::styled(
            " CONTEXTS",
            Style::default()
                .ink(theme.filters_contexts_heading())
                .add_modifier(Modifier::BOLD),
        )],
    ));
    if contexts.is_empty() {
        lines.push(hint_row(theme, "@context", theme.context.color));
    } else {
        for (name, count) in &contexts {
            let active = context_is_active(app.filter(), name);
            row_index.push((lines.len(), FilterTarget::Context(name.clone())));
            lines.push(filter_row(
                theme,
                "@",
                name,
                *count,
                active,
                theme.context.color,
            ));
        }
    }

    let saved = app.saved_filters();
    if !saved.is_empty() {
        lines.push(line_pad(theme, vec![Span::raw(" ")]));
        lines.push(line_pad(
            theme,
            vec![Span::styled(
                " SAVED",
                Style::default()
                    .ink(theme.filters_saved_heading())
                    .add_modifier(Modifier::BOLD),
            )],
        ));
        let today = app.today();
        let default_filter = Filter::default();
        for f in saved {
            let active = app.filter().search == f.query;
            // Same predicate the list view uses, so a saved `due:` query
            // counts by date range instead of its own literal text.
            let needle = filter::resolve_needle(&f.query, today);
            let count = app
                .filter_source()
                .iter()
                .filter(|t| {
                    (archive || !t.done)
                        && filter::passes_user_filter(t, &default_filter, Some(&needle))
                })
                .count();
            lines.push(filter_row(
                theme,
                "",
                &f.name,
                count,
                active,
                theme.filters_saved().color,
            ));
        }
    }

    app.filters_row_index.replace(row_index);

    let para = Paragraph::new(lines).style(Style::default().bg(theme.panel.color).ink(theme.fg));
    frame.render_widget(para, area);
}

/// True when a context row renders as selected: it is the explicit `@context`
/// filter, or it is `@today` while the My Day view is on. My Day is a view of
/// `@today`, so the sidebar shows it selected instead of a separate banner.
fn context_is_active(filter: &Filter, name: &str) -> bool {
    filter.context.as_deref() == Some(name) || (filter.my_day && name == "today")
}

/// Add a `@today` row (with `count` tasks) when My Day is active but no task
/// currently carries the context.
fn ensure_today_row(contexts: &mut Vec<(String, usize)>, my_day: bool, count: usize) {
    if my_day && !contexts.iter().any(|(name, _)| name == "today") {
        contexts.push(("today".to_string(), count));
    }
}

fn filter_row<'a>(
    theme: &Theme,
    sigil: &str,
    name: &'a str,
    count: usize,
    active: bool,
    sigil_color: ratatui::style::Color,
) -> Line<'a> {
    let bg = if active { theme.selected } else { theme.panel };
    let prefix = if active { "▸ " } else { "  " };
    let mut padded = format!("{}{}", sigil, name);
    if padded.chars().count() < 16 {
        let pad = 16 - padded.chars().count();
        padded.push_str(&" ".repeat(pad));
    }
    Line::from(vec![
        Span::raw(" "),
        Span::styled(
            prefix.to_string(),
            Style::default().ink(theme.filters_marker()),
        ),
        Span::styled(padded, Style::default().fg(sigil_color)),
        Span::styled(format!("{:>3}", count), Style::default().ink(theme.dim)),
    ])
    .style(Style::default().bg(bg.color))
}

fn hint_row<'a>(theme: &Theme, token: &'a str, token_color: ratatui::style::Color) -> Line<'a> {
    Line::from(vec![
        Span::raw("   "),
        Span::styled("tag with ", Style::default().ink(theme.dim)),
        Span::styled(token, Style::default().fg(token_color)),
    ])
    .style(Style::default().bg(theme.panel.color))
}

fn line_pad<'a>(theme: &Theme, spans: Vec<Span<'a>>) -> Line<'a> {
    Line::from(spans).style(Style::default().bg(theme.panel.color))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn filter(context: Option<&str>, my_day: bool) -> Filter {
        Filter {
            context: context.map(String::from),
            my_day,
            ..Filter::default()
        }
    }

    #[test]
    fn my_day_selects_the_today_context_row() {
        assert!(context_is_active(&filter(None, true), "today"));
        assert!(!context_is_active(&filter(None, true), "home"));
        assert!(!context_is_active(&filter(None, false), "today"));
    }

    #[test]
    fn explicit_context_filter_still_selects_its_row_alongside_my_day() {
        assert!(context_is_active(&filter(Some("home"), true), "home"));
        assert!(context_is_active(&filter(Some("home"), true), "today"));
        assert!(!context_is_active(&filter(Some("home"), true), "work"));
    }

    #[test]
    fn today_row_is_injected_only_when_missing_and_my_day_is_on() {
        let mut contexts = vec![("home".to_string(), 3)];
        ensure_today_row(&mut contexts, false, 2);
        assert_eq!(contexts, vec![("home".to_string(), 3)]);

        ensure_today_row(&mut contexts, true, 2);
        assert_eq!(
            contexts,
            vec![("home".to_string(), 3), ("today".to_string(), 2)]
        );

        // Already present: no duplicate row, count untouched.
        ensure_today_row(&mut contexts, true, 99);
        assert_eq!(contexts.len(), 2);
        assert_eq!(contexts[1].1, 2);
    }
}
