//! Drawing. Nothing here changes what the app does, apart from noting where things are.
mod any;
mod aws;
mod chats;
mod comment;
mod items;
mod pipes;
mod prs;
mod settings;
mod ticket;

pub use pipes::STAGES_FROM;

use crate::app::{App, Areas, Button, DIFF_GUTTER, Dialog, Entry, Field, FileView, Focus, Mode, PickKind, PipeTab, Place, Side};
use crate::diff::{self, DiffLine, Item, Scope};
use crate::follow::Change as Moved;
use crate::naming::Kind;
use crate::repo::Change;
use crate::review::{At, Branch, Row};
use crate::sessions::Session;
use crate::sessions::Status;
use crate::settings::{self as set, Id};
use crate::tidy::State;
use crate::viewer::{TEXT, clean};
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::{Clear, Widget};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

const fn rgb(h: u32) -> Color {
    Color::Rgb((h >> 16) as u8, (h >> 8) as u8, h as u8)
}
const BG: Color = rgb(0x15171c);
const PANEL: Color = rgb(0x1a1d23);
const BAR: Color = rgb(0x252932);
const SELECTED: Color = rgb(0x2f3641);
const FAINT_SELECTED: Color = rgb(0x22262e);
const LINE: Color = rgb(0x343944);
pub const DIM: Color = rgb(0xa3a9b5);
const FAINT: Color = rgb(0x8f96a3);
pub const WHITE: Color = rgb(0xffffff);
const SOFT: Color = rgb(0xb9bec9);
const TEAL: Color = rgb(0x7fd1c1);
pub const GREEN: Color = rgb(0x8fd19e);
const BLUE: Color = rgb(0x8ab8ff);
pub const RED: Color = rgb(0xff9d94);
const ADDED: Color = rgb(0x1d3226);
const REMOVED: Color = rgb(0x3a2325);
const AMBER: Color = rgb(0xf2b866);
const ORANGE: Color = rgb(0xffac6b);
const ADDED_BLUE: Color = rgb(0x1b2f4d);
const REMOVED_ORANGE: Color = rgb(0x45290f);

// Kept apart from the status colours: amber is "asking" and blue is "working".
const RESEARCH: Color = rgb(0xc9a6f5);

/// What was added and removed: the colour of its sign, and of the line behind it.
pub fn change_colours() -> ((Color, Color), (Color, Color)) {
    if set::get().is(Id::DiffColours, set::BLUE_ORANGE) {
        ((BLUE, ADDED_BLUE), (ORANGE, REMOVED_ORANGE))
    } else {
        ((GREEN, ADDED), (RED, REMOVED))
    }
}

fn plus() -> Color {
    change_colours().0.0
}

fn minus() -> Color {
    change_colours().1.0
}

fn name_colour(s: &Session) -> Color {
    match s.kind {
        _ if s.archived => FAINT,
        Some(k) => kind_colour(k),
        None => TEXT,
    }
}

fn kind_colour(k: Kind) -> Color {
    k.colour().map_or(TEXT, rgb)
}

/// Shortens the description rather than the type at the end.
fn fit_name(s: &Session, max: u16) -> String {
    let end = s.kind.map(|k| format!(" - {}", k.label())).unwrap_or_default();
    match s.title.strip_suffix(end.as_str()) {
        Some(start) if width(&end) + 8 < max => fit(start, max - width(&end)) + &end,
        _ => fit(&s.title, max),
    }
}

pub fn width(s: &str) -> u16 {
    s.width() as u16
}

/// Cuts text to fit, with "…" where something is missing.
fn fit(s: &str, max: u16) -> String {
    if width(s) <= max {
        return s.into();
    }
    let mut out = String::new();
    let mut w = 0;
    for c in s.chars() {
        let cw = c.width().unwrap_or(0) as u16;
        if w + cw + 1 > max {
            break;
        }
        w += cw;
        out.push(c);
    }
    if max > 0 {
        out.push('…');
    }
    out
}

fn fit_left(s: &str, max: u16) -> String {
    if width(s) <= max {
        return s.into();
    }
    let rev: String = s.chars().rev().collect();
    fit(&rev, max).chars().rev().collect()
}

fn put(buf: &mut Buffer, area: Rect, x: u16, y: u16, text: &str, style: Style) -> u16 {
    if y >= area.height || x >= area.width {
        return x;
    }
    buf.set_stringn(area.x + x, area.y + y, text, (area.width - x) as usize, style).0 - area.x
}

fn put_right(buf: &mut Buffer, area: Rect, y: u16, text: &str, style: Style) {
    put(buf, area, area.width.saturating_sub(width(text)), y, text, style);
}

fn fill(buf: &mut Buffer, area: Rect, bg: Color) {
    buf.set_style(area, Style::new().fg(TEXT).bg(bg));
}

fn inset(r: Rect, x: u16) -> Rect {
    Rect { x: r.x + x.min(r.width), width: r.width.saturating_sub(x * 2), ..r }
}

fn fg(c: Color) -> Style {
    Style::new().fg(c)
}

pub fn draw(app: &mut App, frame: &mut Frame, true_colour: bool) {
    let all = frame.area();
    let buf = frame.buffer_mut();
    fill(buf, all, BG);
    if all.width < 60 || all.height < 14 {
        put(buf, all, 0, 0, "Make this window bigger to use coded.", fg(TEXT));
        return;
    }
    if app.settings.is_some() {
        header(app, buf, Rect { height: 1, ..all });
        for x in all.x..all.right() {
            buf[(x, all.y + 1)].set_symbol("─").set_fg(LINE);
        }
        app.buttons.clear();
        let cursor = settings::draw(app, buf, Rect { y: all.y + 2, height: all.height - 3, ..all });
        return finish(app, frame, cursor, true_colour);
    }
    let left_w = match app.side_width {
        // There's nothing else to pick a ticket from.
        _ if app.hide_side && !app.items.on && !app.aws.on => 0,
        Some(w) => w.clamp(24, all.width.saturating_sub(40).max(24)),
        None => (all.width * 30 / 100).clamp(28, 56),
    };
    let body = Rect { y: all.y + 2, height: all.height - 3, ..all };
    if app.items.on || app.aws.on {
        return draw_items(app, frame, body, left_w, true_colour);
    }
    let left = Rect { width: left_w, ..body };
    let gap = if app.hide_side { 0 } else { 1 };
    let right = Rect { x: left_w + gap, width: all.width - left_w - gap, ..body };

    header(app, buf, Rect { height: 1, ..all });
    for x in all.x..all.right() {
        buf[(x, all.y + 1)].set_symbol("─").set_fg(LINE);
    }
    let divider = Rect { x: left_w, width: gap, ..body };
    if !app.hide_side {
        for y in body.y..body.bottom() {
            buf[(left_w, y)].set_symbol("│").set_fg(LINE);
        }
        buf[(left_w, all.y + 1)].set_symbol("┬");
    }

    // Sessions take what they need, up to half the height.
    let rows = match app.list_height {
        Some(h) => h.clamp(1, body.height.saturating_sub(6).max(1)),
        None if app.pipes.on => pipes::list_height(app).clamp(1, (body.height * 2 / 5).max(3)),
        None if app.prs.on => prs::list_height(app).clamp(1, (body.height * 2 / 5).max(3)),
        None => (app.entries().len() as u16).clamp(1, (body.height / 2).max(3)),
    };
    let sessions = Rect { y: left.y + 1, height: rows, ..left };
    let files = Rect { y: sessions.bottom() + 2, height: body.bottom().saturating_sub(sessions.bottom() + 2), ..left };
    let pane = Rect { y: right.y + 2, height: right.height - 2, x: right.x + 1, width: right.width - 1 };
    // A pull request's changes have their own heading under its name.
    let changes = !app.pipes.on && app.reviewing && app.file.is_none();
    let since = changes && !app.prs.on && app.reply().is_some() && app.reviews.get(&app.worktree()).is_some_and(|r| r.scope == Scope::SinceReply);
    // The changes since you replied start with what you said.
    let sub = if since { 3 } else if changes && app.prs.on { 1 } else { 0 };
    let main = Rect { y: pane.y + sub, height: pane.height - sub, ..pane };
    let split = Rect { y: files.y - 1, height: 1, ..files };
    app.buttons.clear();
    app.areas = Areas { sessions, files, main, divider, split };
    let shells = app.shells.values_mut().map(|s| &mut s.term);
    for t in app.terms.values_mut().chain(shells) {
        t.resize(pane.height, pane.width);
    }

    if !app.hide_side {
        let list = Rect { height: rows + 1, ..left };
        match (app.pipes.on, app.prs.on) {
            (true, _) => pipes::draw_list(app, buf, list),
            (_, true) => prs::draw_list(app, buf, list),
            _ => draw_sessions(app, buf, list),
        }
        fill(buf, Rect { y: files.y - 1, height: files.height + 1, ..files }, PANEL);
        if !app.pipes.on {
            draw_side_tabs(app, buf, inset(split, 1));
        }
        match app.side {
            _ if app.pipes.on => pipes::draw_runs(app, buf, split, files),
            Side::Files => draw_files(app, buf, files),
            Side::Changes => draw_change_list(app, buf, files),
        }
    }
    for x in right.x..right.right() {
        buf[(x, right.y + 1)].set_symbol("─").set_fg(LINE);
    }
    let title = inset(Rect { height: 1, ..right }, 1);
    if app.prs.on && !app.pipes.on && app.file.is_none() {
        prs::draw_title(app, buf, title);
    }
    let mut cursor = if app.pipes.on {
        pipes::draw_title(app, buf, title);
        pipes::draw_main(app, buf, main);
        None
    } else if app.file.is_some() {
        draw_file(app, buf, title, main);
        None
    } else if app.reviewing {
        if since {
            draw_reply(app, buf, inset(Rect { height: 2, ..pane }, 1));
        }
        draw_review(app, buf, if app.prs.on { inset(Rect { height: 1, ..pane }, 1) } else { title }, main);
        None
    } else if app.on_overview() || (app.prs.on && app.prs.current().is_none()) {
        prs::draw_overview(app, buf, main);
        None
    } else if app.on_ticket() {
        ticket::draw(app, buf, title, main);
        None
    } else if app.on_shell() {
        draw_shell(app, buf, title, main)
    } else {
        draw_chat(app, buf, title, main)
    };
    if app.focus == Focus::Files {
        cursor = None;
    }
    let text = |y| (main.x..main.right()).map(|x| buf[(x, y)].symbol().chars().next().unwrap_or(' ')).collect();
    app.main_text = (main.y..main.bottom()).map(text).collect();
    if app.file.is_some() && !app.pipes.on {
        highlight(app, buf, main);
    }
    finish(app, frame, cursor, true_colour);
}

