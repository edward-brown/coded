//! Drawing pull requests: the list, the overview and the vote.
use super::*;
use crate::app::{PrTab, review_command};
use crate::markdown::{self, Row as TextRow};
use crate::prs::{Check, Details, Group, Pr, Thread, Vote, vote_name};
use crate::viewer::Marks;

/// Tabs at the top of the left side, if there are pull requests to switch to.
pub fn draw_switch(app: &mut App, buf: &mut Buffer, head: Rect) -> u16 {
    let (azure, cloud) = (app.prs.remote.is_some(), app.aws_here());
    if !azure && !cloud {
        return put(buf, head, 0, 0, "Sessions", fg(DIM));
    }
    let count = app.prs.list.as_ref().map_or(0, Vec::len);
    let prs = if count > 0 { format!("PRs {count}") } else { "PRs".into() };
    let on = match (app.items.on, app.prs.on, app.pipes.on) {
        _ if app.aws.on => Button::AwsList,
        (true, ..) => Button::ItemList,
        (_, _, true) => Button::PipeList,
        (_, true, _) => Button::PrList(true),
        _ => Button::PrList(false),
    };
    let mut tabs = vec![("Sessions", Button::PrList(false))];
    if azure {
        tabs.extend([("Tickets", Button::ItemList), (prs.as_str(), Button::PrList(true)), ("Pipelines", Button::PipeList)]);
    }
    if cloud {
        tabs.push(("AWS", Button::AwsList));
    }
    // Closer together, if that's what it takes.
    let gap = if tabs.iter().map(|t| width(t.0) + 2).sum::<u16>() <= head.width { 2 } else { 1 };
    let mut end = 0;
    for (i, (text, button)) in tabs.into_iter().enumerate() {
        let from = if i > 0 { end + gap } else { 0 };
        let style = if button == on { fg(WHITE).add_modifier(Modifier::BOLD | Modifier::UNDERLINED) } else { fg(DIM) };
        end = put(buf, head, from, 0, text, style);
        // How many approvals are waiting, wherever you are.
        if button == Button::PipeList && app.pipes.all_for_you() > 0 {
            end = put(buf, head, end + 1, 0, &app.pipes.all_for_you().to_string(), fg(AMBER));
        }
        app.buttons.push((Rect { x: head.x + from, y: head.y, width: end - from, height: 1 }, button));
    }
    end
}

fn heading(g: Group) -> &'static str {
    match g {
        Group::Review => "Needs your review",
        Group::Yours => "Your PRs",
        Group::Voted => "You have voted",
    }
}

/// Rows of the list: a heading, or a pull request.
fn list_rows(prs: &[Pr]) -> Vec<Result<&Pr, Group>> {
    let mut rows = Vec::new();
    for (i, p) in prs.iter().enumerate() {
        if i == 0 || prs[i - 1].group != p.group {
            rows.push(Err(p.group));
        }
        rows.push(Ok(p));
    }
    rows
}

pub fn list_height(app: &App) -> u16 {
    app.prs.list.as_ref().map_or(1, |l| list_rows(l).len()) as u16
}

pub fn mark(app: &App, p: &Pr) -> (&'static str, Color) {
    if p.group == Group::Yours {
        // The mark says what your reviewers think.
        return match p.reviewers.iter().map(|r| r.vote).filter(|v| *v != 0).min() {
            Some(v) => vote_mark(v),
            None => ("○", DIM),
        };
    }
    if app.prs.changed(p) {
        return ("↻", BLUE);
    }
    vote_mark(p.my_vote)
}

fn vote_mark(vote: i64) -> (&'static str, Color) {
    match vote {
        5.. => ("✓", GREEN),
        -5 => ("◷", AMBER),
        ..=-6 => ("✗", RED),
        _ => ("◆", AMBER),
    }
}

