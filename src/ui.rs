//! Drawing. Nothing here changes what the app does, apart from noting where things are.
use crate::app::{App, Areas, Dialog, FileView, Focus, PickKind};
use crate::naming::Kind;
use crate::repo::Change;
use crate::sessions::Session;
use crate::sessions::Status;
use crate::viewer::TEXT;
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
const DIM: Color = rgb(0xa3a9b5);
const FAINT: Color = rgb(0x8f96a3);
const WHITE: Color = rgb(0xffffff);
const TEAL: Color = rgb(0x7fd1c1);
const GREEN: Color = rgb(0x8fd19e);
const BLUE: Color = rgb(0x8ab8ff);
const AMBER: Color = rgb(0xf2b866);

// Kept apart from the status colours: amber is "your turn" and blue is "working".
const RESEARCH: Color = rgb(0xc9a6f5);
const PLAN: Color = rgb(0x5fd7e0);
const IMPLEMENT: Color = rgb(0xff9fb2);

fn name_colour(s: &Session) -> Color {
    match s.kind {
        _ if s.archived => FAINT,
        Some(Kind::Research) => RESEARCH,
        Some(Kind::Plan) => PLAN,
        Some(Kind::Implement) => IMPLEMENT,
        None => TEXT,
    }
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
    let left_w = (all.width * 30 / 100).clamp(28, 56);
    let body = Rect { y: all.y + 2, height: all.height - 3, ..all };
    let left = Rect { width: left_w, ..body };
    let right = Rect { x: left_w + 1, width: all.width - left_w - 1, ..body };

    header(app, buf, Rect { height: 1, ..all });
    for x in all.x..all.right() {
        buf[(x, all.y + 1)].set_symbol("─").set_fg(LINE);
    }
    for y in body.y..body.bottom() {
        buf[(left_w, y)].set_symbol("│").set_fg(LINE);
    }
    buf[(left_w, all.y + 1)].set_symbol("┬");

    // Sessions take what they need, up to a third of the height.
    let rows = (app.sessions.len() as u16).clamp(1, (body.height / 3).max(3));
    let sessions = Rect { y: left.y + 1, height: rows, ..left };
    let files = Rect { y: sessions.bottom() + 2, height: body.bottom().saturating_sub(sessions.bottom() + 2), ..left };
    let main = Rect { y: right.y + 2, height: right.height - 2, x: right.x + 1, width: right.width - 1 };
    app.areas = Areas { sessions, files, main };
    for t in app.terms.values_mut() {
        t.resize(main.height, main.width);
    }

    draw_sessions(app, buf, Rect { height: rows + 1, ..left });
    fill(buf, Rect { y: files.y - 1, height: files.height + 1, ..files }, PANEL);
    draw_files(app, buf, files);
    for x in right.x..right.right() {
        buf[(x, right.y + 1)].set_symbol("─").set_fg(LINE);
    }
    let title = inset(Rect { height: 1, ..right }, 1);
    let mut cursor = if app.file.is_some() {
        draw_file(app, buf, title, main);
        None
    } else {
        draw_chat(app, buf, title, main)
    };
    if app.focus == Focus::Files {
        cursor = None;
    }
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

fn header(app: &App, buf: &mut Buffer, area: Rect) {
    let area = inset(area, 1);
    let x = put(buf, area, 0, 0, "coded ", fg(TEXT).add_modifier(Modifier::BOLD));
    let x = put(buf, area, x, 0, &app.repo_name, fg(DIM));
    let w = app.worktree();
    let mut place = app.short(&w);
    if !app.branch().is_empty() {
        place = format!("{place}  {}", app.branch());
    }
    put_right(buf, area, 0, &fit_left(&place, area.width.saturating_sub(x + 2)), fg(TEAL));
}

fn look(s: Status) -> (&'static str, &'static str, Color) {
    match s {
        Status::Working => ("●", "working", BLUE),
        Status::YourTurn => ("◆", "your turn", AMBER),
        Status::Idle => ("○", "not running", DIM),
    }
}

fn age(secs: i64) -> String {
    match secs.max(0) {
        s if s < 60 => "now".into(),
        s if s < 3600 => format!("{}m", s / 60),
        s if s < 86400 => format!("{}h", s / 3600),
        s => format!("{}d", s / 86400),
    }
}

fn draw_sessions(app: &mut App, buf: &mut Buffer, area: Rect) {
    let head = inset(area, 1);
    put(buf, head, 0, 0, "Sessions", fg(DIM));
    let turns = app.sessions.iter().filter(|s| app.status(&s.id) == Status::YourTurn).count();
    if turns > 0 {
        put_right(buf, head, 0, &format!("◆ {turns} your turn"), fg(AMBER));
    }
    if app.sessions.is_empty() {
        let text = if app.archived_count > 0 {
            "All archived. Ctrl-G a shows them."
        } else if app.live_known {
            "None yet. Ctrl-G n starts one."
        } else { "Looking for sessions" };
        put(buf, head, 0, 1, text, fg(FAINT));
        return;
    }
    let now = crate::app::now();
    let shown = area.height - 1;
    for (row, i) in (app.session_scroll..app.sessions.len()).take(shown as usize).enumerate() {
        let s = &app.sessions[i];
        let line = Rect { y: area.y + 1 + row as u16, height: 1, ..area };
        let on = app.selected.as_ref() == Some(&s.id);
        if on {
            fill(buf, line, if app.file.is_some() { FAINT_SELECTED } else { SELECTED });
        }
        let line = inset(line, 1);
        let (glyph, _, colour) = look(app.status(&s.id));
        let number = if i < 9 { (i + 1).to_string() } else { " ".into() };
        put(buf, line, 0, 0, &number, fg(FAINT));
        put(buf, line, 2, 0, glyph, fg(colour));
        let age = age(now - s.last_active);
        let mut style = fg(name_colour(s));
        if on {
            style = style.add_modifier(Modifier::BOLD);
        }
        put(buf, line, 4, 0, &fit_name(s, line.width.saturating_sub(5 + width(&age))), style);
        put_right(buf, line, 0, &age, fg(DIM));
    }
}

fn draw_files(app: &mut App, buf: &mut Buffer, area: Rect) {
    let focused = app.focus == Focus::Files;
    let open = app.file.as_ref().map(|f| f.path.clone());
    put(buf, Rect { y: area.y - 1, ..inset(area, 1) }, 0, 0, "Files", fg(if focused { WHITE } else { DIM }));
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
    let source = app.show_source;
    let Some(f) = &mut app.file else { return };
    let rel = f.path.strip_prefix(&f.worktree).unwrap_or(&f.path);
    let name = rel.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut folder = rel.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    if !folder.is_empty() {
        folder.push('/');
    }
    let x = put(buf, title, 0, 0, &fit_left(&folder, title.width.saturating_sub(width(&name) + 24)), fg(DIM));
    put(buf, title, x, 0, &name, fg(WHITE).add_modifier(Modifier::BOLD));
    if f.has_preview() {
        let hint = if source { "Source. p previews" } else { "Preview. p shows source" };
        put_right(buf, title, 0, hint, fg(FAINT));
        if !source {
            return draw_preview(f, buf, area);
        }
    }
    let previewable = f.has_preview();
    let Some(doc) = &f.doc else { return };
    if let Some(m) = &doc.message {
        put(buf, area, 1, 1, m, fg(DIM));
        return;
    }
    if doc.lines.is_empty() {
        put(buf, area, 1, 1, "This file is empty.", fg(DIM));
        return;
    }
    if !previewable {
        let lines = match doc.lines.len() {
            1 => "1 line".into(),
            n => format!("{n} lines"),
        };
        put_right(buf, title, 0, &lines, fg(FAINT));
    }
    let gutter = doc.lines.len().to_string().len().max(3) as u16;
    let start = gutter + 3;
    let mut y = 0;
    for (i, line) in doc.lines.iter().enumerate().skip(f.scroll) {
        if y >= area.height {
            break;
        }
        put(buf, area, 0, y, &format!("{:>w$}", i + 1, w = gutter as usize), fg(FAINT));
        let marked = doc.marks.has(i + 1);
        if marked {
            put(buf, area, gutter + 1, y, "▎", fg(GREEN));
        }
        let mut x = start;
        for (colour, text) in line {
            for c in text.chars() {
                let w = c.width().unwrap_or(0) as u16;
                if w == 0 {
                    continue;
                }
                if x + w > area.width {
                    y += 1;
                    x = start;
                    if y >= area.height {
                        return;
                    }
                    if marked {
                        put(buf, area, gutter + 1, y, "▎", fg(GREEN));
                    }
                }
                buf[(area.x + x, area.y + y)].set_char(c).set_fg(*colour);
                x += w;
            }
        }
        y += 1;
    }
}

fn draw_preview(f: &mut FileView, buf: &mut Buffer, area: Rect) {
    // Column 0 is for change marks, and the text starts after a space.
    let text = Rect { x: area.x + 2, width: area.width.saturating_sub(3), ..area };
    f.lay_out(text.width);
    if f.rows().is_empty() {
        put(buf, area, 1, 1, "This file is empty.", fg(DIM));
    }
    for (y, row) in f.rows().iter().skip(f.scroll).take(area.height as usize).enumerate() {
        let y = y as u16;
        if row.changed {
            put(buf, area, 0, y, "▎", fg(GREEN));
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
}

fn draw_chat(app: &App, buf: &mut Buffer, title: Rect, area: Rect) -> Option<Position> {
    let Some(s) = app.current() else {
        put(buf, area, 1, 1, "Ctrl-G n starts a session.", fg(DIM));
        return None;
    };
    let (_, state, colour) = look(app.status(&s.id));
    let x = put(buf, title, 0, 0, &fit_name(s, title.width.saturating_sub(14)), fg(if s.kind.is_some() { name_colour(s) } else { WHITE }).add_modifier(Modifier::BOLD));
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

fn footer(app: &App, buf: &mut Buffer, area: Rect) {
    fill(buf, area, BAR);
    let area = inset(area, 1);
    let n = app.sessions.len().clamp(1, 9);
    let numbers = if n == 1 { "1".into() } else { format!("1-{n}") };
    let lead = if app.prefix { "Now press" } else { "Ctrl-G then" };
    let mut x = put(buf, area, 0, 0, lead, fg(if app.prefix { AMBER } else { TEXT })) + 2;
    let mouse = if app.mouse { "select text" } else { "mouse back on" };
    for (key, what) in [
        (numbers.as_str(), "switch"),
        ("c", "chat"),
        ("e", "files"),
        ("/", "find file"),
        ("n", "new session"),
        ("s", "all sessions"),
        ("w", "worktree"),
        ("a", if app.show_archived { "hide archived" } else { "show archived" }),
        ("m", mouse),
        ("q", "quit"),
    ] {
        if x + width(key) + 1 + width(what) > area.width {
            break;
        }
        x = put(buf, area, x, 0, key, fg(WHITE).add_modifier(Modifier::BOLD)) + 1;
        x = put(buf, area, x, 0, what, fg(rgb(0xb9bec9))) + 2;
    }
}

fn popup(buf: &mut Buffer, all: Rect, w: u16, h: u16) -> Rect {
    let (w, h) = (w.min(all.width - 4), h.min(all.height - 4));
    let r = Rect { x: all.x + (all.width - w) / 2, y: all.y + (all.height - h) / 4, width: w, height: h };
    Clear.render(r, buf);
    fill(buf, r, BAR);
    ratatui::widgets::Block::bordered().border_style(fg(rgb(0x5b6270))).render(r, buf);
    Rect { x: r.x + 2, y: r.y + 1, width: r.width - 4, height: r.height - 2 }
}

fn draw_dialog(app: &App, buf: &mut Buffer, all: Rect) -> Option<Position> {
    let bold = fg(WHITE).add_modifier(Modifier::BOLD);
    match app.dialog.as_ref()? {
        Dialog::Quit => {
            let a = popup(buf, all, 58, 7);
            let n = app.terms.len();
            let busy = app.terms.keys().filter(|id| app.status(id) == Status::Working).count();
            put(buf, a, 0, 0, "Quit coded?", bold);
            let what = if n == 1 { "This closes 1 open session.".into() } else { format!("This closes {n} open sessions.") };
            put(buf, a, 0, 1, &what, fg(TEXT));
            match busy {
                0 => put(buf, a, 0, 2, "You can pick them up again next time.", fg(DIM)),
                1 => put(buf, a, 0, 2, "Claude is still working in 1 of them and will stop.", fg(AMBER)),
                b => put(buf, a, 0, 2, &format!("Claude is still working in {b} of them and will stop."), fg(AMBER)),
            };
            put(buf, a, 0, 4, "y quit    n stay", fg(TEXT));
            None
        }
        Dialog::NewSession { name, worktree } => {
            let a = popup(buf, all, 64, 7);
            put(buf, a, 0, 0, "New session", bold);
            let x = put(buf, a, 0, 1, "Name  ", fg(DIM));
            let x = put(buf, a, x, 1, &fit_left(name, a.width - x - 1), fg(TEXT));
            put(buf, a, 0, 2, if *worktree { "In    its own new worktree" } else { "In    the main folder" }, fg(DIM));
            put(buf, a, 0, 4, "Enter start    Tab change folder    Esc cancel", fg(TEXT));
            Some(Position::new(a.x + x.min(a.width - 1), a.y + 1))
        }
        Dialog::Pick(p) => {
            let a = popup(buf, all, 90, 20);
            let title = match p.kind {
                PickKind::File => "Find file  ",
                PickKind::Session => "Session  ",
                PickKind::Worktree => "Show files from  ",
            };
            let x = put(buf, a, 0, 0, title, bold);
            let x = put(buf, a, x, 0, &fit_left(&p.query, a.width - x - 1), fg(TEXT));
            let list = Rect { y: a.y + 2, height: a.height - 2, ..a };
            if p.shown.is_empty() {
                let none = if p.items.is_empty() { "Looking for files" } else { "Nothing matches" };
                put(buf, list, 0, 0, none, fg(DIM));
            }
            let from = p.selected.saturating_sub(list.height as usize - 1);
            for (row, (i, item)) in p.shown.iter().enumerate().skip(from).take(list.height as usize).enumerate() {
                if i == p.selected {
                    fill(buf, Rect { y: list.y + row as u16, height: 1, ..list }, SELECTED);
                }
                let label = &p.items[*item].0;
                let text = if matches!(p.kind, PickKind::File) { fit_left(label, list.width) } else { fit(label, list.width) };
                let session = app.sessions.iter().find(|s| matches!(p.kind, PickKind::Session) && s.id == p.items[*item].1);
                put(buf, list, 0, row as u16, &text, fg(session.map_or(TEXT, name_colour)));
            }
            Some(Position::new(a.x + x.min(a.width - 1), a.y))
        }
    }
}

/// The nearest of the 256 standard colours, for terminals without full colour.
fn to_256(c: Color) -> Color {
    let Color::Rgb(r, g, b) = c else { return c };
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