/// Tickets and environments take the whole height of the left side, as no files go with them.
fn draw_items(app: &mut App, frame: &mut Frame, body: Rect, left_w: u16, true_colour: bool) {
    let buf = frame.buffer_mut();
    header(app, buf, Rect { y: body.y - 2, height: 1, ..body });
    for x in body.x..body.right() {
        buf[(x, body.y - 1)].set_symbol("─").set_fg(LINE);
    }
    for y in body.y..body.bottom() {
        buf[(left_w, y)].set_symbol("│").set_fg(LINE);
    }
    buf[(left_w, body.y - 1)].set_symbol("┬");
    let right = Rect { x: left_w + 1, width: body.width - left_w - 1, ..body };
    for x in right.x..right.right() {
        buf[(x, right.y + 1)].set_symbol("─").set_fg(LINE);
    }
    let main = Rect { y: right.y + 2, height: right.height - 2, x: right.x + 1, width: right.width - 1 };
    app.buttons.clear();
    app.areas = Areas { main, divider: Rect { x: left_w, width: 1, ..body }, ..Areas::default() };
    let (list, title) = (Rect { width: left_w, ..body }, inset(Rect { height: 1, ..right }, 1));
    if app.aws.on {
        aws::draw_list(app, buf, list);
        aws::draw_main(app, buf, title, main);
    } else {
        items::draw_list(app, buf, list);
        items::draw_main(app, buf, title, main);
    }
    finish(app, frame, None, true_colour);
}

/// The bottom bar and anything in front, then the colours this terminal has.
fn finish(app: &App, frame: &mut Frame, mut cursor: Option<Position>, true_colour: bool) {
    let all = frame.area();
    let buf = frame.buffer_mut();
    footer(app, buf, Rect { y: all.bottom() - 1, height: 1, ..all });
    if app.dialog.is_some() {
        cursor = draw_dialog(app, buf, all);
    }
    if !true_colour {
        for cell in &mut buf.content {
            cell.fg = to_256(cell.fg);
            cell.bg = to_256(cell.bg);
        }
    }
    if let Some(c) = cursor {
        frame.set_cursor_position(c);
    }
}

/// Shows the selected lines, and the text being searched for.
fn highlight(app: &App, buf: &mut Buffer, area: Rect) {
    let Some(f) = &app.file else { return };
    if let Some((from, to)) = f.selection() {
        for (y, _) in f.drawn.iter().enumerate().filter(|(_, l)| (from..=to).contains(l)) {
            buf.set_style(Rect { y: area.y + y as u16, height: 1, ..area }, Style::new().bg(SELECTED));
        }
    }
    let any_case = !app.find.chars().any(char::is_uppercase);
    let same = |a: char, b: char| a == b || (any_case && a.to_lowercase().eq(b.to_lowercase()));
    let find: Vec<char> = app.find.chars().collect();
    if find.is_empty() {
        return;
    }
    for (y, row) in app.main_text.iter().enumerate() {
        for x in 0..(row.len() + 1).saturating_sub(find.len()) {
            if row[x..].iter().zip(&find).all(|(a, b)| same(*a, *b)) {
                let hit = Rect { x: area.x + x as u16, y: area.y + y as u16, width: find.len() as u16, height: 1 };
                buf.set_style(hit, Style::new().bg(AMBER).fg(BG));
            }
        }
    }
}

fn header(app: &App, buf: &mut Buffer, area: Rect) {
    let area = inset(area, 1);
    let x = put(buf, area, 0, 0, "coded ", fg(TEXT).add_modifier(Modifier::BOLD));
    let x = put(buf, area, x, 0, &app.repo_name, fg(DIM));
    let w = app.worktree();
    let mut place = app.short(&w);
    if app.settings.is_some() {
        place = "Settings".into();
    } else if app.aws.on {
        place = set::get().profile().map_or("AWS".into(), |p| format!("{p}  {}", app.aws.region().unwrap_or_default()));
    } else if app.items.on {
        place = "Azure DevOps".into();
    } else if app.pipes.on {
        let on = app.pipes.list.iter().flatten().find(|p| Some(p.id) == app.pipes.selected);
        place = on.map_or("Azure DevOps".into(), |p| format!("Azure DevOps  {}", p.name));
    } else if app.prs.on {
        place = app.prs.current().map_or("Azure DevOps".into(), |p| format!("Azure DevOps  {} into {}", p.source, p.target));
    } else if !app.branch().is_empty() {
        place = format!("{place}  {}", app.branch());
    }
    put_right(buf, area, 0, &fit_left(&place, area.width.saturating_sub(x + 2)), fg(TEAL));
}

const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

fn working_mark(frame: usize) -> &'static str {
    if set::get().on(Id::Spinner) { SPINNER[frame % SPINNER.len()] } else { "●" }
}

/// The mark in the list, and the words above the chat. Only the states worth noticing have a mark.
fn look(s: Status, frame: usize) -> (&'static str, &'static str, Color) {
    match s {
        Status::Working => (working_mark(frame), "working", BLUE),
        Status::Asking => ("?", "asking you something", AMBER),
        Status::Ready => ("", "", DIM),
        Status::Closed => ("", "not running", DIM),
    }
}

/// The same for a session, which may have stopped on a question.
fn look_at(app: &App, s: &Session) -> (&'static str, &'static str, Color) {
    if app.wants_reply(s) { ("…", "ended on a question", RESEARCH) } else { look(app.status(&s.id), app.frame) }
}

pub fn age(secs: i64) -> String {
    match secs.max(0) {
        s if s < 60 => "now".into(),
        s if s < 3600 => format!("{}m", s / 60),
        s if s < 86400 => format!("{}h", s / 3600),
        s => format!("{}d", s / 86400),
    }
}

/// "2h ago", or "just now".
pub fn ago(when: i64) -> String {
    match age(crate::app::now() - when) {
        a if a == "now" => "just now".into(),
        a => a + " ago",
    }
}

fn draw_sessions(app: &mut App, buf: &mut Buffer, area: Rect) {
    let head = inset(area, 1);
    let end = prs::draw_switch(app, buf, head);
    let asking = app.sessions.iter().filter(|s| app.status(&s.id) == Status::Asking).count();
    let wanting = app.sessions.iter().filter(|s| app.wants_reply(s)).count();
    // Both need fewer words to fit.
    let (asking, wanting) = match (asking, wanting) {
        (0, 0) => Default::default(),
        (a, 0) => (format!("? {a} asking"), String::new()),
        (0, 1) => (String::new(), "… 1 question".into()),
        (0, w) => (String::new(), format!("… {w} questions")),
        (a, w) => (format!("? {a}  "), format!("… {w}")),
    };
    // Better a short one than none, with four tabs beside it.
    let short = |s: &str| s.split(' ').take(2).collect::<Vec<_>>().join(" ");
    let (asking, wanting) = if end + 2 + width(&asking) + width(&wanting) > head.width { (short(&asking), short(&wanting)) } else { (asking, wanting) };
    // With five, there may only be room for the number.
    let tight = |s: String| if end + 1 + width(&asking) + width(&wanting) > head.width { s.replace(' ', "") } else { s };
    let (asking, wanting) = (tight(asking.clone()), tight(wanting.clone()));
    if end + 1 + width(&asking) + width(&wanting) <= head.width {
        let x = put(buf, head, head.width - width(&asking) - width(&wanting), 0, &asking, fg(AMBER));
        put(buf, head, x, 0, &wanting, fg(RESEARCH));
    }
    if app.sessions.is_empty() {
        let text = if app.archived_count > 0 {
            &format!("All archived. {} a shows them.", set::prefix())
        } else if app.live_known {
            &format!("None yet. {} n starts one.", set::prefix())
        } else { "Looking for sessions" };
        put(buf, head, 0, 1, text, fg(FAINT));
        return;
    }
    let now = crate::app::now();
    let entries = app.entries();
    let height = area.height as usize - 1;
    let mut scroll = app.session_scroll.min(entries.len().saturating_sub(height));
    if std::mem::take(&mut app.follow)
        && let Some(at) = entries.iter().position(|e| matches!(e, Entry::Session { at, .. } if Some(&app.sessions[*at].id) == app.selected.as_ref()))
    {
        // With the row above, which is often its ticket.
        scroll = scroll.min(at.saturating_sub(1)).max((at + 1).saturating_sub(height));
    }
    app.session_scroll = scroll;
    let lit = if app.file.is_some() || app.on_ticket() { FAINT_SELECTED } else { SELECTED };
    let widest = |e: &Entry| if let Entry::Ticket { ticket, .. } = e { width(ticket) } else { 0 };
    let ticket_width = entries.iter().map(widest).max().unwrap_or(0);
    let mut number = entries.iter().take(scroll).filter(|e| matches!(e, Entry::Session { .. })).count();
    for (row, e) in entries.iter().skip(scroll).take(height).enumerate() {
        let line = Rect { y: area.y + 1 + row as u16, height: 1, ..area };
        let text = inset(line, 1);
        let (s, filed) = match e {
            Entry::Heading(h) => {
                put(buf, text, 0, 0, h, fg(FAINT));
                continue;
            }
            Entry::Ticket { ticket, name, count, open, selected } => {
                if *selected && !open {
                    fill(buf, line, FAINT_SELECTED);
                }
                put(buf, text, 0, 0, if *open { "▾" } else { "▸" }, fg(FAINT));
                put(buf, text, 2, 0, ticket, fg(FAINT));
                let count = if *open { String::new() } else { count.to_string() };
                let x = ticket_width + 3;
                let shown = app.ticket.as_ref().is_some_and(|t| t.id == *ticket) && app.on_ticket();
                if shown {
                    fill(buf, line, SELECTED);
                }
                let room = text.width.saturating_sub(x);
                let right = ticket::progress(app, ticket, width(name), room).unwrap_or(vec![(fg(DIM), count)]);
                let room = room.saturating_sub(ticket::spans_width(&right) + 1);
                put(buf, text, x, 0, &fit(name, room), if shown { fg(WHITE).add_modifier(Modifier::BOLD) } else { fg(TEXT) });
                let mut at = x + room + 1;
                for (style, s) in &right {
                    at = put(buf, text, at, 0, s, *style);
                }
                continue;
            }
            Entry::Question(at) => {
                let s = &app.sessions[*at];
                if app.selected.as_ref() == Some(&s.id) {
                    fill(buf, line, lit);
                }
                put(buf, text, 4, 0, &fit(s.asked.as_deref().unwrap_or(""), text.width.saturating_sub(4)), fg(SOFT));
                continue;
            }
            Entry::Session { at, filed } => (&app.sessions[*at], *filed),
        };
        number += 1;
        let on = app.selected.as_ref() == Some(&s.id);
        if on {
            fill(buf, line, lit);
        }
        let x = if filed { 2 } else { 0 };
        let (glyph, _, colour) = look_at(app, s);
        put(buf, text, x, 0, &if number < 10 { number.to_string() } else { String::new() }, fg(FAINT));
        put(buf, text, x + 2, 0, glyph, fg(colour).add_modifier(Modifier::BOLD));
        let age = age(now - s.last_active);
        let mut style = fg(name_colour(s));
        if on {
            style = style.add_modifier(Modifier::BOLD);
        }
        // Something is running in its terminal.
        let busy = app.shells.get(&s.id).is_some_and(|s| s.running.is_some());
        let room = text.width.saturating_sub(x + 5 + width(&age) + if busy { 2 } else { 0 });
        let name = match s.kind {
            // The ticket above says the rest.
            Some(k) if filed && !s.ticket.is_empty() => k.label().into(),
            _ => fit_name(s, room),
        };
        put(buf, text, x + 4, 0, &name, style);
        put_right(buf, text, 0, &age, fg(DIM));
        if busy {
            put(buf, text, text.width.saturating_sub(width(&age) + 2), 0, "$", fg(GREEN));
        }
    }
}