pub fn draw_list(app: &mut App, buf: &mut Buffer, area: Rect) {
    let head = inset(area, 1);
    let end = draw_switch(app, buf, head);
    let to_do = format!("◆ {} to do", app.prs.to_do());
    if app.prs.to_do() > 0 && end + 2 + width(&to_do) <= head.width {
        put_right(buf, head, 0, &to_do, fg(AMBER));
    }
    app.prs.drawn.clear();
    let Some(list) = app.prs.list.as_ref().filter(|l| !l.is_empty()) else {
        let (text, colour) = match (&app.prs.list, &app.prs.list_problem) {
            (None, Some(_)) => ("Couldn't get them. R tries again.", AMBER),
            (None, None) => ("Asking Azure DevOps", FAINT),
            _ => ("None are waiting for you.", FAINT),
        };
        put(buf, head, 0, 1, text, fg(colour));
        return;
    };
    let rows = list_rows(list);
    let height = area.height as usize - 1;
    let now = crate::app::now();
    let scroll = app.prs.list_scroll.min(rows.len().saturating_sub(height));
    let mut drawn = Vec::new();
    for (y, row) in rows.iter().skip(scroll).take(height).enumerate() {
        let line = Rect { y: area.y + 1 + y as u16, height: 1, ..area };
        drawn.push(row.ok().map(|p| p.id));
        let p = match row {
            Ok(p) => p,
            Err(g) => {
                put(buf, inset(line, 1), 0, 0, heading(*g), fg(FAINT));
                continue;
            }
        };
        let on = app.prs.selected == Some(p.id);
        if on {
            fill(buf, line, if app.file.is_some() { FAINT_SELECTED } else { SELECTED });
        }
        let line = inset(line, 1);
        let (glyph, colour) = mark(app, p);
        put(buf, line, 0, 0, glyph, fg(colour));
        let x = put(buf, line, 2, 0, &p.id.to_string(), fg(DIM)) + 1;
        let first = p.author.split_whitespace().next().unwrap_or("");
        let who = if p.draft { "draft" } else if p.group == Group::Yours { "" } else { first };
        let tail = format!("{} {:>3}", fit(who, 10), age(now - p.created));
        let style = if on { fg(WHITE).add_modifier(Modifier::BOLD) } else { fg(if p.draft { DIM } else { TEXT }) };
        put(buf, line, x, 0, &fit(&p.title, line.width.saturating_sub(x + width(&tail) + 1)), style);
        put_right(buf, line, 0, &tail, fg(DIM));
    }
    (app.prs.drawn, app.prs.list_scroll) = (drawn, scroll);
}

/// The pull request's name, and its tabs.
pub fn draw_title(app: &mut App, buf: &mut Buffer, title: Rect) {
    let Some(p) = app.prs.current() else { return };
    let x = put(buf, title, 0, 0, &p.id.to_string(), fg(DIM)) + 2;
    let room = title.width.saturating_sub(x + 32);
    put(buf, title, x, 0, &fit(&p.title, room), fg(WHITE).add_modifier(Modifier::BOLD));
    let tab = app.prs.tab;
    let tabs = [("Overview", PrTab::Overview), ("Changes", PrTab::Changes), ("Claude", PrTab::Claude)];
    segments(buf, title, &tabs.map(|(t, b)| (t, b == tab, Button::PrTab(b))), &mut app.buttons);
}

pub fn draw_overview(app: &mut App, buf: &mut Buffer, area: Rect) {
    app.prs.links.clear();
    let Some(p) = app.prs.current().cloned() else {
        if let Some(e) = app.prs.list_problem.as_ref().filter(|_| app.prs.list.is_none()) {
            put(buf, area, 1, 1, "Couldn't get your pull requests from Azure DevOps.", fg(TEXT));
            for (y, l) in crate::review::words(e, area.width.saturating_sub(3) as usize).iter().enumerate() {
                put(buf, area, 1, 3 + y as u16, l, fg(AMBER));
            }
        } else if app.prs.list.is_some() {
            put(buf, area, 1, 1, "Nothing is waiting for you, and you have no pull requests open.", fg(DIM));
        }
        return;
    };
    let text = Rect { x: area.x + 1, width: area.width.saturating_sub(2), ..area };
    let rows = overview_rows(app, &p, text.width as usize);
    app.prs.scroll = app.prs.scroll.min(rows.len().saturating_sub(area.height as usize));
    for (y, row) in rows.iter().skip(app.prs.scroll).take(area.height as usize).enumerate() {
        let y = y as u16;
        app.prs.links.extend(row.links.iter().map(|(c, to)| (y, c.start as u16 + 1..c.end as u16 + 1, to.clone())));
        let mut x = 0;
        for (style, s) in &row.spans {
            x = put(buf, text, x, y, s, *style);
        }
        if let Some((from, bg)) = row.bg {
            let from = from.min(text.width);
            buf.set_style(Rect { x: text.x + from, y: text.y + y, width: text.width - from, height: 1 }, Style::new().bg(bg));
        }
    }
}

