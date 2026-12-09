use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::app::{App, DialogInputMode, Mode, View};
use crate::ui::dialog::draft_cursor_spans;

pub fn render(frame: &mut Frame, area: Rect, app: &App) {
    let theme = app.theme();
    let mut mode_label: std::borrow::Cow<'static, str> = match app.mode {
        Mode::Normal => "NORMAL".into(),
        Mode::Insert => match app.draft.input_mode() {
            DialogInputMode::Normal => "NORMAL",
            DialogInputMode::Insert => "INSERT",
        }
        .into(),
        Mode::Search => "SEARCH".into(),
        Mode::Visual => "VISUAL".into(),
        Mode::Help => "HELP".into(),
        Mode::Settings => "SETTINGS".into(),
        Mode::PromptProject => "PROJECT".into(),
        Mode::PromptContext => "CONTEXT".into(),
        Mode::PromptFailReason => "FAIL".into(),
        Mode::PickProject => "PICK +PROJECT".into(),
        Mode::PickContext => "PICK @CONTEXT".into(),
        Mode::PromptRenameProject => "RENAME +PROJECT".into(),
        Mode::PromptRenameContext => "RENAME @CONTEXT".into(),
        Mode::PickSavedFilter => "PICK FILTER".into(),
        Mode::PromptSaveFilter => "SAVE FILTER".into(),
        Mode::CommandPalette => "COMMAND".into(),
        Mode::Share => "SHARE".into(),
        Mode::PickTheme => "PICK THEME".into(),
        Mode::Welcome => "WELCOME".into(),
        Mode::PromptGithub => "GITHUB".into(),
    };
    if matches!(app.view, View::Archive) {
        // Only a plain Normal mode gets replaced by the view name. Otherwise
        // the mode is the more useful signal: typing `/` must keep showing
        // SEARCH, so the view is suffixed instead of hiding it.
        mode_label = if app.mode == Mode::Normal {
            "ARCHIVE".into()
        } else {
            format!("{mode_label} · ARCHIVE").into()
        };
    }
    if let Some(f) = app.flash_active() {
        mode_label = format!("{mode_label} · {f}").into();
    }

    let hint: std::borrow::Cow<'static, str> = match app.mode {
        Mode::Insert => match app.draft.input_mode() {
            DialogInputMode::Normal => {
                "h/l navigate · w/b/e word · i/a insert · Enter save · Esc cancel".into()
            }
            DialogInputMode::Insert => "Enter save · Esc normal".into(),
        },
        Mode::Visual => "space toggle · x complete · dd delete · Esc cancel".into(),
        Mode::Help => "? close help".into(),
        Mode::Settings => "Esc back".into(),
        // A pending bulk target means `c` / `+` was opened from Visual mode:
        // the hint names the selection size so the scope is unambiguous.
        Mode::PromptProject if app.pending_bulk_tag.is_some() => format!(
            "add +project to {} tasks · Enter save · Esc cancel",
            app.selection.len()
        )
        .into(),
        Mode::PromptContext if app.pending_bulk_tag.is_some() => format!(
            "add @context to {} tasks · Enter save · Esc cancel",
            app.selection.len()
        )
        .into(),
        Mode::PromptProject => "type +project name · Enter save · Esc cancel".into(),
        Mode::PromptContext => "type @context name · Enter toggle · Esc cancel".into(),
        Mode::PromptFailReason => "optional reason · Enter fail · Esc cancel".into(),
        Mode::PickProject => "j/k or ↑↓ cycle projects · r rename · Enter keep · Esc clear".into(),
        Mode::PickContext => "j/k or ↑↓ cycle contexts · r rename · Enter keep · Esc clear".into(),
        Mode::PickSavedFilter => "j/k or ↑↓ cycle filters · Enter keep · Esc revert".into(),
        Mode::PromptSaveFilter => "type a filter name · Enter save · Esc cancel".into(),
        Mode::CommandPalette => "type to filter · Enter run · Esc cancel".into(),
        Mode::Share => "scan the QR · any key dismisses".into(),
        Mode::Welcome => "c create ./todo.txt · s open sample · q quit".into(),
        Mode::PromptGithub => "issue number (123 or #123) · Enter save · Esc cancel".into(),
        _ => "j/k · n new · r reschedule · x done · / search · ? help · u undo · q quit".into(),
    };

    let mut right_parts = Vec::new();
    if matches!(app.view, View::Archive) {
        let visible = app.visible_indices().len();
        let total = app.archive().len();
        // Show the narrowing only while it narrows: an unfiltered archive
        // keeps the plain "{n} archived" wording.
        if visible == total {
            right_parts.push(format!("{total} archived"));
        } else {
            right_parts.push(format!("{visible}/{total} archived"));
        }
    } else {
        right_parts.push(format!("{} open", app.visible_indices().len()));
    }
    if !app.selection.is_empty() {
        right_parts.push(format!("{} selected", app.selection.len()));
    }
    right_parts.push(app.today().to_string());
    // Keep the status line compact; the full build version lives in Settings.
    right_parts.push(format!(
        "{} {}",
        env!("CARGO_PKG_NAME"),
        crate::version::BASE_VERSION
    ));
    // Track where the update suffix would slot in so we can paint it in the
    // accent color (the rest of the right text is dim).
    let update_suffix = app
        .update_available()
        .map(|tag| format!(" · ↑ {tag} (tuxedo update)"));
    let right_text = right_parts.join(" · ");

    // Append a chord indicator (e.g. " g…") so two-key sequences like gg/dd/fp
    // give visible feedback on the first press. Only shown while armed.
    let chord_suffix = app
        .chord
        .active()
        .map(|c| format!(" {c}…"))
        .unwrap_or_default();

    // Append a count indicator (e.g. " 12…") so the motion sequences like 12j/5G
    // give visible feedback when pressed. Only shown while active.
    let count_suffix = app
        .count
        .active()
        .map(|c| format!(" {c}…"))
        .unwrap_or_default();

    // Layout: mode chip on left, hint in middle, right text right-aligned.
    // The My Day view is reported in the filter sidebar (the `@today` row is
    // selected there), not as an extra chip here.
    // Count comes before chord since a count prefix is typed first (e.g.
    // `5gg`), matching the order keys are actually pressed.
    let chip_text = format!(" {mode_label}{count_suffix}{chord_suffix} ");
    let chip_w = chip_text.chars().count() as u16;
    let update_w = update_suffix
        .as_deref()
        .map(|s| s.chars().count() as u16)
        .unwrap_or(0);
    let right_w = right_text.chars().count() as u16 + update_w + 1;
    let middle_w = area.width.saturating_sub(chip_w).saturating_sub(right_w);

    let [chip_area, mid_area, right_area] = Layout::horizontal([
        Constraint::Length(chip_w),
        Constraint::Length(middle_w),
        Constraint::Length(right_w),
    ])
    .areas(area);

    let chip_bg = match app.mode {
        Mode::Normal => theme.mode_normal_bg(),
        Mode::Insert => match app.draft.input_mode() {
            DialogInputMode::Normal => theme.mode_normal_bg(),
            DialogInputMode::Insert => theme.mode_insert_bg(),
        },
        Mode::Search => theme.mode_search_bg(),
        Mode::Visual => theme.mode_visual_bg(),
        _ => theme.mode_bg,
    };
    let chip = Paragraph::new(Span::styled(
        chip_text,
        Style::default()
            .bg(chip_bg)
            .fg(theme.mode_fg)
            .add_modifier(Modifier::BOLD),
    ))
    .style(Style::default().bg(theme.statusbar));
    frame.render_widget(chip, chip_area);

    let mid_line = Line::from(vec![
        Span::raw("  "),
        Span::styled(hint, Style::default().fg(theme.status_fg)),
    ])
    .style(Style::default().bg(theme.statusbar));
    frame.render_widget(
        Paragraph::new(mid_line).style(Style::default().bg(theme.statusbar)),
        mid_area,
    );

    let right_line = if let Some(suffix) = update_suffix {
        Line::from(vec![
            Span::styled(right_text, Style::default().fg(theme.dim)),
            Span::styled(
                suffix,
                Style::default()
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(" ", Style::default().fg(theme.dim)),
        ])
        .style(Style::default().bg(theme.statusbar))
    } else {
        Line::from(Span::styled(
            format!("{right_text} "),
            Style::default().fg(theme.dim),
        ))
        .style(Style::default().bg(theme.statusbar))
    };
    frame.render_widget(
        Paragraph::new(right_line)
            .style(Style::default().bg(theme.statusbar))
            .right_aligned(),
        right_area,
    );
}

pub fn render_command_line(frame: &mut Frame, area: Rect, app: &App) {
    let theme = app.theme();
    let visible_count = app.visible_indices().len();
    let suggestion = format!("  {visible_count} matches · Enter accept · Esc cancel");
    let mut spans = vec![
        Span::raw(" "),
        Span::styled(
            "/",
            Style::default()
                .fg(theme.accent)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(" "),
    ];
    spans.extend(draft_cursor_spans(
        app.draft.text(),
        app.draft.cursor(),
        theme.fg,
        theme.bg,
    ));
    spans.push(Span::styled(suggestion, Style::default().fg(theme.dim)));
    let line = Line::from(spans).style(Style::default().bg(theme.bg));
    frame.render_widget(
        Paragraph::new(line).style(Style::default().bg(theme.bg)),
        area,
    );
}