/// A row of choices at the right, with the current one lit.
fn segments(buf: &mut Buffer, area: Rect, items: &[(&str, bool, Button)], buttons: &mut Vec<(Rect, Button)>) {
    let total: u16 = items.iter().map(|(t, ..)| width(t) + 2).sum();
    let mut x = area.width.saturating_sub(total);
    for (text, on, button) in items.iter().filter(|_| items.len() > 1) {
        let style = if *on { fg(WHITE).bg(SELECTED).add_modifier(Modifier::BOLD) } else { fg(DIM) };
        let from = x;
        x = put(buf, area, x, 0, &format!(" {text} "), style);
        buttons.push((Rect { x: area.x + from, y: area.y, width: x - from, height: 1 }, *button));
    }
}

fn draw_side_tabs(app: &mut App, buf: &mut Buffer, area: Rect) {
    let focused = app.focus == Focus::Files;
    let count = match app.reviews.get(&app.worktree()).filter(|r| r.loaded) {
        Some(r) => r.changed_files(),
        None => app.tree().changed().len(),
    };
    let word = if app.prs.on { "Changed" } else { "Changes" };
    let changes = if count > 0 { format!("{word} {count}") } else { word.into() };
    let mut tabs = [(if app.prs.on { "All files" } else { "Files" }, Side::Files), (changes.as_str(), Side::Changes)];
    if app.prs.on {
        tabs.reverse();
    }
    let mut x = 0;
    for (text, side) in tabs {
        let on = app.side == side;
        let style = if on { fg(WHITE).add_modifier(Modifier::BOLD | Modifier::UNDERLINED) } else { fg(DIM) };
        let style = if on && focused { style.fg(TEAL) } else { style };
        let from = x;
        x = put(buf, area, x, 0, text, style);
        app.buttons.push((Rect { x: area.x + from, y: area.y, width: x - from, height: 1 }, Button::Side(side)));
        x += 3;
    }
    if app.side == Side::Changes
        && let Some(r) = app.reviews.get(&app.worktree())
    {
        let seen = r.files.iter().filter(|f| app.seen.contains(&f.id)).count();
        if seen > 0 {
            put_right(buf, area, 0, &format!("{seen} of {} seen", r.files.len()), fg(DIM));
        }
    }
}

/// The changed files as folders.
fn draw_change_list(app: &mut App, buf: &mut Buffer, area: Rect) {
    if app.prs.on && app.prs.current().is_none() {
        app.change_list.clear();
        return;
    }
    let problem = app.prs.files_problem.as_ref().is_some_and(|(id, _)| Some(*id) == app.prs.selected);
    let (reviewing, seen) = (app.reviewing && app.file.is_none(), app.seen.clone());
    let r = app.review();
    let current = r.file().filter(|_| reviewing);
    let moved = r.list_file(current);
    let rows = r.tree(current, &seen);
    if rows.is_empty() {
        let text = if r.loaded { "Nothing has changed." } else if problem { "Couldn't compare them." } else { "Comparing" };
        put(buf, inset(area, 1), 0, 0, text, fg(FAINT));
    }
    // The file being read, or the closed folder it's in.
    let path = current.map(|c| r.files[c].path.clone());
    let at = rows.iter().rposition(|b| match b {
        Branch::File { at, .. } => Some(*at) == current,
        Branch::Folder { path: d, open, .. } => !open && path.as_ref().is_some_and(|p| p.starts_with(d)),
    });
    let height = area.height as usize;
    let mut scroll = app.list_scroll.min(rows.len().saturating_sub(height));
    if let Some(at) = at.filter(|_| moved) {
        scroll = scroll.min(at.saturating_sub(1)).max((at + 1).saturating_sub(height));
    }
    app.list_scroll = scroll;
    let r = app.review();
    for (y, (i, row)) in rows.iter().enumerate().skip(scroll).take(height).enumerate() {
        let line = Rect { y: area.y + y as u16, height: 1, ..area };
        let line_in = inset(line, 1);
        let counts = |buf: &mut Buffer, start: u16, note: &str, threads: usize, added: usize, removed: usize| {
            // Lined up on the right, so the totals read as columns.
            let removed = if removed > 0 { format!(" -{removed}") } else { String::new() };
            let plus = if added > 0 || !removed.is_empty() { format!("+{added}") } else { String::new() };
            // In a narrow list, the name matters more than the word.
            let room = line_in.width.saturating_sub(start + width(&plus) + width(&removed) + 3);
            let open = match threads {
                0 => String::new(),
                n if width(&format!("{n} open")) <= room => format!("{n} open"),
                n => format!("┃{n}"),
            };
            let parts = [(note.to_string(), DIM), (open, AMBER), (plus, change_colours().0.0)];
            let parts: Vec<_> = parts.into_iter().filter(|(t, _)| !t.is_empty()).collect();
            let total = parts.iter().map(|(t, _)| width(t) + 2).sum::<u16>().saturating_sub(2) + width(&removed);
            let mut x = line_in.width.saturating_sub(total);
            for (n, (text, colour)) in parts.iter().enumerate() {
                x = put(buf, line_in, if n > 0 { x + 2 } else { x }, 0, text, fg(*colour));
            }
            put(buf, line_in, x, 0, &removed, fg(minus()));
            line_in.width.saturating_sub(total)
        };
        let indent = |depth: usize| 2 + (depth as u16 * 2).min(line_in.width / 2);
        match row {
            Branch::Folder { name, depth, open, files, seen, added, removed, threads, .. } => {
                if at == Some(i) {
                    fill(buf, line, FAINT_SELECTED);
                }
                let all = seen == files;
                if all {
                    put(buf, line_in, 0, 0, "✓", fg(GREEN));
                }
                let note = if all || *files < 2 { String::new() } else { format!("{seen}/{files}") };
                let end = if *open { counts(buf, 0, &note, 0, 0, 0) } else { counts(buf, indent(*depth) + 2 + width(name), &note, *threads, *added, *removed) };
                let x = indent(*depth);
                put(buf, line_in, x, 0, if *open { "▾" } else { "▸" }, fg(FAINT));
                put(buf, line_in, x + 2, 0, &fit_left(name, end.saturating_sub(x + 3)), fg(if all { DIM } else { TEXT }));
            }
            Branch::File { at: f, depth } => {
                if at == Some(i) {
                    fill(buf, line, SELECTED);
                }
                let file = &r.files[*f];
                let seen = seen.contains(&file.id);
                if seen {
                    put(buf, line_in, 0, 0, "✓", fg(GREEN));
                }
                let threads = r.threads.iter().filter(|t| t.open && t.file.as_ref() == Some(&file.path)).count();
                let x = indent(*depth) + 2;
                let name = file.path.file_name().unwrap_or_default().to_string_lossy();
                let end = counts(buf, x + width(&name), "", threads, file.added, file.removed);
                let colour = match file.what {
                    _ if seen => DIM,
                    diff::What::New => GREEN,
                    diff::What::Edited => BLUE,
                    diff::What::Same => TEXT,
                    diff::What::Deleted => RED,
                };
                put(buf, line_in, x, 0, &fit(&name, end.saturating_sub(x + 1)), fg(colour));
            }
        }
    }
    app.change_list = rows.into_iter().skip(scroll).take(height).collect();
}

