use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::app::{Filter, View};
use crate::theme::{InkStyle, Theme};

/// Build the human-readable filter chip shown in the header. Project,
/// context, and search combine as AND'd filters, so every active one must
/// appear in the label. `None` when no filter is active.
///
/// `view` affects only the My Day part: the archive ignores My Day
/// membership, so claiming `MY DAY` there would describe a filter that is not
/// narrowing anything.
pub fn filter_label(filter: &Filter, view: View) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    if filter.my_day && view != View::Archive {
        parts.push("MY DAY".to_string());
    }
    if let Some(p) = &filter.project {
        parts.push(format!("+{p}"));
    }
    if let Some(c) = &filter.context {
        parts.push(format!("@{c}"));
    }
    if !filter.search.is_empty() {
        parts.push(format!("/{}", filter.search));
    }
    (!parts.is_empty()).then(|| parts.join(" "))
}

/// Inputs for the top-of-screen header bar. Grouped into a struct so call
/// sites pass labelled fields instead of positional `&str` args (which were
/// trivially swappable — `title` and `file` have the same type).
pub struct HeaderProps<'a> {
    pub title: Option<&'a str>,
    // pub file: &'a str,
    pub count: usize,
    pub sort: &'a str,
    pub filter: Option<&'a str>,
}

pub fn render(frame: &mut Frame, area: Rect, theme: &Theme, props: HeaderProps<'_>) {
    // Mini cell-bowtie at one-row scale: two triangles flanking a block
    // cursor knot. Same body+knot+body structure and palette as the larger
    // mark used in the empty state and help overlay.
    let mut spans: Vec<Span> = vec![
        Span::raw(" "),
        Span::styled("▶", Style::default().ink(theme.header_logo())),
        Span::styled("▮", Style::default().ink(theme.header_logo_knot())),
        Span::styled("◀", Style::default().ink(theme.header_logo())),
        Span::raw(" "),
    ];
    if let Some(t) = props.title {
        spans.push(Span::styled(
            t.to_string(),
            Style::default().ink(theme.fg).add_modifier(Modifier::BOLD),
        ));
        // spans.push(Span::styled("  •  ", Style::default().ink(theme.dim)),);
    }
    spans.extend([
        // Span::styled(props.file.to_string(), Style::default().ink(theme.dim)),
        Span::styled("  •  ", Style::default().ink(theme.dim)),
        Span::styled(
            format!("{} tasks", props.count),
            Style::default().ink(theme.dim),
        ),
        Span::styled("  •  ", Style::default().ink(theme.dim)),
        Span::styled(
            format!("sort:{}", props.sort),
            Style::default().ink(theme.header_sort()),
        ),
    ]);
    if let Some(f) = props.filter {
        spans.push(Span::raw("   "));
        spans.push(Span::styled(
            format!("filter:{}", f),
            Style::default().ink(theme.context),
        ));
    }
    let line = Line::from(spans).style(Style::default().bg(theme.panel.color));
    let para = Paragraph::new(line).style(Style::default().bg(theme.panel.color));
    frame.render_widget(para, area);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filter(project: Option<&str>, context: Option<&str>, search: &str) -> Filter {
        Filter {
            project: project.map(String::from),
            context: context.map(String::from),
            search: search.to_string(),
            my_day: false,
        }
    }

    #[test]
    fn my_day_leads_the_filter_label() {
        let mut f = filter(Some("work"), None, "");
        f.my_day = true;
        // My Day is a view mode, so it reads first, before the tag filters.
        assert_eq!(
            filter_label(&f, View::List).as_deref(),
            Some("MY DAY +work")
        );
        let mut view_only = filter(None, None, "");
        view_only.my_day = true;
        assert_eq!(
            filter_label(&view_only, View::List).as_deref(),
            Some("MY DAY")
        );
    }

    #[test]
    fn archive_omits_the_my_day_part() {
        // The archive ignores My Day membership, so the chip must not claim
        // it — but the tag and search parts still describe a real filter.
        let mut f = filter(Some("work"), None, "deck");
        f.my_day = true;
        assert_eq!(
            filter_label(&f, View::Archive).as_deref(),
            Some("+work /deck")
        );
        let mut view_only = filter(None, None, "");
        view_only.my_day = true;
        assert_eq!(filter_label(&view_only, View::Archive), None);
    }

    #[test]
    fn no_active_filter_has_no_label() {
        assert_eq!(filter_label(&filter(None, None, ""), View::List), None);
    }

    #[test]
    fn single_project_shows_just_the_project() {
        assert_eq!(
            filter_label(&filter(Some("shop"), None, ""), View::List),
            Some("+shop".to_string())
        );
    }

    #[test]
    fn single_context_shows_just_the_context() {
        assert_eq!(
            filter_label(&filter(None, Some("home"), ""), View::List),
            Some("@home".to_string())
        );
    }

    #[test]
    fn project_and_context_together_show_both() {
        assert_eq!(
            filter_label(&filter(Some("shop"), Some("home"), ""), View::List),
            Some("+shop @home".to_string())
        );
    }

    #[test]
    fn project_context_and_search_all_show_together() {
        assert_eq!(
            filter_label(&filter(Some("shop"), Some("home"), "milk"), View::List),
            Some("+shop @home /milk".to_string())
        );
    }
}
