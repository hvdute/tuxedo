use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::app::{App, Filter, FilterSection, FilterTarget, Mode, View, pick_filter_matches};
use crate::core::filter;
use crate::theme::{InkStyle, Theme};

pub fn render(frame: &mut Frame, area: Rect, app: &App) {
    let theme = app.theme();
    super::fill_bg(frame, area, Style::default().bg(theme.panel.color));
    app.filters_rect.set(area);

    // Archive view lists done.txt's tags: its filter narrows done.txt.
    // Counted once per change, not per frame; see `App::sidebar_tally`.
    let tally = app.sidebar_tally();
    let projects = tally.projects.clone();
    let saved_counts = tally.saved.clone();
    let mut contexts = tally.contexts.clone();
    drop(tally);
    // Fork: failure is recorded on completion, so the live tally drops
    // `@failed` the instant `X` writes it; fold the done-inclusive row in.
    // My Day membership is a `myday:` value, not an `@today` tag, and the
    // sidebar has no My Day section (the `M` view and the header's
    // `filter:MY DAY` label report it; the archive ignores My Day).
    let archive = app.view() == View::Archive;
    filter::ensure_failed_row(
        if archive {
            app.archive().tasks()
        } else {
            app.tasks()
        },
        &mut contexts,
    );

    // Line of the picker preview row, when a picker is open: the viewport
    // scrolls to keep it visible (see the `keep_cursor_visible` call below).
    // `None` outside the pickers, where the previous offset sticks.
    let mut cursor_line: Option<usize> = None;
    let mut lines: Vec<Line> = Vec::new();
    let mut row_index: Vec<(usize, FilterTarget)> = Vec::new();
    lines.push(line_pad(
        theme,
        vec![Span::styled(
            " FILTERS",
            Style::default().ink(theme.dim).add_modifier(Modifier::BOLD),
        )],
    ));
    for section in &app.prefs.filter_sections {
        match section {
            FilterSection::Projects => {
                lines.push(line_pad(theme, vec![Span::raw(" ")]));
                lines.push(heading(
                    theme,
                    &section_label(" PROJECTS", app, Mode::PickProject),
                    theme.filters_projects_heading(),
                ));
                if projects.is_empty() {
                    lines.push(hint_row(theme, "+project", theme.project.color));
                } else {
                    let mut shown = 0;
                    for (name, count) in &projects {
                        if app.mode == Mode::PickProject
                            && !pick_filter_matches(name, app.pick_filter())
                        {
                            continue;
                        }
                        shown += 1;
                        if app.mode == Mode::PickProject
                            && app.pick_current() == Some(name.as_str())
                        {
                            cursor_line = Some(lines.len());
                        }
                        let active = app.filter.projects.contains(name);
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
                    if shown == 0 {
                        lines.push(no_match_row(theme));
                    }
                }
            }
            FilterSection::Contexts => {
                lines.push(line_pad(theme, vec![Span::raw(" ")]));
                lines.push(heading(
                    theme,
                    &section_label(" CONTEXTS", app, Mode::PickContext),
                    theme.filters_contexts_heading(),
                ));
                if contexts.is_empty() {
                    lines.push(hint_row(theme, "@context", theme.context.color));
                } else {
                    let mut shown = 0;
                    for (name, count) in &contexts {
                        if app.mode == Mode::PickContext
                            && !pick_filter_matches(name, app.pick_filter())
                        {
                            continue;
                        }
                        shown += 1;
                        if app.mode == Mode::PickContext
                            && app.pick_current() == Some(name.as_str())
                        {
                            cursor_line = Some(lines.len());
                        }
                        let active = app.filter.contexts.contains(name);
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
                    if shown == 0 {
                        lines.push(no_match_row(theme));
                    }
                }
            }
            FilterSection::Statuses => {
                // Board order, literal tags only — the same values `fm`
                // cycles. Hidden until some task carries a `status:` tag.
                let statuses = app.view_status_counts();
                if statuses.is_empty() {
                    continue;
                }
                lines.push(line_pad(theme, vec![Span::raw(" ")]));
                lines.push(heading(
                    theme,
                    &section_label(" STATUSES", app, Mode::PickStatus),
                    theme.accent,
                ));
                let mut shown = 0;
                for (name, count) in statuses {
                    if app.mode == Mode::PickStatus && !pick_filter_matches(name, app.pick_filter())
                    {
                        continue;
                    }
                    shown += 1;
                    if app.mode == Mode::PickStatus && app.pick_current() == Some(name) {
                        cursor_line = Some(lines.len());
                    }
                    let active = app.filter.statuses.iter().any(|s| s == name);
                    row_index.push((lines.len(), FilterTarget::Status(name.to_string())));
                    lines.push(filter_row(
                        theme,
                        "",
                        name,
                        count,
                        active,
                        theme.accent.color,
                    ));
                }
                if shown == 0 {
                    lines.push(no_match_row(theme));
                }
            }
            FilterSection::Saved => {
                // Saved filters can't be picked in the archive, so hide them there.
                let saved = app.saved_filters();
                if saved.is_empty() || app.view() != View::List {
                    continue;
                }
                lines.push(line_pad(theme, vec![Span::raw(" ")]));
                lines.push(heading(
                    theme,
                    &section_label(" SAVED", app, Mode::PickSavedFilter),
                    theme.filters_saved_heading(),
                ));
                let mut shown = 0;
                for (idx, (f, &count)) in saved.iter().zip(&saved_counts).enumerate() {
                    if app.mode == Mode::PickSavedFilter
                        && !pick_filter_matches(&f.name, app.pick_filter())
                    {
                        continue;
                    }
                    shown += 1;
                    if app.mode == Mode::PickSavedFilter && idx == app.saved_pick_idx() {
                        cursor_line = Some(lines.len());
                    }
                    let active = app.filter().search == f.query;
                    lines.push(filter_row(
                        theme,
                        "",
                        &f.name,
                        count,
                        active,
                        theme.filters_saved().color,
                    ));
                }
                if shown == 0 {
                    lines.push(no_match_row(theme));
                }
            }
            FilterSection::History => {
                // Fork: past filter-input entries: its own section so they never
                // mix with the task-derived rows above. Hidden while empty.
                let entries: Vec<String> =
                    app.filter_history().entries().map(str::to_string).collect();
                if entries.is_empty() {
                    continue;
                }
                lines.push(line_pad(theme, vec![Span::raw(" ")]));
                lines.push(heading(theme, " HISTORY", theme.filters_history_heading()));
                let today = app.today();
                let default_filter = Filter::default();
                let active_search = app.filter().search.clone();
                let mut shown = 0;
                for entry in entries {
                    // While a picker narrows the sidebar with `/`, history
                    // rows follow the same substring match as the tag rows.
                    if app.pick_filtering() && !pick_filter_matches(&entry, app.pick_filter()) {
                        continue;
                    }
                    shown += 1;
                    let needle = filter::resolve_needle(&entry, today, app.prefs.search_mode);
                    let count = app
                        .view_tasks()
                        .iter()
                        .filter(|t| {
                            (archive || !t.done)
                                && filter::passes_user_filter(t, &default_filter, Some(&needle))
                        })
                        .count();
                    let active = active_search == entry;
                    row_index.push((lines.len(), FilterTarget::History(entry.clone())));
                    lines.push(filter_row(
                        theme,
                        "",
                        &entry,
                        count,
                        active,
                        theme.filters_history().color,
                    ));
                }
                if shown == 0 {
                    lines.push(no_match_row(theme));
                }
            }
        }
    }

    app.filters_row_index.replace(row_index);

    // Keep the picker preview on screen: stepping `j`/`k` through a list
    // longer than the terminal scrolls the sidebar with it instead of
    // stranding the highlighted row below the fold. Outside a picker there
    // is no cursor row, so the previous offset sticks (clamped to fit).
    let scroll = super::keep_cursor_visible(
        app.filters_scroll(),
        cursor_line,
        None,
        area.height,
        lines.len(),
    );
    app.set_filters_scroll(scroll);

    let para = Paragraph::new(lines)
        .style(Style::default().bg(theme.panel.color).ink(theme.fg))
        .scroll((scroll, 0));
    frame.render_widget(para, area);
}

/// Sidebar heading for a section, with ` /filter` appended while that
/// section's picker is being text-filtered (`/` in `fp`/`fc`/`fm`/`ff`), so
/// the narrowing in effect is visible where the rows disappear.
fn section_label(label: &str, app: &App, picker: Mode) -> String {
    if app.mode == picker && app.pick_filtering() {
        format!("{label} /{}", app.pick_filter())
    } else {
        label.to_string()
    }
}

fn no_match_row(theme: &Theme) -> Line<'static> {
    line_pad(
        theme,
        vec![Span::styled(
            "   no matches",
            Style::default().ink(theme.dim),
        )],
    )
}

fn filter_row(
    theme: &Theme,
    sigil: &str,
    name: &str,
    count: usize,
    active: bool,
    sigil_color: ratatui::style::Color,
) -> Line<'static> {
    let bg = if active { theme.selected } else { theme.panel };
    let prefix = if active { "▸ " } else { "  " };
    let mut padded = format!("{}{}", sigil, name);
    // Pad by display columns so wide (CJK) names keep the count aligned.
    let width = super::display_width(&padded);
    if width < 16 {
        padded.push_str(&" ".repeat(16 - width));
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

fn heading(theme: &Theme, label: &str, ink: crate::theme::Ink) -> Line<'static> {
    line_pad(
        theme,
        vec![Span::styled(
            label.to_string(),
            Style::default().ink(ink).add_modifier(Modifier::BOLD),
        )],
    )
}

fn line_pad<'a>(theme: &Theme, spans: Vec<Span<'a>>) -> Line<'a> {
    Line::from(spans).style(Style::default().bg(theme.panel.color))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn sidebar_lines(app: &App, height: u16) -> Vec<String> {
        use ratatui::{Terminal, backend::TestBackend};
        let mut terminal = Terminal::new(TestBackend::new(60, height)).expect("terminal");
        terminal.draw(|f| crate::ui::draw(f, app)).expect("draw");
        let buf = terminal.backend().buffer().clone();
        (0..buf.area.height)
            .map(|y| {
                (0..26)
                    .map(|x| buf[(x, y)].symbol().to_string())
                    .collect::<String>()
            })
            .collect()
    }

    #[test]
    fn picker_preview_below_the_fold_scrolls_the_sidebar() {
        use crate::app::test_support::build_app;
        let raw: String = (1..=12)
            .map(|i| format!("task{i} +proj{i:02} @ctx{i:02}\n"))
            .collect();
        let mut app = build_app(&raw);
        app.enter_pick_context();
        for _ in 0..11 {
            app.pick_step(true);
        }
        assert_eq!(app.filter().contexts, ["ctx12"]);
        // A 12-row terminal shows only 11 sidebar rows: every +proj row
        // plus the CONTEXTS heading already push @ctx12 below the fold.
        let lines = sidebar_lines(&app, 12);
        let row = lines
            .iter()
            .position(|l| l.contains("ctx12"))
            .expect("previewed context must be scrolled into view");
        assert_eq!(
            app.filter_target_at(3, row as u16),
            Some(FilterTarget::Context("ctx12".into())),
            "a click on the scrolled-to row must hit that context"
        );
    }

    #[test]
    fn slash_filter_hides_non_matching_context_rows_only() {
        use crate::app::test_support::build_app;
        let raw: String = (1..=12)
            .map(|i| format!("task{i} +proj{i:02} @ctx{i:02}\n"))
            .collect();
        let mut app = build_app(&raw);
        app.enter_pick_context();
        app.begin_pick_filter();
        for ch in "ctx1".chars() {
            app.pick_filter_push(ch);
        }
        let lines = sidebar_lines(&app, 30);
        assert!(
            lines.iter().any(|l| l.contains("CONTEXTS /ctx1")),
            "heading shows the active filter: {lines:?}"
        );
        assert!(lines.iter().any(|l| l.contains("@ctx10")));
        assert!(
            !lines.iter().any(|l| l.contains("@ctx02")),
            "non-matching contexts are hidden while filtering"
        );
        assert!(
            lines.iter().any(|l| l.contains("+proj02")),
            "other sections stay unfiltered"
        );
        assert_eq!(app.filters_scroll(), 0, "content fits: no scroll");
    }

    #[test]
    fn history_section_lists_filter_entries_separately() {
        use crate::app::test_support::build_app;
        let mut app = build_app("alpha +work\nbeta +home\n");
        let lines = sidebar_lines(&app, 40);
        assert!(
            !lines.iter().any(|l| l.contains("HISTORY")),
            "no HISTORY section while the history is empty: {lines:?}"
        );

        app.record_filter_history("+work");
        app.record_filter_history("@phone");
        let lines = sidebar_lines(&app, 40);
        let heading = lines
            .iter()
            .position(|l| l.contains("HISTORY"))
            .expect("HISTORY heading renders once an entry exists");
        let row = lines
            .iter()
            .skip(heading)
            .position(|l| l.contains("@phone"))
            .map(|i| i + heading)
            .expect("history entry renders under HISTORY");
        // The entry is its own row, clickable and mapped to History, and it
        // sits below the task-derived PROJECTS/CONTEXTS rows.
        assert_eq!(
            app.filter_target_at(3, row as u16),
            Some(FilterTarget::History("@phone".into()))
        );
        assert!(
            lines[..heading].iter().any(|l| l.contains("+work")),
            "project rows stay above the separate HISTORY section: {lines:?}"
        );
    }

    #[test]
    fn history_row_click_applies_the_search() {
        use crate::app::test_support::build_app;
        let mut app = build_app("alpha +work\nbeta +home\n");
        app.record_filter_history("+home");
        app.toggle_filter_target(FilterTarget::History("+home".into()));
        assert_eq!(app.filter().search, "+home");
        assert_eq!(app.visible_indices().len(), 1);
    }

    #[test]
    fn sidebar_has_no_my_day_section() {
        use crate::app::test_support::build_app;
        // build_app's "today" is 2026-05-06, so this task is on today's list:
        // My Day membership is reported by the `M` view/header, not a sidebar
        // section, so no MY DAY heading (or synthetic today row) renders.
        let app = build_app("a myday:2026-05-06\nb\n");
        let lines = sidebar_lines(&app, 30);
        assert!(
            !lines.iter().any(|l| l.contains("MY DAY")),
            "no MY DAY section in the sidebar: {lines:?}"
        );
    }

    #[test]
    fn rows_pad_by_display_width() {
        let color = crate::theme::MUTED.project.color;
        let ascii = super::filter_row(&crate::theme::MUTED, "+", "ab", 3, false, color);
        let wide = super::filter_row(&crate::theme::MUTED, "+", "研究", 3, false, color);
        assert_eq!(wide.width(), ascii.width());
        // Nine CJK glyphs (18 columns) still leave the count inside the
        // 26-column pane.
        let long = super::filter_row(
            &crate::theme::MUTED,
            "+",
            "研究计划资料整理库",
            3,
            false,
            color,
        );
        assert!(long.width() <= 26, "count pushed off the pane");
    }
}