/// One row of a comparison: both line numbers, the sign and the text.
fn draw_diff_row(buf: &mut Buffer, line: Rect, l: &DiffLine, row: &Row, lit: bool) {
    let (sign, colour, bg) = match l.kind {
        diff::Kind::Same => ("", TEXT, None),
        diff::Kind::Added => ("+", change_colours().0.0, Some(change_colours().0.1)),
        diff::Kind::Removed => ("-", change_colours().1.0, Some(change_colours().1.1)),
    };
    if let Some(bg) = if lit { Some(SELECTED) } else { bg } {
        buf.set_style(line, Style::new().bg(bg));
    }
    if row.first {
        let number = |n: Option<usize>| n.map_or(String::new(), |n| n.to_string());
        put(buf, line, 0, 0, &format!("{:>5} {:>5}", number(l.old), number(l.new)), fg(FAINT));
        put(buf, line, DIFF_GUTTER - 2, 0, sign, fg(colour));
    }
    let mut x = DIFF_GUTTER;
    for (colour, text) in &row.text {
        x = put(buf, line, x, 0, text, fg(*colour));
    }
}

/// The open file with its changes in place.
fn draw_changes(f: &mut FileView, buf: &mut Buffer, area: Rect) {
    f.lay_out_changes(area.width.saturating_sub(DIFF_GUTTER));
    let mut drawn = Vec::new();
    if let Some(d) = f.diff() {
        for (y, row) in f.diff_rows().iter().enumerate().skip(f.scroll).take(area.height as usize) {
            let line = Rect { y: area.y + (y - f.scroll) as u16, height: 1, ..area };
            if let At::Item(_, i) = row.at
                && let Item::Line(l) = &d.items[i]
            {
                draw_diff_row(buf, line, l, row, false);
            }
            drawn.push(f.diff_line(y));
        }
    }
    (f.drawn, f.links) = (drawn, vec![]);
}

/// What you last said, above what Claude has changed since.
fn draw_reply(app: &App, buf: &mut Buffer, area: Rect) {
    let (Some(r), Some(s)) = (app.reply(), app.current()) else { return };
    fill(buf, area, BAR);
    let working = matches!(app.status(&s.id), Status::Working | Status::Asking);
    let then = if working { "Claude hasn't finished yet".to_string() } else { format!("Claude finished {}", ago(s.last_active)) };
    put(buf, area, 0, 0, "┃", fg(BLUE));
    put(buf, area, 0, 1, "┃", fg(BLUE));
    put(buf, area, 2, 0, &fit(&format!("You replied {}. {then}. This is what has changed in between.", ago(r.at)), area.width - 3), fg(DIM));
    // The transcript may not have caught up with the reply.
    let said = s.said.as_ref().filter(|(at, _)| *at >= r.at - 5).map_or("", |(_, t)| t);
    put(buf, area, 2, 1, &fit(said, area.width - 3), fg(TEXT));
}

fn draw_review(app: &mut App, buf: &mut Buffer, title: Rect, area: Rect) {
    let seen = app.seen.clone();
    let focused = app.focus == Focus::Main;
    let on_pr = app.prs.on;
    let problem = app.prs.files_problem.clone().filter(|(id, _)| on_pr && Some(*id) == app.prs.selected).map(|(_, e)| e);
    let newer = app.prs.current().and_then(|p| app.prs.since(p)).is_some();
    let replied = app.reply().is_some();
    let r = app.review();
    r.lay_out(area.width.saturating_sub(DIFF_GUTTER) as usize, &seen);
    let x = if on_pr { 0 } else { put(buf, title, 0, 0, "Changes", fg(WHITE).add_modifier(Modifier::BOLD)) + 2 };
    let (added, removed) = r.files.iter().fold((0, 0), |(a, d), f| (a + f.added, d + f.removed));
    let files = if r.changed_files() == 1 { "1 file".into() } else { format!("{} files", r.changed_files()) };
    if r.loaded && !r.files.is_empty() {
        let x = put(buf, title, x, 0, &files, fg(DIM));
        let x = put(buf, title, x + 2, 0, &format!("+{added}"), fg(plus()));
        if removed > 0 {
            put(buf, title, x + 1, 0, &format!("-{removed}"), fg(minus()));
        }
    }
    if r.files.is_empty() {
        let text = match (r.loaded, r.scope) {
            (false, _) if problem.is_none() => "Comparing",
            _ if problem.is_some() => "",
            (_, Scope::Branch) if on_pr => "This pull request changes nothing.",
            (_, Scope::SinceLooked) => "Nothing has changed since you last looked.",
            (_, Scope::Branch) => "This worktree has no changes.",
            (_, Scope::Uncommitted) => "Everything is committed.",
            (_, Scope::SinceReply) if replied => "Nothing has changed since you last replied.",
            (_, Scope::SinceReply) => "This fills in from the next time you reply to Claude here.",
        };
        put(buf, area, 1, 1, text, fg(DIM));
        for (y, l) in crate::review::words(problem.as_deref().unwrap_or(""), area.width as usize - 2).iter().enumerate() {
            put(buf, area, 1, 1 + y as u16, l, fg(AMBER));
        }
    }
    let picked = r.selection();
    for (y, row) in r.rows().iter().enumerate().skip(r.scroll).take(area.height as usize) {
        let line = Rect { y: area.y + (y - r.scroll) as u16, height: 1, ..area };
        let lit = picked.contains(&y) && (focused || r.anchor.is_some());
        let faint = |buf: &mut Buffer, text: &str| {
            if lit {
                fill(buf, line, SELECTED);
            }
            put(buf, line, DIFF_GUTTER, 0, text, fg(FAINT));
        };
        match row.at {
            At::Space => {}
            At::Head(f) => {
                let file = &r.files[f];
                fill(buf, line, if lit { SELECTED } else { BAR });
                let line = inset(line, 1);
                put(buf, line, 0, 0, if r.is_folded(file, &seen) { "▸" } else { "▾" }, fg(FAINT));
                let name = file.path.file_name().unwrap_or_default().to_string_lossy();
                let folder = file.path.parent().map(|p| p.to_string_lossy().into_owned()).filter(|p| !p.is_empty());
                let folder = folder.map(|p| p + "/").unwrap_or_default();
                let x = put(buf, line, 2, 0, &fit_left(&folder, line.width.saturating_sub(width(&name) + 34)), fg(DIM));
                let x = put(buf, line, x, 0, &name, fg(WHITE).add_modifier(Modifier::BOLD));
                let what = match file.what {
                    diff::What::New => "new",
                    diff::What::Edited => "",
                    diff::What::Same => "not changed",
                    diff::What::Deleted => "deleted",
                };
                let x = put(buf, line, x + 2, 0, &format!("+{}", file.added), fg(plus()));
                let x = if file.removed > 0 { put(buf, line, x + 1, 0, &format!("-{}", file.removed), fg(minus())) } else { x };
                put(buf, line, x + 2, 0, what, fg(match file.what {
                    diff::What::New => GREEN,
                    diff::What::Same => DIM,
                    _ => RED,
                }));
                if seen.contains(&file.id) {
                    put_right(buf, line, 0, "✓ seen", fg(GREEN));
                }
            }
            At::Message(f) => faint(buf, r.files[f].message.as_deref().unwrap_or("")),
            At::Item(f, i) => match &r.files[f].items[i] {
                Item::Skipped(1) => faint(buf, "1 unchanged line"),
                Item::Skipped(n) => faint(buf, &format!("{n} unchanged lines")),
                Item::Line(l) => draw_diff_row(buf, line, l, row, lit),
            },
            At::Thread(_, t) => {
                if lit {
                    fill(buf, line, SELECTED);
                }
                let open = r.threads[t].open;
                let x = put(buf, line, DIFF_GUTTER - 2, 0, "┃ ", fg(if open { TEAL } else { LINE }));
                let start = y == 0 || r.rows()[y - 1].at != row.at;
                let tail = if !start { "" } else if open { "open" } else { "resolved" };
                let colour = if !open || row.first { DIM } else { TEXT };
                for (_, text) in &row.text {
                    put(buf, line, x, 0, &fit(text, line.width.saturating_sub(x + width(tail) + 3)), fg(colour));
                }
                put(buf, line, line.width.saturating_sub(width(tail) + 1), 0, tail, fg(if open { TEAL } else { DIM }));
            }
            At::Note(_, n) => {
                let note = &r.notes[n];
                // All of it lights up, as the keys work on all of it.
                let lit = focused && r.rows().get(r.cursor).is_some_and(|c| c.at == row.at);
                if lit {
                    fill(buf, line, SELECTED);
                }
                let (tail, colour) = match (note.sent, note.done, note.change()) {
                    (None, ..) if lit => ("Enter edits, x deletes", AMBER),
                    (None, ..) => (if on_pr { "not posted" } else { "not sent" }, AMBER),
                    (_, true, _) => ("done", DIM),
                    (.., Moved::Yes) => ("changed since, have a look", AMBER),
                    (.., Moved::Near) => ("changed nearby, have a look", AMBER),
                    (.., Moved::No) => ("sent, not changed yet", BLUE),
                };
                let mut x = put(buf, line, DIFF_GUTTER - 2, 0, "┃ ", fg(if note.done { LINE } else { colour }));
                for (c, text) in &row.text {
                    x = put(buf, line, x, 0, text, fg(*c));
                }
                if row.first {
                    if let Some(at) = note.sent.filter(|_| !note.done) {
                        let x = put(buf, line, x, 0, "You", fg(WHITE).add_modifier(Modifier::BOLD));
                        put(buf, line, x, 0, &format!(", {}, {}", ago(at), note.lines()), fg(DIM));
                    }
                    put(buf, line, line.width.saturating_sub(width(tail) + 1), 0, tail, fg(colour));
                }
            }
        }
    }
    let scope = r.scope;
    let mut scopes = match (on_pr, newer) {
        (true, false) => return,
        (true, true) => vec![("Everything", Scope::Branch), ("Since you last looked", Scope::SinceLooked)],
        _ => vec![("All on branch", Scope::Branch), ("Not committed", Scope::Uncommitted), ("Since you replied", Scope::SinceReply)],
    };
    if !on_pr && title.width < 80 {
        scopes = vec![("Branch", Scope::Branch), ("Uncommitted", Scope::Uncommitted), ("New", Scope::SinceReply)];
    }
    let scopes: Vec<_> = scopes.into_iter().map(|(t, s)| (t, s == scope, Button::Scope(s))).collect();
    segments(buf, title, &scopes, &mut app.buttons);
}

