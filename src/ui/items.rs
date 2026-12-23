//! Drawing tickets from Azure DevOps: the list, the one you're on, and changing it.
use super::prs::{Spans, markdown_rows, plain_row};
use super::*;
use crate::app::{BoardPick, Edit, ItemDialog, ListRow};
use crate::items::{Category, Change, Item, Status as State};
use crate::markdown::Row as TextRow;

pub fn mark(s: &State) -> (&'static str, Color) {
    match s.category {
        Category::Doing => ("●", BLUE),
        Category::Resolved => ("◆", GREEN),
        Category::ToDo => ("○", FAINT),
        Category::Closed => ("✓", DIM),
        Category::Removed => ("–", DIM),
    }
}

fn bold() -> Style {
    fg(WHITE).add_modifier(Modifier::BOLD)
}

fn first_name(i: &Item) -> &str {
    i.who.as_ref().map_or("", |w| w.name.split_whitespace().next().unwrap_or(""))
}

/// The tabs, the search and the board, then the tickets.
pub fn draw_list(app: &mut App, buf: &mut Buffer, area: Rect) {
    prs::draw_switch(app, buf, inset(area, 1));
    let bar = |y: u16| Rect { y: area.y + y, height: 1, ..area };
    fill(buf, bar(1), BAR);
    let search = inset(bar(1), 1);
    let right = if app.items.searching { "looking" } else if app.items.closed { "closed too" } else if app.items.typing { "" } else { "/" };
    put_right(buf, search, 0, right, fg(DIM));
    let room = search.width.saturating_sub(width(right) + 1);
    match (app.items.query.is_empty(), app.items.typing) {
        (true, false) => drop(put(buf, search, 0, 0, "Search", fg(FAINT))),
        (_, typing) => {
            let x = put(buf, search, 0, 0, &fit_left(&app.items.query, room.saturating_sub(1)), bold());
            if typing {
                put(buf, search, x, 0, "█", fg(TEXT));
            }
        }
    }
    let board = inset(bar(2), 1);
    let x = put(buf, board, 0, 0, "Board ", fg(DIM));
    let shown = fit(&app.items.showing(), board.width.saturating_sub(x + 5));
    let colour = if app.items.board.is_some() { AMBER } else { TEXT };
    let x = put(buf, board, x, 0, &shown, fg(colour));
    put(buf, board, x + 1, 0, "▾", fg(DIM));
    put_right(buf, board, 0, "B", fg(DIM));
    app.buttons.push((bar(1), Button::ItemSearch));
    app.buttons.push((bar(2), Button::ItemBoard));

    let list = Rect { y: area.y + 3, height: area.height.saturating_sub(3), ..area };
    app.areas.sessions = list;
    app.items.drawn.clear();
    let rows = app.items.rows();
    let head = inset(list, 1);
    if rows.is_empty() {
        let (text, colour) = match (&app.items.list, &app.items.problem) {
            (None, Some(_)) => ("Couldn't get them. R tries again.", AMBER),
            (None, None) => ("Asking Azure DevOps", FAINT),
            _ if app.items.searching => ("Looking", FAINT),
            _ if !app.items.query.is_empty() && !app.items.closed => ("Nothing open matches. / then Tab for closed.", FAINT),
            _ => ("Nothing here.", FAINT),
        };
        for (y, l) in crate::review::words(text, head.width as usize).iter().enumerate() {
            put(buf, head, 0, y as u16, l, fg(colour));
        }
        return;
    }
    // Ways to narrow it down, while there's nothing typed to go by.
    let hints: &[(&str, &str)] = if app.items.typing && app.items.query.is_empty() {
        &[("mine", "or nobody, @priya"), ("active", "or any other status"), ("bug", "or story, task"), ("#now", "any board"), ("Tab", "closed ones too")]
    } else {
        &[]
    };
    let hint_rows = if hints.is_empty() { 0 } else { hints.len() as u16 + 1 };
    let list = Rect { height: list.height.saturating_sub(hint_rows), ..list };
    for (y, (what, more)) in hints.iter().enumerate() {
        let line = Rect { y: list.bottom() + 1 + y as u16, height: 1, ..head };
        if line.y < area.bottom() {
            put(buf, line, 0, 0, what, fg(TEAL));
            put(buf, line, 9, 0, more, fg(DIM));
        }
    }
    let height = list.height as usize;
    let mut scroll = app.items.list_scroll.min(rows.len().saturating_sub(height));
    if std::mem::take(&mut app.items.follow)
        && let Some(at) = rows.iter().position(|r| matches!(r, ListRow::Item(i) if Some(i.id) == app.items.selected))
    {
        // With the heading above it.
        scroll = scroll.min(at.saturating_sub(1)).max((at + 1).saturating_sub(height));
    }
    app.items.list_scroll = scroll;
    let ids = rows.iter().map(|r| if let ListRow::Item(i) = r { width(&i.id.to_string()) } else { 0 }).max().unwrap_or(0);
    for (y, row) in rows.into_iter().skip(scroll).take(height).enumerate() {
        let line = Rect { y: list.y + y as u16, height: 1, ..list };
        let text = inset(line, 1);
        match &row {
            ListRow::Heading { name, count, key, open } => {
                let fold = match (key, open) {
                    (None, _) => "",
                    (_, true) => "▾ ",
                    (_, false) => "▸ ",
                };
                let count = if *open { String::new() } else { count.to_string() };
                put(buf, text, 0, 0, &fit(&format!("{fold}{name}"), text.width.saturating_sub(width(&count) + 1)), fg(FAINT));
                put_right(buf, text, 0, &count, fg(DIM));
            }
            ListRow::Item(i) => {
                let on = app.items.selected == Some(i.id);
                if on {
                    fill(buf, line, SELECTED);
                }
                let (glyph, colour) = mark(&i.status);
                // Set in a little, under its heading.
                put(buf, text, 2, 0, glyph, fg(colour));
                put(buf, text, 4, 0, &i.id.to_string(), fg(DIM));
                let x = 4 + ids + 1;
                let room = text.width.saturating_sub(x);
                let mut end: Spans = if i.yours { ticket::progress(app, &i.id.to_string(), width(&i.title), room).unwrap_or_default() } else { vec![] };
                if end.is_empty() {
                    end = match i.kind.as_str() {
                        k if i.who.is_none() && k.eq_ignore_ascii_case("bug") => vec![(fg(RED), "bug".into())],
                        _ if i.yours => vec![],
                        _ => vec![(fg(DIM), fit(first_name(i), 10))],
                    };
                }
                let wide = ticket::spans_width(&end);
                let room = room.saturating_sub(if wide > 0 { wide + 1 } else { 0 });
                put(buf, text, x, 0, &fit(&i.title, room), if on { bold() } else { fg(TEXT) });
                let mut at = text.width.saturating_sub(wide);
                for (style, s) in &end {
                    at = put(buf, text, at, 0, s, *style);
                }
            }
        }
        app.items.drawn.push(Some(row));
    }
}