pub type Spans = Vec<(Style, String)>;

pub fn plain_row(spans: Spans) -> TextRow {
    TextRow { spans, bg: None, line: 0, changed: false, links: vec![] }
}

pub fn markdown_rows(text: &str, width: usize, indent: &str, colour: Color) -> Vec<TextRow> {
    let none = Marks::Lines(Default::default());
    let shift = indent.width();
    let rows = markdown::parse(text).rows(width.saturating_sub(shift), &none).into_iter();
    rows.map(|mut r| {
        r.spans.insert(0, (fg(colour), indent.into()));
        r.links.iter_mut().for_each(|(c, _)| *c = c.start + shift..c.end + shift);
        r.bg = r.bg.map(|(from, bg)| (from + shift as u16, bg));
        r
    })
    .collect()
}

fn overview_rows(app: &App, p: &Pr, width: usize) -> Vec<TextRow> {
    let mut rows = Vec::new();
    let fact = |label: &str, mut spans: Spans| {
        spans.insert(0, (fg(DIM), format!("{label:<12}")));
        plain_row(spans)
    };
    let said = |c: Color, s: String| (fg(c), s);
    let draft = if p.draft { ", still a draft" } else { "" };
    let who = if p.group == Group::Yours { "You".into() } else { p.author.clone() };
    rows.push(fact("From", vec![said(TEXT, format!("{who}, {}{draft}", ago(p.created)))]));
    if p.group != Group::Yours {
        let (glyph, colour) = vote_mark(p.my_vote);
        let mut spans = vec![said(colour, format!("{glyph} {}", vote_name(p.my_vote)))];
        if app.prs.changed(p) {
            spans.push(said(BLUE, "   ↻ new commits since you looked".into()));
        }
        rows.push(fact("Your vote", spans));
    }
    // One to a row, as groups and names can be long.
    let mut label = "Reviewers";
    for r in p.reviewers.iter().filter(|r| !r.you) {
        let (glyph, colour) = if r.vote == 0 { ("○", DIM) } else { vote_mark(r.vote) };
        rows.push(fact(label, vec![said(colour, format!("{glyph} ")), said(TEXT, r.name.clone()), said(DIM, format!("  {}", vote_name(r.vote)))]));
        label = "";
    }
    let Some(d) = app.prs.details.get(&p.id) else {
        let (text, colour) = match app.prs.problems.get(&p.id) {
            Some(e) => (format!("Couldn't get the rest: {e}"), AMBER),
            None => ("Getting the description and comments".into(), FAINT),
        };
        rows.push(plain_row(vec![]));
        rows.extend(crate::review::words(&text, width).into_iter().map(|l| plain_row(vec![said(colour, l)])));
        return rows;
    };
    let mut label = "Checks";
    for (name, state) in &d.checks {
        let (glyph, colour, what) = match state {
            Check::Passed => ("✓", GREEN, ""),
            Check::Running => ("●", BLUE, "  not done yet"),
            Check::Failed => ("✗", RED, "  failed"),
        };
        rows.push(fact(label, vec![said(colour, format!("{glyph} ")), said(TEXT, name.clone()), said(DIM, what.into())]));
        label = "";
    }
    let mut label = "Work item";
    for (id, title) in &d.work_items {
        let text = format!("{id} {title}");
        let mut row = fact(label, vec![said(TEAL, text.clone())]);
        if let Some(r) = &app.prs.remote {
            row.links.push((12..12 + text.width(), r.work_item_address(*id)));
        }
        rows.push(row);
        label = "";
    }
    let plan = app.reviews.get(&app.worktree()).and_then(|r| r.files.iter().find(|f| f.path.starts_with(set::get().text(Id::Folder)) && f.path.ends_with(set::get().text(Id::PlanFile))));
    if let Some(f) = plan {
        rows.push(fact("Plan", vec![said(TEAL, f.path.to_string_lossy().into())]));
    }
    rows.push(plain_row(vec![]));
    if d.description.trim().is_empty() {
        rows.push(plain_row(vec![said(FAINT, "No description.".into())]));
    } else {
        rows.extend(markdown_rows(&d.description, width, "", TEXT));
    }
    discussion(d, width, &mut rows);
    rows
}