fn draw_files(app: &mut App, buf: &mut Buffer, area: Rect) {
    let focused = app.focus == Focus::Files;
    let open = app.file.as_ref().map(|f| f.path.clone());
    let t = app.tree();
    let height = area.height as usize;
    if t.selected < t.scroll {
        t.scroll = t.selected;
    } else if t.selected >= t.scroll + height {
        t.scroll = t.selected + 1 - height.max(1);
    }
    for (row, (i, r)) in t.rows.iter().enumerate().skip(t.scroll).take(height).enumerate() {
        let line = Rect { y: area.y + row as u16, height: 1, ..area };
        if open.as_ref() == Some(&r.path) || (focused && i == t.selected) {
            fill(buf, line, SELECTED);
        }
        let line = inset(line, 1);
        let x = (r.depth as u16 * 2).min(line.width / 2);
        let arrow = if !r.is_dir { " " } else if r.open { "▾" } else { "▸" };
        put(buf, line, x, 0, arrow, fg(FAINT));
        let (tag, colour) = match r.change {
            Some(Change::New) => ("new", GREEN),
            Some(Change::Edited) => ("edited", BLUE),
            None if r.has_changes && !r.open => ("•", TEXT),
            None => ("", TEXT),
        };
        let room = line.width.saturating_sub(x + 3 + width(tag));
        put(buf, line, x + 2, 0, &fit(&r.name, room), fg(colour));
        put_right(buf, line, 0, tag, fg(if r.is_dir { BLUE } else { colour }));
    }
}

fn draw_file(app: &mut App, buf: &mut Buffer, title: Rect, area: Rect) {
    let mode = app.mode();
    let Some(f) = &mut app.file else { return };
    let rel = f.path.strip_prefix(&f.worktree).unwrap_or(&f.path);
    let name = rel.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut folder = rel.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    if !folder.is_empty() {
        folder.push('/');
    }
    let x = put(buf, title, 0, 0, &fit_left(&folder, title.width.saturating_sub(width(&name) + 40)), fg(DIM));
    let x = put(buf, title, x, 0, &name, fg(WHITE).add_modifier(Modifier::BOLD));
    let mut modes = vec![];
    if f.has_preview() {
        modes.push(("Preview", Mode::Preview));
    }
    if f.diff().is_some() {
        modes.push((if f.has_preview() { "Source" } else { "File" }, Mode::Source));
        modes.push(("Changes", Mode::Changes));
    } else if f.has_preview() {
        modes.push(("Source", Mode::Source));
    }
    let modes: Vec<_> = modes.into_iter().map(|(t, m)| (t, m == mode, Button::Mode(m))).collect();
    segments(buf, title, &modes, &mut app.buttons);
    let count = f.diff().map(|d| (d.added, d.removed));
    if let Some((added, removed)) = count {
        let x = put(buf, title, x + 2, 0, &format!("+{added}"), fg(plus()));
        put(buf, title, x + 1, 0, &if removed > 0 { format!("-{removed}") } else { String::new() }, fg(minus()));
    }
    match mode {
        Mode::Preview => return draw_preview(f, buf, area),
        Mode::Changes => return draw_changes(f, buf, area),
        Mode::Source => {}
    }
    let Some(doc) = &f.doc else { return };
    if let Some(m) = &doc.message {
        put(buf, area, 1, 1, m, fg(DIM));
        return;
    }
    if doc.lines.is_empty() {
        put(buf, area, 1, 1, "This file is empty.", fg(DIM));
        return;
    }
    let mut drawn = Vec::new();
    let gutter = doc.lines.len().to_string().len().max(3) as u16;
    let start = gutter + 3;
    let mut y = 0;
    for (i, line) in doc.lines.iter().enumerate().skip(f.scroll) {
        if y >= area.height {
            break;
        }
        drawn.push(i + 1);
        put(buf, area, 0, y, &format!("{:>w$}", i + 1, w = gutter as usize), fg(FAINT));
        let marked = doc.marks.has(i + 1);
        if marked {
            put(buf, area, gutter + 1, y, "▎", fg(plus()));
        }
        let mut x = start;
        'line: for (colour, text) in line {
            for c in text.chars() {
                let w = c.width().unwrap_or(0) as u16;
                if w == 0 {
                    continue;
                }
                if x + w > area.width {
                    y += 1;
                    x = start;
                    if y >= area.height {
                        break 'line;
                    }
                    drawn.push(i + 1);
                    if marked {
                        put(buf, area, gutter + 1, y, "▎", fg(plus()));
                    }
                }
                buf[(area.x + x, area.y + y)].set_char(c).set_fg(*colour);
                x += w;
            }
        }
        y += 1;
    }
    (f.drawn, f.links) = (drawn, vec![]);
}

fn draw_preview(f: &mut FileView, buf: &mut Buffer, area: Rect) {
    // Column 0 is for change marks, and the text starts after a space.
    let text = Rect { x: area.x + 2, width: area.width.saturating_sub(3), ..area };
    f.lay_out(text.width);
    if f.rows().is_empty() {
        put(buf, area, 1, 1, "This file is empty.", fg(DIM));
    }
    let (mut drawn, mut links) = (vec![], vec![]);
    for (y, row) in f.rows().iter().skip(f.scroll).take(area.height as usize).enumerate() {
        let y = y as u16;
        drawn.push(row.line);
        links.extend(row.links.iter().map(|(c, to)| (y, c.start as u16 + 2..c.end as u16 + 2, to.clone())));
        if row.changed {
            put(buf, area, 0, y, "▎", fg(plus()));
        }
        let mut x = 0;
        for (style, s) in &row.spans {
            x = put(buf, text, x, y, s, *style);
        }
        if let Some((from, bg)) = row.bg {
            let from = from.min(text.width);
            buf.set_style(Rect { x: text.x + from, y: text.y + y, width: text.width - from, height: 1 }, Style::new().bg(bg));
        }
    }
    (f.drawn, f.links) = (drawn, links);
}

/// The switch between a chat and its terminal. Returns the room that's left for the title.
fn chat_or_shell(app: &mut App, buf: &mut Buffer, title: Rect) -> Rect {
    let on = app.on_shell();
    // Something worth going back for.
    let mark = app.current().map_or("", |s| look_at(app, s).0);
    let chat = if on && !mark.is_empty() { format!("Chat {mark}") } else { "Chat".into() };
    let shell = if app.shell().is_some_and(|s| s.running.is_some()) { "Terminal $" } else { "Terminal" };
    segments(buf, title, &[(&chat, !on, Button::Shell(false)), (shell, on, Button::Shell(true))], &mut app.buttons);
    Rect { width: title.width.saturating_sub(width(&chat) + width(shell) + 6), ..title }
}

/// A chat's own terminal.
fn draw_shell(app: &mut App, buf: &mut Buffer, title: Rect, area: Rect) -> Option<Position> {
    let title = chat_or_shell(app, buf, title);
    let s = app.current()?;
    let name = fit_name(s, title.width);
    let x = put(buf, title, 0, 0, &name, fg(if s.kind.is_some() { name_colour(s) } else { WHITE }).add_modifier(Modifier::BOLD));
    let Some(t) = app.shell() else {
        put(buf, area, 1, 1, "This terminal has closed. Press Enter for a new one.", fg(DIM));
        return None;
    };
    // Only when it isn't where the files on the left are.
    if t.dir != app.worktree() {
        let place = app.short(&t.dir);
        put(buf, title, x + 2, 0, &fit(&format!("opened in {place}"), title.width.saturating_sub(x + 2)), fg(AMBER));
    }
    let cursor = t.term.draw(area, buf, fg(TEXT).bg(BG));
    if let Some(p) = &t.picked {
        let from = area.y + p.rows.0;
        let row = |y: u16| (area.x..area.right()).map(|x| buf[(x, y)].symbol().chars().next().unwrap_or(' ')).collect::<Vec<_>>();
        if from + p.shown.len() as u16 <= area.bottom() && p.shown.iter().zip(from..).all(|(l, y)| row(y) == *l) {
            buf.set_style(Rect { y: from, height: p.shown.len() as u16, ..area }, Style::new().bg(SELECTED));
        }
    }
    cursor
}

fn draw_chat(app: &mut App, buf: &mut Buffer, title: Rect, area: Rect) -> Option<Position> {
    let title = if app.prs.on || app.current().is_none() { title } else { chat_or_shell(app, buf, title) };
    let app = &*app;
    let Some(s) = app.current() else {
        if app.prs.on {
            prs::draw_no_session(app, buf, area);
            return None;
        }
        put(buf, area, 1, 1, &format!("{} n starts a session.", set::prefix()), fg(DIM));
        return None;
    };
    let (_, state, colour) = look_at(app, s);
    // A pull request's own title and tabs are there already.
    let title = if app.prs.on { Rect { width: 0, ..title } } else { title };
    let x = put(buf, title, 0, 0, &fit_name(s, title.width.saturating_sub(width(state) + 2)), fg(if s.kind.is_some() { name_colour(s) } else { WHITE }).add_modifier(Modifier::BOLD));
    if x + width(state) < title.width {
        put_right(buf, title, 0, state, fg(colour));
    }
    if let Some(t) = app.terms.get(&s.id) {
        return t.draw(area, buf, fg(TEXT).bg(BG));
    }
    let mut lines: Vec<String> = Vec::new();
    if let Some(n) = app.notes.get(&s.id) {
        lines.extend(n.lines().map(String::from));
        lines.extend([String::new(), "Press Enter to try again.".into()]);
    } else if !app.live_known {
        lines.push("Checking whether this session is open somewhere else".into());
    } else if app.is_elsewhere(&s.id) {
        lines.push("This session is open in another terminal.".into());
        lines.push(String::new());
        lines.push("You can browse its files here as it works.".into());
        lines.push("To chat here instead, close it there, then press Enter.".into());
    } else {
        lines.push("Press Enter to open this session.".into());
        if app.live_failed {
            lines.push(String::new());
            lines.push("Claude Code couldn't say which sessions are open in other terminals.".into());
            lines.push("Make sure this one isn't before you open it.".into());
        }
    }
    for (y, l) in lines.iter().enumerate() {
        put(buf, area, 1, 1 + y as u16, l, fg(if y == 0 { TEXT } else { DIM }));
    }
    None
}