pub fn draw_main(app: &mut App, buf: &mut Buffer, title: Rect, area: Rect) {
    app.items.links.clear();
    let Some(i) = app.items.current().cloned() else {
        if let Some(e) = app.items.problem.as_ref().filter(|_| app.items.list.is_none()) {
            put(buf, area, 1, 1, "Couldn't get your tickets from Azure DevOps.", fg(TEXT));
            for (y, l) in crate::review::words(e, area.width.saturating_sub(3) as usize).iter().enumerate() {
                put(buf, area, 1, 3 + y as u16, l, fg(AMBER));
            }
        }
        return;
    };
    let by = app.items.details.get(&i.id).map(|d| d.changed_by.clone()).filter(|b| !b.is_empty());
    let when = format!("changed {}{}", ago(i.changed), by.map_or(String::new(), |b| format!(" by {b}")));
    let x = put(buf, title, 0, 0, &format!("{} ", i.id), fg(DIM));
    let room = title.width.saturating_sub(x);
    let end = if width(&i.title) + 2 + width(&when) <= room { width(&when) + 2 } else { 0 };
    put(buf, title, x, 0, &fit(&i.title, room - end), bold());
    if end > 0 {
        put_right(buf, title, 0, &when, fg(DIM));
    }
    let text = Rect { x: area.x + 1, width: area.width.saturating_sub(2), ..area };
    let rows = rows(app, &i, text.width as usize);
    app.items.scroll = app.items.scroll.min(rows.len().saturating_sub(area.height as usize));
    for (y, row) in rows.iter().skip(app.items.scroll).take(area.height as usize).enumerate() {
        let y = y as u16;
        app.items.links.extend(row.links.iter().map(|(c, to)| (y, c.start as u16 + 1..c.end as u16 + 1, to.clone())));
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

fn rows(app: &App, i: &Item, w: usize) -> Vec<TextRow> {
    let mut rows = Vec::new();
    let fact = |label: &str, spans: Spans| {
        let mut all = vec![(fg(DIM), format!("{label:<12}"))];
        all.extend(spans);
        plain_row(all)
    };
    let heading = |rows: &mut Vec<TextRow>, t: &str, more: &str| {
        rows.push(plain_row(vec![]));
        rows.push(plain_row(vec![(bold(), t.into()), (fg(DIM), more.into())]));
    };
    let d = app.items.details.get(&i.id);
    let (glyph, colour) = mark(&i.status);
    rows.push(fact("Status", vec![(fg(colour), format!("{glyph} ")), (fg(TEXT), i.status.name.clone())]));
    rows.push(fact("With", vec![match &i.who {
        _ if i.yours => (fg(TEAL), "you".into()),
        Some(p) => (fg(TEXT), p.name.clone()),
        None => (fg(AMBER), "nobody".into()),
    }]));
    rows.push(fact("Board", vec![(fg(TEXT), app.items.board_name(&i.board))]));
    let priority = d.and_then(|d| d.priority).map_or(String::new(), |p| format!(", priority {p}"));
    rows.push(fact("Type", vec![(fg(TEXT), format!("{}{priority}", i.kind))]));
    let ticket = i.id.to_string();
    let sessions = app.ticket_sessions(&ticket);
    let progress = ticket::progress(app, &ticket, 0, 60);
    if progress.is_some() || !sessions.is_empty() {
        heading(&mut rows, "In coded", "");
        if let Some(mut p) = progress {
            p.insert(0, (fg(DIM), "  ".into()));
            rows.push(plain_row(p));
        }
        for s in sessions.iter().take(6) {
            let (glyph, state, colour) = look_at(app, s);
            let name = s.kind.map_or(s.title.clone(), |k| k.label());
            let state = if state.is_empty() { ago(s.last_active) } else { format!("{state}, {}", ago(s.last_active)) };
            rows.push(plain_row(vec![(fg(colour), format!("  {glyph:<2}")), (fg(name_colour(s)), name), (fg(DIM), format!("  {state}"))]));
        }
    }
    let Some(d) = d else {
        let (text, colour) = match app.items.problems.get(&i.id) {
            Some(e) => (format!("Couldn't get the rest: {e}"), AMBER),
            None => ("Getting what it says".into(), FAINT),
        };
        rows.push(plain_row(vec![]));
        rows.extend(crate::review::words(&text, w).into_iter().map(|l| plain_row(vec![(fg(colour), l)])));
        return rows;
    };
    rows.push(plain_row(vec![]));
    if d.description.is_empty() && d.steps.is_empty() {
        rows.push(plain_row(vec![(fg(FAINT), "No description.".into())]));
    } else if !d.description.is_empty() {
        rows.extend(markdown_rows(&d.description, w, "", TEXT));
    }
    for (name, text) in [("Steps to reproduce", &d.steps), ("Done when", &d.criteria)] {
        if !text.is_empty() {
            heading(&mut rows, name, "");
            rows.extend(markdown_rows(text, w, "  ", TEXT));
        }
    }
    if !d.links.is_empty() {
        heading(&mut rows, "Linked", "");
        let wide = d.links.iter().map(|l| width(&l.what)).max().unwrap_or(0) as usize + 2;
        for l in &d.links {
            let mut spans = vec![(fg(DIM), format!("  {:<wide$}", l.what))];
            let from = 2 + wide;
            let to = if l.pr {
                let title = app.prs.list.iter().flatten().find(|p| p.id == l.id).map_or(String::new(), |p| format!(" {}", p.title));
                spans.push((fg(TEAL), format!("{}{title}", l.id)));
                format!("pr:{}", l.id)
            } else {
                if let Some(i) = &l.item {
                    let (glyph, colour) = mark(&i.status);
                    spans.push((fg(colour), format!("{glyph} ")));
                    spans.push((fg(TEAL), format!("{} {}", l.id, i.title)));
                    let who = if i.yours { "you" } else if i.who.is_none() { "nobody" } else { first_name(i) };
                    spans.push((fg(DIM), format!("  {who}")));
                } else {
                    spans.push((fg(TEAL), l.id.to_string()));
                }
                format!("item:{}", l.id)
            };
            let end = spans.iter().map(|(_, s)| width(s) as usize).sum::<usize>().min(w);
            let mut row = plain_row(spans);
            row.links.push((from..end, to));
            rows.push(row);
        }
    }
    if let Some(e) = &d.comments_problem {
        rows.push(plain_row(vec![]));
        rows.extend(crate::review::words(&format!("Couldn't get the comments: {e}"), w).into_iter().map(|l| plain_row(vec![(fg(AMBER), l)])));
    }
    if !d.comments.is_empty() {
        heading(&mut rows, "Discussion", &format!("  {}", d.comments.len()));
        for (n, c) in d.comments.iter().enumerate() {
            if n > 0 {
                rows.push(plain_row(vec![]));
            }
            rows.push(plain_row(vec![(fg(LINE), "┃ ".into()), (bold(), c.author.clone()), (fg(DIM), format!("  {}", ago(c.when)))]));
            rows.extend(markdown_rows(&c.text, w, "┃ ", LINE));
        }
    }
    rows
}

pub fn keys(app: &App) -> Vec<(&'static str, String)> {
    let say = |all: &[(&'static str, &str)]| all.iter().map(|(k, w)| (*k, w.to_string())).collect::<Vec<_>>();
    if app.items.typing {
        return say(&[("Up Down", "move"), ("Enter", "keep this"), ("Tab", if app.items.closed { "only open ones" } else { "closed ones too" }), ("Esc", "clear")]);
    }
    let Some(i) = app.items.current() else {
        return say(&[("/", "search"), ("B", "board"), ("R", "refresh"), ("Esc", "back to sessions")]);
    };
    let here = !app.ticket_sessions(&i.id.to_string()).is_empty();
    let mut keys = if here { say(&[("Enter", "its session"), ("N", "next step")]) } else { say(&[("s", "start work")]) };
    keys.extend(say(&[("t", "status"), ("a", "assign"), ("b", "move"), ("c", "comment"), ("/", "search"), ("B", "board"), ("w", "web"), ("Esc", "back")]));
    keys
}

fn hints(buf: &mut Buffer, a: Rect, y: u16, keys: &[(&str, &str)]) {
    let mut x = 0;
    for (k, what) in keys {
        x = put(buf, a, x, y, k, bold()) + 1;
        x = put(buf, a, x, y, what, fg(DIM)) + 3;
    }
}

/// Where typing goes, and the rows under it. Returns where the cursor is.
fn pick(buf: &mut Buffer, a: Rect, typed: &str, at: usize, all: &[(String, String)]) -> Position {
    let x = put(buf, a, 0, 2, &fit_left(typed, a.width.saturating_sub(2)), fg(WHITE));
    if typed.is_empty() {
        put(buf, a, 0, 2, "Type to find one", fg(FAINT));
    }
    let height = a.height.saturating_sub(6) as usize;
    let from = (at + 1).saturating_sub(height);
    if all.is_empty() {
        put(buf, a, 0, 4, "Nothing matches.", fg(DIM));
    }
    for (y, (i, (name, more))) in all.iter().enumerate().skip(from).take(height).enumerate() {
        let line = Rect { y: a.y + 4 + y as u16, height: 1, ..a };
        if i == at {
            fill(buf, line, SELECTED);
        }
        let line = inset(line, 1);
        put(buf, line, 0, 0, &fit(name, line.width.saturating_sub(width(more) + 1)), if i == at { bold() } else { fg(TEXT) });
        put_right(buf, line, 0, more, fg(DIM));
    }
    Position::new(a.x + x, a.y + 2)
}

pub fn draw_boards(app: &App, p: &BoardPick, buf: &mut Buffer, all: Rect) -> Option<Position> {
    let boards = app.items.boards(&p.typed);
    let a = popup(buf, all, 60, boards.len().clamp(3, 14) as u16 + 8);
    put(buf, a, 0, 0, "Which board?", bold());
    let areas = boards.iter().any(|(b, ..)| matches!(b, Some(crate::app::Board::Area(_))));
    let named = |(b, name, n): &(Option<crate::app::Board>, String, usize)| {
        let kind = if areas && matches!(b, Some(crate::app::Board::Area(_))) { "area, " } else { "" };
        (name.clone(), format!("{kind}{n} open"))
    };
    let cursor = pick(buf, a, &p.typed, p.at, &boards.iter().map(named).collect::<Vec<_>>());
    hints(buf, a, a.height - 1, &[("Enter", "show it"), ("Up Down", "move"), ("Esc", "cancel")]);
    Some(cursor)
}

/// Each thing that would change, from what to what.
fn changes(app: &App, i: &Item, c: &Change) -> Vec<(&'static str, String, String, Color)> {
    use crate::items::Assign;
    let mut all = vec![];
    if let Some(w) = &c.who {
        let from = if i.yours { "you".into() } else { i.who.as_ref().map_or("nobody".into(), |w| w.name.clone()) };
        let to = match w {
            Assign::You => "you".into(),
            Assign::Nobody => "nobody".into(),
            Assign::To(p) => p.name.clone(),
        };
        all.push(("With", from, to, TEAL));
    }
    if let Some(s) = &c.status {
        all.push(("Status", i.status.name.clone(), s.clone(), BLUE));
    }
    if let Some(b) = &c.board {
        all.push(("Board", app.items.board_name(&i.board), app.items.board_name(b), TEXT));
    }
    all
}

pub fn draw_dialog(app: &App, d: &ItemDialog, buf: &mut Buffer, all: Rect) -> Option<Position> {
    let i = &d.item;
    let named = |a: Rect, before: &str, after: &str| fit(&format!("{before} {} {}{after}", i.id, i.title), a.width);
    // What to say in place of the keys.
    let end = |buf: &mut Buffer, a: Rect, keys: &[(&str, &str)]| {
        let y = a.height - 1;
        match &d.problem {
            _ if d.sending => drop(put(buf, a, 0, y, "Telling Azure DevOps", fg(DIM))),
            _ => hints(buf, a, y, keys),
        }
        if let Some(e) = &d.problem {
            put(buf, a, 0, y - 1, &fit(&format!("Azure DevOps said no: {e}"), a.width), fg(AMBER));
        } else {
            put(buf, a, 0, y - 1, "Everyone who can see the ticket will see this.", fg(FAINT));
        }
    };
    match &d.edit {
        Edit::Status { at, comment, typing } => {
            let statuses = app.statuses(i);
            let a = popup(buf, all, 66, statuses.len() as u16 + 9);
            put(buf, a, 0, 0, &named(a, "Status of", ""), bold());
            for (y, s) in statuses.iter().enumerate() {
                let line = Rect { y: a.y + 2 + y as u16, height: 1, ..a };
                if y == *at {
                    fill(buf, line, SELECTED);
                }
                let (glyph, colour) = mark(s);
                put(buf, line, 1, 0, glyph, fg(colour));
                put(buf, line, 3, 0, &s.name, if y == *at { bold() } else { fg(TEXT) });
                if s.name == i.status.name {
                    put_right(buf, inset(line, 1), 0, "now", fg(DIM));
                }
            }
            let y = statuses.len() as u16 + 3;
            let x = put(buf, a, 0, y, "Comment  ", fg(DIM));
            let end_x = put(buf, a, x, y, &fit_left(comment, a.width.saturating_sub(x + 1)), fg(TEXT));
            if comment.is_empty() && !typing {
                put(buf, a, x, y, "none", fg(FAINT));
            }
            let keys: &[(&str, &str)] = if *typing { &[("Enter", "done"), ("Esc", "no comment")] } else { &[("Enter", "change it"), ("Tab", "add a comment"), ("Esc", "cancel")] };
            end(buf, a, keys);
            typing.then(|| Position::new(a.x + end_x, a.y + y))
        }
        Edit::Who { typed, at } => {
            let people = app.items.people(typed);
            let a = popup(buf, all, 66, people.len().clamp(3, 12) as u16 + 8);
            put(buf, a, 0, 0, &named(a, "Who has", "?"), bold());
            let rows: Vec<(String, String)> = people.into_iter().map(|(w, name, n)| (name, if w == crate::items::Assign::Nobody { String::new() } else { format!("{n} open") })).collect();
            let cursor = pick(buf, a, typed, *at, &rows);
            if typed.is_empty() {
                put(buf, a, 0, 2, "Type a name, or an email address", fg(FAINT));
            }
            end(buf, a, &[("Enter", "give it to them"), ("Esc", "cancel")]);
            Some(cursor)
        }
        Edit::Move { typed, at } => {
            let places = app.items.places(typed);
            let a = popup(buf, all, 66, places.len().clamp(3, 14) as u16 + 8);
            put(buf, a, 0, 0, &named(a, "Move", ""), bold());
            let rows: Vec<(String, String)> = places.into_iter().map(|(path, name)| (name, if path == i.board { "now".into() } else { String::new() })).collect();
            let cursor = pick(buf, a, typed, *at, &rows);
            end(buf, a, &[("Enter", "move it"), ("Up Down", "choose"), ("Esc", "cancel")]);
            Some(cursor)
        }
        Edit::Comment(t) => {
            let w = 80.min(all.width - 4) - 4;
            let mut lines = crate::review::words(t, w as usize - 1);
            if lines.is_empty() {
                lines.push(String::new());
            }
            let shown = lines.len().min(12);
            let a = popup(buf, all, w + 4, shown as u16 + 7);
            put(buf, a, 0, 0, &named(a, "Comment on", ""), bold());
            for (y, l) in lines.iter().skip(lines.len() - shown).enumerate() {
                put(buf, a, 0, 2 + y as u16, l, fg(TEXT));
            }
            end(buf, a, &[("Enter", "post it"), ("Esc", "cancel")]);
            let space = u16::from(t.ends_with(' '));
            Some(Position::new(a.x + (width(lines.last().map_or("", |l| l)) + space).min(a.width - 1), a.y + 1 + shown as u16))
        }
        Edit::Start { claim, session, at, change, command, place } => {
            let what = changes(app, i, change);
            let runs = !command.is_empty();
            let a = popup(buf, all, 76, what.len() as u16 + if runs { 2 } else { 0 } + 9);
            put(buf, a, 0, 0, &named(a, "Start work on", ""), bold());
            let mut y = 2;
            let choice = |buf: &mut Buffer, y: u16, n: usize, on: bool, name: &str, who: &str| {
                let line = Rect { y: a.y + y, height: 1, ..a };
                if n == *at {
                    fill(buf, line, SELECTED);
                }
                put(buf, line, 0, 0, if on { "[x]" } else { "[ ]" }, fg(if on { GREEN } else { DIM }));
                put(buf, line, 4, 0, name, if n == *at { bold() } else { fg(TEXT) });
                put_right(buf, line, 0, who, fg(DIM));
            };
            if what.is_empty() {
                choice(buf, y, 0, false, "It's already marked as yours", "");
            } else {
                choice(buf, y, 0, *claim, "Say you're on it", "everyone can see this");
            }
            let wide = what.iter().map(|(_, from, ..)| width(from)).max().unwrap_or(0).min(24) as usize;
            for (name, from, to, colour) in &what {
                y += 1;
                let x = put(buf, a, 4, y, &format!("{name:<8} "), fg(DIM));
                // Taking it from someone is worth a second look.
                let theirs = *name == "With" && i.who.is_some() && *claim;
                let x = put(buf, a, x, y, &format!("{:<wide$}  ", fit(from, 24)), fg(if theirs { AMBER } else { DIM }));
                let x = put(buf, a, x, y, "→  ", fg(DIM));
                put(buf, a, x, y, to, fg(if *claim { *colour } else { DIM }));
            }
            y += 2;
            choice(buf, y, 1, *session, if runs { "Start a session" } else { "See its next step" }, "only on this computer");
            if runs {
                for (name, v) in [("Runs", command), ("Where", place)] {
                    y += 1;
                    let x = put(buf, a, 4, y, &format!("{name:<8} "), fg(DIM));
                    put(buf, a, x, y, &fit(v, a.width.saturating_sub(x)), fg(if *session { TEAL } else { DIM }));
                }
            }
            let y = a.height - 1;
            if let Some(e) = &d.problem {
                put(buf, a, 0, y - 1, &fit(&format!("Azure DevOps said no: {e}"), a.width), fg(AMBER));
            }
            if d.sending {
                put(buf, a, 0, y, "Telling Azure DevOps", fg(DIM));
            } else {
                hints(buf, a, y, &[("Enter", if *claim && *session { "do both" } else { "go" }), ("Space", "on or off"), ("Esc", "cancel")]);
            }
            None
        }
        Edit::Moved { by, change } => {
            let a = popup(buf, all, 78, 11);
            put(buf, a, 0, 0, &fit(&format!("{} has changed since you looked", i.id), a.width), bold());
            let who = if i.yours { "you".into() } else { i.who.as_ref().map_or("nobody".into(), |w| w.name.clone()) };
            put(buf, a, 0, 2, &fit(&format!("{by} changed it {}. It's now {}, with {who}, on {}.", ago(i.changed), i.status.name, app.items.board_name(&i.board)), a.width), fg(AMBER));
            let part = |(name, _, to, _): (&str, String, String, Color)| match (name, to.as_str()) {
                ("With", "you") => "make it yours".to_string(),
                ("With", _) => format!("give it to {to}"),
                ("Status", _) => format!("make it {to}"),
                _ => format!("move it to {to}"),
            };
            let mut to: Vec<String> = changes(app, i, change).into_iter().map(part).collect();
            if change.comment.is_some() {
                to.push("add your comment".into());
            }
            let to = to.join(", ");
            put(buf, a, 0, 4, &fit(&format!("You were about to {to}."), a.width), fg(TEXT));
            put(buf, a, 0, 5, "Nothing has been changed, and no session has been started.", fg(DIM));
            if let Some(e) = &d.problem {
                put(buf, a, 0, 6, &fit(&format!("Azure DevOps said no: {e}"), a.width), fg(AMBER));
            }
            if d.sending {
                put(buf, a, 0, 8, "Telling Azure DevOps", fg(DIM));
            } else {
                hints(buf, a, 8, &[("Enter", "leave it as it is"), ("y", "make your change anyway")]);
            }
            None
        }
    }
}