fn discussion(d: &Details, width: usize, rows: &mut Vec<TextRow>) {
    if let Some(e) = &d.threads_problem {
        rows.push(plain_row(vec![]));
        rows.extend(crate::review::words(&format!("Couldn't get the comments: {e}"), width).into_iter().map(|l| plain_row(vec![(fg(AMBER), l)])));
    }
    if d.threads.is_empty() {
        return;
    }
    let (open, settled): (Vec<&Thread>, Vec<&Thread>) = d.threads.iter().partition(|t| t.open);
    let mut count = vec![format!("{} open", open.len())];
    if !settled.is_empty() {
        count.push(format!("{} resolved", settled.len()));
    }
    let bold = fg(WHITE).add_modifier(Modifier::BOLD);
    rows.push(plain_row(vec![]));
    rows.push(plain_row(vec![(bold, "Discussion".into()), (fg(DIM), format!("  {}", count.join(", ")))]));
    let place = |t: &Thread| {
        let line = if t.line > 0 && !t.removed { format!(":{}", t.line) } else { String::new() };
        t.file.as_ref().map(|f| format!("{}{line}", f.display()))
    };
    for t in open {
        rows.push(plain_row(vec![]));
        if let Some(p) = place(t) {
            rows.push(plain_row(vec![(fg(AMBER), "┃ ".into()), (fg(TEAL), p)]));
        }
        for c in &t.comments {
            rows.push(plain_row(vec![(fg(AMBER), "┃ ".into()), (bold, c.author.clone()), (fg(DIM), format!("  {}", ago(c.when)))]));
            rows.extend(markdown_rows(&c.text, width, "┃ ", AMBER));
        }
    }
    if !settled.is_empty() {
        rows.push(plain_row(vec![]));
    }
    for t in settled {
        let c = &t.comments[0];
        let text = format!("✓ {}: {}", c.author, clean(&c.text.replace('\n', " ")));
        rows.push(plain_row(vec![(fg(DIM), fit(&text, width as u16))]));
    }
}

/// Claude's tab, before there's a session.
pub fn draw_no_session(app: &App, buf: &mut Buffer, area: Rect) {
    let Some(p) = app.prs.current() else { return };
    if app.prs.checking_out == Some(p.id) {
        put(buf, area, 1, 1, "Checking out this pull request in its own worktree", fg(DIM));
        return;
    }
    let what = match review_command(p.id) {
        c if c.is_empty() => "Press Enter to start a session on this.".into(),
        c => format!("Press Enter to have Claude review this with {}.", c.split(' ').next().unwrap_or("")),
    };
    put(buf, area, 1, 1, &what, fg(TEXT));
    put(buf, area, 1, 3, "It gets its own worktree, so nothing you're working on moves.", fg(DIM));
}

pub fn draw_vote(app: &App, buf: &mut Buffer, all: Rect, at: usize, confirming: bool, sending: bool) {
    let Some(p) = app.prs.current() else { return };
    let a = popup(buf, all, 70, 11);
    put(buf, a, 0, 0, &fit(&format!("Vote on {} {}", p.id, p.title), a.width), fg(WHITE).add_modifier(Modifier::BOLD));
    for (i, v) in Vote::ALL.into_iter().enumerate() {
        let y = 2 + i as u16;
        if i == at {
            fill(buf, Rect { y: a.y + y, height: 1, ..a }, SELECTED);
        }
        let (glyph, colour) = vote_mark(v.number());
        put(buf, a, 1, y, glyph, fg(colour));
        let x = put(buf, a, 3, y, v.label(), fg(if i == at { WHITE } else { TEXT }));
        if v.number() == p.my_vote {
            put(buf, a, x + 2, y, "your vote now", fg(DIM));
        }
    }
    let notes = app.reviews.get(&app.worktree()).map_or(0, |r| r.unsent());
    if notes > 0 {
        let s = if notes == 1 { "" } else { "s" };
        put(buf, a, 0, 7, &format!("{notes} comment{s} not posted yet. S hands them to Claude to post."), fg(AMBER));
    }
    let (text, colour) = if sending {
        ("Sending your vote to Azure DevOps".into(), DIM)
    } else if confirming {
        (format!("{}? Everyone on it will see your vote.    y yes    n no", Vote::ALL[at].label()), AMBER)
    } else {
        ("Up/Down choose    Enter vote    Esc cancel".into(), DIM)
    };
    put(buf, a, 0, 8, &text, fg(colour));
}