/// Every key after Ctrl-G, most useful first.
fn keys(app: &App) -> Vec<(String, &'static str)> {
    let n = app.numbered().len().clamp(1, 9);
    let numbers = if n == 1 { "1".into() } else { format!("1-{n}") };
    [
        (numbers.as_str(), "switch"),
        ("Space", "anything"),
        ("n", "new session"),
        ("c", "chat"),
        ("`", if app.on_shell() { "chat" } else { "terminal" }),
        ("i", "ticket"),
        ("N", "next step"),
        ("T", if app.items.on { "sessions" } else { "tickets" }),
        ("A", if app.aws.on { "sessions" } else { "AWS" }),
        ("e", "files"),
        ("d", "changes"),
        ("o", "overview"),
        ("r", if app.prs.on { "sessions" } else { "pull requests" }),
        ("l", if app.pipes.on { "sessions" } else { "pipelines" }),
        ("/", "find file"),
        ("f", "find text"),
        ("b", if app.hide_side { "show side" } else { "hide side" }),
        ("s", "search chats"),
        ("x", "open or close tickets"),
        (",", "settings"),
        ("w", "worktree"),
        ("t", "tidy worktrees"),
        ("a", if app.show_archived { "hide archived" } else { "show archived" }),
        ("p", "Markdown source"),
        ("m", if app.mouse { "select text" } else { "mouse back on" }),
        ("q", "quit"),
    ]
    .into_iter()
    .filter(|(k, _)| match *k {
        "o" => app.prs.on,
        "r" | "l" | "T" => app.prs.remote.is_some(),
        "A" => app.aws_here(),
        _ => true,
    })
    .map(|(k, w)| (k.to_string(), if app.prs.on && k == "c" { "Claude" } else { w }))
    .collect()
}

fn pipe_keys(app: &App) -> Vec<(&'static str, String)> {
    let mut keys: Vec<(&str, &str)> = Vec::new();
    if app.pipes.run.is_some_and(|r| app.pipes.for_you(r) > 0) {
        keys.push(("A", "approve or reject"));
    }
    let failed = app.pipes.current_stage().is_some_and(|s| s.state == crate::pipes::State::Failed);
    match app.pipes.tab {
        _ if app.pipes.run.is_none() => {}
        PipeTab::Stages => keys.extend([("Up Down", "stage"), ("Enter", "log")]),
        PipeTab::Log => keys.extend([("Enter", "open or close a step"), ("n N", "next, previous error")]),
        PipeTab::Inside => keys.push(("Tab", "stages")),
    }
    if failed && app.pipes.tab != PipeTab::Inside {
        keys.push(("c", "ask Claude why"));
    }
    if app.pipes.run.is_some() {
        keys.extend([("] [", "run"), ("} {", "pipeline"), ("w", "open on the web")]);
    }
    keys.push(("R", "refresh"));
    keys.push(("Esc", if app.pipes.tab == PipeTab::Stages { "back to sessions" } else { "stages" }));
    keys.into_iter().map(|(k, w)| (k, w.to_string())).collect()
}

/// Keys for the file or the review on screen, which need no Ctrl-G.
fn local_keys(app: &App, buf: &mut Buffer, area: Rect) {
    let keys: Vec<(&str, String)> = if app.pipes.on {
        pipe_keys(app)
    } else if let Some(f) = &app.file {
        let mut keys = Vec::new();
        if f.marked.is_some() {
            keys.extend([("Enter", "comment on these lines".to_string()), ("Esc", "clear".into())]);
        }
        let kept = app.reviews.get(&app.worktree()).map_or(0, |r| r.unsent());
        if kept > 0 && !app.prs.on {
            keys.push(("S", format!("send {kept} comment{}", if kept == 1 { "" } else { "s" })));
        }
        if f.diff().is_some() {
            keys.push(("d", if app.mode() == Mode::Changes { "without changes" } else { "with changes" }.into()));
        }
        if app.mode() == Mode::Changes && app.find.is_empty() {
            keys.push(("n N", "next, previous change".into()));
        } else if !app.find.is_empty() {
            keys.push(("n N", "next, previous match".into()));
        }
        keys.extend([("] [", "changed files".into()), ("f", "find".into()), ("v", "select".into())]);
        if f.marked.is_none() {
            let back = if app.reviewing { "back to changes" } else if app.prs.on { "back to overview" } else if app.ticket.is_some() { "back to ticket" } else if app.from_shell() { "back to terminal" } else { "back to chat" };
            keys.push(("Esc", back.into()));
        }
        keys
    } else if app.on_ticket() {
        // Only an open ticket in Azure DevOps has one to change.
        let status = app.ticket.as_ref().is_some_and(|t| app.items.for_ticket(&t.id).is_some());
        let all = [("N", "next step"), ("Enter", "open the session"), ("p", "plan"), ("d", "changes"), ("t", "status"), ("Up Down", "phase"), ("Esc", "back to chat")];
        all.into_iter().filter(|(k, _)| *k != "t" || status).map(|(k, w)| (k, w.to_string())).collect()
    } else if app.prs.on && !app.reviewing {
        let mut keys: Vec<(&str, String)> = Vec::new();
        if let Some(p) = app.prs.current() {
            keys.extend([("Tab", "changes".to_string()), ("] [", "next, previous".into()), ("r", "review with Claude".into())]);
            if p.group != crate::prs::Group::Yours {
                keys.push(("V", "vote".into()));
            }
            keys.push(("w", "open on the web".into()));
        }
        keys.extend([("R", "refresh".into()), ("Esc", "back to sessions".into())]);
        keys
    } else {
        let r = app.reviews.get(&app.worktree());
        let (notes, check) = r.map_or((0, 0), |r| (r.unsent(), r.to_check()));
        if let Some(n) = r.and_then(|r| Some(&r.notes[r.note()?])).filter(|n| n.sent.is_some()) {
            let done = if n.done { "not finished with" } else { "looks right" };
            return keys_and_more(buf, area, &[("v", done.to_string()), ("Enter", "say more".into()), ("x", "take it away".into()), ("c C", "next, previous comment".into()), ("o", "open file".into())]);
        }
        let mut keys = vec![("n N", "next, previous change".to_string()), ("] [", "file".into()), ("Space", "seen".into()), ("Enter", "comment".into())];
        if check > 0 {
            keys.insert(0, ("c", format!("{check} comment{} to check", if check == 1 { "" } else { "s" })));
        }
        if notes > 0 {
            let s = if notes == 1 { "" } else { "s" };
            keys.push(("S", if app.prs.on { format!("have Claude post {notes} comment{s}") } else { format!("send {notes} comment{s}") }));
        }
        if app.prs.on {
            keys.extend([("V", "vote".into()), ("Tab", "Claude".into())]);
        }
        keys.extend([("o", "open file".into()), ("Esc", if app.prs.on { "overview" } else if app.ticket.is_some() { "back to ticket" } else if app.from_shell() { "back to terminal" } else { "back to chat" }.into())]);
        keys
    };
    keys_and_more(buf, area, &keys);
}

fn keys_and_more(buf: &mut Buffer, area: Rect, keys: &[(&str, String)]) {
    let more = &format!("{} more", set::prefix());
    let mut x = 0;
    for (key, what) in keys {
        if x + width(key) + 1 + width(what) + 2 + width(more) > area.width {
            break;
        }
        x = put(buf, area, x, 0, key, fg(WHITE).add_modifier(Modifier::BOLD)) + 1;
        x = put(buf, area, x, 0, what, fg(SOFT)) + 2;
    }
    put_right(buf, area, 0, more, fg(DIM));
}

