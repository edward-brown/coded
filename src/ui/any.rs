//! Drawing the anything menu.
use super::*;
use crate::app::{Any, FILTERS, Go, Sort};

pub fn draw(app: &App, buf: &mut Buffer, all: Rect, a: &Any) -> Position {
    let area = popup(buf, all, 104, 24);
    let bold = fg(WHITE).add_modifier(Modifier::BOLD);
    let x = if a.query.is_empty() {
        put(buf, area, 0, 0, "Search for anything", fg(FAINT));
        0
    } else {
        put(buf, area, 0, 0, &fit_left(&a.query, area.width.saturating_sub(14)), fg(WHITE))
    };
    put_right(buf, area, 0, if a.busy { "looking" } else { "Esc closes" }, fg(FAINT));
    let mut at = 0;
    for (i, (name, _)) in FILTERS.iter().enumerate() {
        let style = if i == a.filter { bold.bg(SELECTED) } else { fg(DIM) };
        at = put(buf, area, at, 2, &format!(" {name} "), style) + 1;
    }
    let list = Rect { y: area.y + 4, height: area.height.saturating_sub(6), ..area };
    if a.shown.is_empty() {
        let azure = app.prs.remote.is_some();
        let none = match FILTERS[a.filter].0 {
            _ if a.busy => "Looking",
            "Tickets" | "PRs" | "Pipelines" if !azure => "This repository isn't in Azure DevOps.",
            "AWS" if !app.aws_here() => "Settings, AWS says how to set it up.",
            "AWS" if app.aws.things.is_none() => "The AWS tab hasn't been opened yet.",
            "Tickets" if app.items.list.is_none() => "Asking Azure DevOps",
            "PRs" if app.prs.list.is_none() => "Asking Azure DevOps",
            "Pipelines" if app.pipes.list.is_none() => "Asking Azure DevOps",
            "Text" if a.query.trim().chars().count() < 3 => "Type three letters or more to search inside files.",
            _ => "Nothing matches.",
        };
        put(buf, list, 1, 0, none, fg(DIM));
    }
    let height = list.height as usize;
    let from = (a.at + 1).saturating_sub(height);
    for (y, (i, f)) in a.shown.iter().enumerate().skip(from).take(height).enumerate() {
        let line = Rect { y: list.y + y as u16, height: 1, ..list };
        let on = i == a.at;
        if on {
            fill(buf, line, SELECTED);
        }
        put(buf, line, 1, 0, f.sort.name(), fg(FAINT));
        let (mark, colour) = match &f.go {
            Go::Session(id) => {
                let (glyph, _, colour) = app.sessions.iter().find(|s| s.id == *id).map_or(("", "", DIM), |s| look_at(app, s));
                (glyph, colour)
            }
            Go::Item(id) => app.items.known(*id).map_or(("", DIM), |i| items::mark(&i.status)),
            Go::Pr(id) => app.prs.list.iter().flatten().find(|p| p.id == *id).map_or(("", DIM), |p| prs::mark(app, p)),
            Go::Env(key) => app.aws.env(key).map_or(("", DIM), |e| aws::look(app, e).0),
            Go::Pipeline(id) => app.pipes.pipeline_state(*id).map_or(("", DIM), |s| pipes::mark(s, app.frame)),
            _ => ("", DIM),
        };
        put(buf, line, 11, 0, mark, fg(colour).add_modifier(Modifier::BOLD));
        // A name matters more than its place, but text is no use without knowing where it is.
        let most = if f.sort == Sort::Text { line.width / 2 } else { line.width / 3 };
        let place = if matches!(f.sort, Sort::File | Sort::Text) { fit_left(&f.place, most) } else { fit(&f.place, most) };
        let colour = match &f.go {
            Go::Session(id) => app.sessions.iter().find(|s| s.id == *id).map_or(TEXT, name_colour),
            _ => TEXT,
        };
        let style = if on { fg(colour).add_modifier(Modifier::BOLD) } else { fg(colour) };
        put(buf, line, 13, 0, &fit(&f.name, line.width.saturating_sub(16 + width(&place))), style);
        put(buf, line, line.width.saturating_sub(width(&place) + 1), 0, &place, fg(DIM));
    }
    let y = area.height - 1;
    let mut x2 = 0;
    for (key, what) in [("Up Down", "move"), ("Enter", "open"), ("Tab", "next kind")] {
        x2 = put(buf, area, x2, y, key, bold) + 1;
        x2 = put(buf, area, x2, y, what, fg(DIM)) + 3;
    }
    Position { x: area.x + x, y: area.y }
}