fn footer(app: &App, buf: &mut Buffer, area: Rect) {
    fill(buf, area, BAR);
    let area = inset(area, 1);
    if let Some((text, _)) = app.toast.as_ref().filter(|_| !app.prefix) {
        put(buf, area, 0, 0, &fit(text, area.width), fg(AMBER));
        return;
    }
    let area = match app.waiting() {
        0 => area,
        n => {
            let text = format!("{n} comment{} waiting for Claude", if n == 1 { "" } else { "s" });
            put_right(buf, area, 0, &text, fg(AMBER));
            Rect { width: area.width.saturating_sub(width(&text) + 2), ..area }
        }
    };
    // The keys you'd see here don't work while you're writing.
    if matches!(app.dialog, Some(Dialog::Comment(_))) {
        return;
    }
    if let Some(p) = app.settings.as_ref().filter(|_| !app.prefix) {
        return keys_and_more(buf, area, &settings::keys(app, p));
    }
    if app.on_shell() && !app.prefix && app.focus == Focus::Main {
        if let Some(p) = app.shell().and_then(|s| s.picked.as_ref()) {
            let n = p.lines();
            return keys_and_more(buf, area, &[("Enter", format!("give {n} line{} to Claude", if n == 1 { "" } else { "s" })), ("Esc", "let go".into())]);
        }
        let first = set::prefix();
        let bold = fg(WHITE).add_modifier(Modifier::BOLD);
        let x = put(buf, area, 0, 0, "Typing goes to the terminal", fg(SOFT)) + 3;
        let x = put(buf, area, x, 0, &format!("{first} `"), bold) + 1;
        let x = put(buf, area, x, 0, "chat", fg(SOFT)) + 3;
        let x = put(buf, area, x, 0, "Drag", bold) + 1;
        put(buf, area, x, 0, "over lines for Claude", fg(SOFT));
        put_right(buf, area, 0, &format!("{first} more"), fg(DIM));
        return;
    }
    if app.aws.on && !app.prefix {
        return keys_and_more(buf, area, &aws::keys(app));
    }
    if app.items.on && !app.prefix {
        return keys_and_more(buf, area, &items::keys(app));
    }
    if !app.prefix && app.focus == Focus::Main && (app.pipes.on || app.file.is_some() || app.reviewing || app.on_overview() || app.on_ticket()) {
        return local_keys(app, buf, area);
    }
    let lead = &if app.prefix { "Now press".to_string() } else { format!("{} then", set::prefix()) };
    let mut x = put(buf, area, 0, 0, lead, fg(if app.prefix { AMBER } else { TEXT })) + 2;
    let more = "? all keys";
    for (key, what) in keys(app) {
        if x + width(&key) + 1 + width(what) + 2 + width(more) > area.width {
            break;
        }
        x = put(buf, area, x, 0, &key, fg(WHITE).add_modifier(Modifier::BOLD)) + 1;
        x = put(buf, area, x, 0, what, fg(SOFT)) + 2;
    }
    let x = put(buf, area, x, 0, "?", fg(WHITE).add_modifier(Modifier::BOLD)) + 1;
    put(buf, area, x, 0, "all keys", fg(SOFT));
}

fn popup(buf: &mut Buffer, all: Rect, w: u16, h: u16) -> Rect {
    let h = h.min(all.height - 4);
    popup_at(buf, all, w, h, all.y + (all.height - h) / 4)
}

fn popup_at(buf: &mut Buffer, all: Rect, w: u16, h: u16, y: u16) -> Rect {
    let w = w.min(all.width - 4);
    let r = Rect { x: all.x + (all.width - w) / 2, y, width: w, height: h };
    Clear.render(r, buf);
    fill(buf, r, BAR);
    ratatui::widgets::Block::bordered().border_style(fg(rgb(0x5b6270))).render(r, buf);
    Rect { x: r.x + 2, y: r.y + 1, width: r.width - 4, height: r.height - 2 }
}

fn draw_dialog(app: &App, buf: &mut Buffer, all: Rect) -> Option<Position> {
    let bold = fg(WHITE).add_modifier(Modifier::BOLD);
    match app.dialog.as_ref()? {
        Dialog::Quit => {
            let running = app.running();
            let more = if running.is_empty() { 0 } else { running.len().min(6) as u16 + 2 };
            let a = popup(buf, all, 58, 7 + more);
            let n = app.terms.len();
            let busy = app.terms.keys().filter(|id| app.status(id) == Status::Working).count();
            put(buf, a, 0, 0, "Quit coded?", bold);
            let what = if n == 0 { "No sessions are open.".into() } else if n == 1 { "This closes 1 open session.".into() } else { format!("This closes {n} open sessions.") };
            put(buf, a, 0, 1, &what, fg(TEXT));
            match busy {
                _ if n == 0 => 0,
                0 => put(buf, a, 0, 2, "You can pick them up again next time.", fg(DIM)),
                1 => put(buf, a, 0, 2, "Claude is still working in 1 of them and will stop.", fg(AMBER)),
                b => put(buf, a, 0, 2, &format!("Claude is still working in {b} of them and will stop."), fg(AMBER)),
            };
            match app.waiting() + app.reviews.values().map(|r| r.unsent()).sum::<usize>() {
                0 => 0,
                1 => put(buf, a, 0, 3, "You'll lose 1 comment you haven't sent.", fg(AMBER)),
                c => put(buf, a, 0, 3, &format!("You'll lose {c} comments you haven't sent."), fg(AMBER)),
            };
            if more > 0 {
                put(buf, a, 0, 4, "It also stops these, in your terminals:", fg(AMBER));
                for (y, (name, place)) in running.iter().take(6).enumerate() {
                    let x = put(buf, a, 2, 5 + y as u16, name, fg(TEXT));
                    put(buf, a, x + 2, 5 + y as u16, &fit(place, a.width.saturating_sub(x + 2)), fg(DIM));
                }
            }
            put(buf, a, 0, 4 + more, "y quit    n stay", fg(TEXT));
            None
        }
        Dialog::Help => {
            let keys = keys(app);
            let pr = [
                ("Tab", "overview, changes, Claude"),
                ("], [", "next and previous, or file in the changes"),
                ("r", "have Claude review it"),
                ("S", "have Claude post your comments"),
                ("V", "vote"),
                ("u", "everything, or what's new since you last looked"),
                ("w, R", "open on the web, refresh"),
            ];
            let file = [
                ("d", "show changes in the open file, or not"),
                ("n, N", "next and previous change, or match"),
                ("], [", "next and previous changed file"),
                ("f", "find in the open file"),
                ("v, drag", "select lines, then Enter to comment"),
                ("Backspace", "back to the last file"),
                ("click", "open a path or link, in files and in the chat"),
            ];
            let pipe = [
                ("Tab", "stages, log, what's in it"),
                ("], [", "next and previous run"),
                ("}, {", "next and previous pipeline"),
                ("Enter", "a stage's log, or open and close a step"),
                ("n, N", "next and previous error"),
                ("A", "approve or reject"),
                ("c, w, R", "ask Claude why it failed, web, refresh"),
            ];
            let item = [
                ("s", "start work: mark it as yours, and start a session"),
                ("t, a, b", "change its status, who has it, or its board"),
                ("c", "comment on it"),
                ("/, B", "search, or show one board"),
                ("x", "open or close the groups"),
                ("i, N", "how far it has got, and its next step"),
                ("w, R", "open on the web, refresh"),
            ];
            let cloud = [
                ("Enter", "look closer, then its logs"),
                ("L", "logs"),
                ("/, F", "search, or show one group"),
                ("c, o", "in the logs: give an error to Claude, or open its file"),
                ("e", "in the logs: whether every environment has it"),
                ("E, t", "in the logs: only errors, and how far back"),
                ("P, w, R", "profile, open in AWS, refresh"),
            ];
            let (name, file) = if app.aws.on { ("In AWS", cloud) } else if app.items.on { ("In tickets", item) } else if app.pipes.on { ("In a pipeline", pipe) } else if app.prs.on { ("In a pull request", pr) } else { ("In a file", file) };
            // Side by side if they're too long for the window.
            let beside = (keys.len() + file.len() + 7) as u16 > all.height.saturating_sub(4) && all.width >= 124;
            let rows = if beside { keys.len().max(file.len()) + 5 } else { keys.len() + file.len() + 7 };
            let a = popup(buf, all, if beside { 120 } else { 66 }, rows as u16);
            let list = |buf: &mut Buffer, a: Rect, y: u16, name: &str, all: &[(String, &str)]| {
                put(buf, a, 0, y, name, bold);
                for (i, (k, what)) in all.iter().enumerate() {
                    put(buf, a, 0, y + 1 + i as u16, k, bold);
                    put(buf, a, 12, y + 1 + i as u16, what, fg(TEXT));
                }
                y + all.len() as u16 + 1
            };
            let file = file.map(|(k, what)| (k.to_string(), what));
            let mut y = list(buf, a, 0, &format!("After {}", set::prefix()), &keys);
            if beside {
                list(buf, Rect { x: a.x + 46, width: a.width - 46, ..a }, 0, name, &file);
            } else {
                y = list(buf, a, y + 1, name, &file);
            }
            put(buf, a, 0, y + 1, "Drag the dividers to resize. Any key closes this.", fg(DIM));
            None
        }
        Dialog::Profiles(at) => {
            aws::draw_profile_dialog(app, buf, all, *at);
            None
        }
        Dialog::Suggest(s) => {
            aws::draw_suggest(app, buf, all, s);
            None
        }
        Dialog::Give(g) => {
            aws::draw_give(app, buf, all, g);
            None
        }
        Dialog::Agree => {
            settings::draw_agree(buf, all);
            None
        }
        Dialog::Approve(a) => pipes::draw_approve(app, buf, all, a),
        Dialog::Vote { at, confirming, sending } => {
            prs::draw_vote(app, buf, all, *at, *confirming, *sending);
            None
        }
        Dialog::New(n) => {
            let found = n.matches.len() as u16;
            let claims = n.can_claim();
            let a = popup(buf, all, 74, 10 + found + claims as u16);
            put(buf, a, 0, 0, "New session", bold);
            let label = |buf: &mut Buffer, y: u16, field: Field, text: &str| {
                let on = n.field == field;
                if on {
                    fill(buf, Rect { y: a.y + y, height: 1, ..a }, SELECTED);
                }
                put(buf, a, 1, y, text, if on { fg(WHITE).add_modifier(Modifier::BOLD) } else { fg(DIM) });
            };
            const X: u16 = 14;
            label(buf, 2, Field::Skill, "Skill");
            let mut x = X;
            let kinds: Vec<Option<Kind>> = Kind::all().into_iter().map(Some).chain([None]).collect();
            let named = |k: Option<Kind>| k.map_or("None".into(), Kind::label);
            // With too many to fit, start far enough along to show the one that's picked.
            let on = kinds.iter().position(|k| *k == n.kind).unwrap_or(0);
            let from = (0..=on).find(|f| kinds[*f..=on].iter().map(|k| width(&named(*k)) + 3).sum::<u16>() <= a.width - X).unwrap_or(on);
            for k in kinds.into_iter().skip(from) {
                let (text, colour) = (named(k), k.map_or(TEXT, kind_colour));
                let style = if k == n.kind { fg(BG).bg(colour).add_modifier(Modifier::BOLD) } else { fg(DIM) };
                x = put(buf, a, x, 2, &format!(" {text} "), style) + 1;
            }
            label(buf, 3, Field::Ticket, "Ticket");
            let ticket = put(buf, a, X, 3, if n.find.is_empty() { &n.ticket } else { &n.find }, fg(TEXT));
            if n.ticket.is_empty() && n.find.is_empty() && app.items.list.is_some() {
                put(buf, a, X, 3, "a number, or words from its title", fg(FAINT));
            } else if !n.find.is_empty() && found == 0 {
                put_right(buf, a, 3, "no open ticket has that", fg(DIM));
            }
            for (y, i) in n.matches.iter().enumerate() {
                let line = Rect { x: a.x + X, y: a.y + 4 + y as u16, width: a.width - X, height: 1 };
                fill(buf, line, if y == n.match_at { SELECTED } else { PANEL });
                let (glyph, colour) = items::mark(&i.status);
                put(buf, line, 0, 0, glyph, fg(colour));
                let x = put(buf, line, 2, 0, &format!("{} ", i.id), fg(DIM));
                let who = if i.yours { "yours".into() } else { i.who.as_ref().map_or("nobody".into(), |w| w.name.clone()) };
                put(buf, line, x, 0, &fit(&i.title, line.width.saturating_sub(x + width(&who) + 1)), if y == n.match_at { bold } else { fg(TEXT) });
                put_right(buf, line, 0, &who, fg(DIM));
            }
            // What's below moves down to make room.
            let below = |y: u16| y + found;
            label(buf, below(4), Field::Description, "Description");
            let typed = fit_left(&n.description, a.width.saturating_sub(X + 1));
            let described = put(buf, a, X, below(4), &typed, fg(TEXT));
            if n.description.is_empty() {
                let hint = if n.about().is_empty() { "optional" } else { n.about() };
                put(buf, a, X, below(4), hint, fg(FAINT));
            }
            label(buf, below(5), Field::Place, "Where");
            let place = match &n.places[n.place] {
                Place::Existing(p) => format!("{}, which has this ticket", p.file_name().unwrap_or_default().to_string_lossy()),
                Place::NewWorktree => "its own new worktree".into(),
                Place::Main => "the main folder".into(),
            };
            put(buf, a, X, below(5), &fit(&place, a.width - X), fg(TEXT));
            if claims {
                label(buf, below(6), Field::Claim, "Azure");
                let x = put(buf, a, X, below(6), if n.claim { "[x] " } else { "[ ] " }, fg(if n.claim { GREEN } else { DIM }));
                put(buf, a, x, below(6), "mark it as mine and being worked on", fg(TEXT));
            }
            let keys = if n.find.is_empty() { "Enter start    Up/Down move    Left/Right change    Esc cancel" } else { "Enter pick it    Up/Down move    Esc cancel" };
            put(buf, a, 0, below(7) + claims as u16, keys, fg(DIM));
            match n.field {
                Field::Ticket => Some(Position::new(a.x + ticket, a.y + 3)),
                Field::Description => Some(Position::new(a.x + described.min(a.width - 1), a.y + below(4))),
                _ => None,
            }
        }
        Dialog::Comment(w) => comment::draw(app, w, buf),
        Dialog::Chats(c) => chats::draw(app, c, buf, all),
        Dialog::Item(d) => items::draw_dialog(app, d, buf, all),
        Dialog::Board(p) => items::draw_boards(app, p, buf, all),
        Dialog::Next(n) => ticket::draw_next(app, n, buf, all),
        Dialog::Find(text) => {
            let line = Rect { y: all.bottom() - 1, height: 1, ..all };
            Clear.render(line, buf);
            fill(buf, line, BAR);
            let line = inset(line, 1);
            let x = put(buf, line, 0, 0, "Find  ", bold);
            let x = put(buf, line, x, 0, &fit_left(text, line.width.saturating_sub(40)), fg(TEXT));
            let missing = app.toast.is_some() && !text.is_empty();
            let hint = if missing { "Not in this file" } else { "Enter keeps it, then n and N move between" };
            put_right(buf, line, 0, hint, fg(if missing { AMBER } else { DIM }));
            Some(Position::new(line.x + x, line.y))
        }
        Dialog::Tidy(t) => {
            let count = t.items.as_ref().map_or(1, Vec::len) as u16;
            let a = popup(buf, all, 104, (count + 6).max(9));
            put(buf, a, 0, 0, "Tidy worktrees", bold);
            let Some(items) = &t.items else {
                put(buf, a, 0, 2, "Checking each one for work that isn't saved anywhere else", fg(DIM));
                return None;
            };
            if items.is_empty() {
                put(buf, a, 0, 2, "There are none besides the main folder.", fg(DIM));
                return None;
            }
            let list = Rect { y: a.y + 2, height: a.height.saturating_sub(4), ..a };
            let now = crate::app::now();
            let from = t.selected.saturating_sub(list.height as usize - 1);
            for (row, (i, c)) in items.iter().enumerate().skip(from).take(list.height as usize).enumerate() {
                let line = Rect { y: list.y + row as u16, height: 1, ..list };
                if i == t.selected {
                    fill(buf, line, SELECTED);
                }
                let (what, colour) = match &c.state {
                    State::Merged => ("merged, or nothing new".to_string(), GREEN),
                    State::Unmerged(n) => (format!("{} not merged, branch stays", crate::tidy::count(*n)), AMBER),
                    State::Keep(why) => (format!("keep: {why}"), FAINT),
                };
                let keep = matches!(c.state, State::Keep(_));
                put(buf, line, 0, 0, if keep { "   " } else if c.picked { "[x]" } else { "[ ]" }, fg(TEXT));
                let name = c.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                let room = line.width.saturating_sub(46);
                put(buf, line, 4, 0, &fit(&name, room), fg(if keep { FAINT } else { TEXT }));
                put(buf, line, line.width.saturating_sub(40), 0, &fit(&what, 35), fg(colour));
                put_right(buf, line, 0, &age(now - c.last_commit), fg(DIM));
            }
            let picked = items.iter().filter(|c| c.picked).count();
            let s = if picked == 1 { "" } else { "s" };
            let (text, colour) = if t.removing {
                (format!("Removing {picked} worktree{s}"), AMBER)
            } else if t.confirming {
                (format!("Delete {picked} folder{s}, with ignored files like build output and .env? Branches stay.  y yes  n no"), AMBER)
            } else {
                ("Space pick    m pick all merged    Enter remove    Esc close".to_string(), DIM)
            };
            put(buf, a, 0, a.height - 1, &text, fg(colour));
            None
        }
        Dialog::Any(a) => Some(any::draw(app, buf, all, a)),
        Dialog::Pick(p) => {
            let a = popup(buf, all, if p.kind == PickKind::Text { 130 } else { 90 }, 20);
            let title = match p.kind {
                PickKind::File => "Find file  ",
                PickKind::Text => "Find text  ",
                PickKind::Worktree => "Show files from  ",
            };
            let x = put(buf, a, 0, 0, title, bold);
            let x = put(buf, a, x, 0, &fit_left(&p.query, a.width - x - 1), fg(TEXT));
            let list = Rect { y: a.y + 2, height: a.height - 2, ..a };
            if p.shown.is_empty() {
                let none = match p.kind {
                    PickKind::Text if p.busy => "Looking",
                    PickKind::Text if p.query.chars().count() < 2 => "Searches every file git doesn't ignore",
                    PickKind::File if p.items.is_empty() => "Looking for files",
                    _ => "Nothing matches",
                };
                put(buf, list, 0, 0, none, fg(DIM));
            }
            let from = p.selected.saturating_sub(list.height as usize - 1);
            for (row, (i, item)) in p.shown.iter().enumerate().skip(from).take(list.height as usize).enumerate() {
                if i == p.selected {
                    fill(buf, Rect { y: list.y + row as u16, height: 1, ..list }, SELECTED);
                }
                let label = &p.items[*item].0;
                if p.kind == PickKind::Text {
                    let place = fit_left(label, list.width / 2);
                    let x = put(buf, list, 0, row as u16, &place, fg(TEAL));
                    put(buf, list, x + 2, row as u16, &fit(&p.items[*item].1, list.width.saturating_sub(x + 2)), fg(TEXT));
                    continue;
                }
                let text = if matches!(p.kind, PickKind::File) { fit_left(label, list.width) } else { fit(label, list.width) };
                put(buf, list, 0, row as u16, &text, fg(TEXT));
            }
            Some(Position::new(a.x + x.min(a.width - 1), a.y))
        }
    }
}

/// The nearest of the 256 standard colours, for terminals without full colour.
fn to_256(c: Color) -> Color {
    let Color::Rgb(r, g, b) = c else { return c };
    // Too dark to tell apart by the sums below.
    match c {
        ADDED => return Color::Indexed(22),
        REMOVED => return Color::Indexed(52),
        ADDED_BLUE => return Color::Indexed(17),
        REMOVED_ORANGE => return Color::Indexed(58),
        _ => {}
    }
    let (lo, hi) = (r.min(g).min(b), r.max(g).max(b));
    if hi - lo < 24 {
        let v = (r as u16 + g as u16 + b as u16) / 3;
        return match v {
            0..=4 => Color::Indexed(16),
            v if v > 243 => Color::Indexed(231),
            v => Color::Indexed(232 + ((v.saturating_sub(3)) / 10).min(23) as u8),
        };
    }
    let step = |v: u8| if v < 48 { 0 } else if v < 115 { 1 } else { (v - 35) / 40 };
    Color::Indexed(16 + 36 * step(r) + 6 * step(g) + step(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortens_text_from_either_end() {
        assert_eq!(fit("abcdef", 4), "abc…");
        assert_eq!(fit_left("abcdef", 4), "…def");
        assert_eq!(fit("abc", 3), "abc");
        assert_eq!(fit("日本語", 4), "日…");
    }

    #[test]
    fn keeps_dark_colours_dark_in_256() {
        assert_eq!(to_256(BG), Color::Indexed(234));
        assert_eq!(to_256(WHITE), Color::Indexed(231));
    }
}
