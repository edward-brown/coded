//! Drawing the search through old chats.
use super::*;
use crate::app::Chats;
use crate::chats::{Hit, Message};

/// What to pick out: the words as you typed them if they're together, or each one.
fn to_find(query: &str, text: &str) -> Vec<String> {
    let query = query.trim().to_lowercase();
    if text.to_lowercase().contains(&query) { vec![query] } else { query.split_whitespace().map(String::from).collect() }
}

/// Draws text with some words picked out.
fn put_found(buf: &mut Buffer, area: Rect, x: u16, y: u16, text: &str, words: &[String], colour: Color) {
    let lower: Vec<char> = text.chars().map(|c| c.to_lowercase().next().unwrap_or(c)).collect();
    let mut lit = vec![false; lower.len()];
    for w in words {
        let w: Vec<char> = w.chars().collect();
        for i in (0..lower.len()).filter(|i| lower[*i..].starts_with(&w)) {
            lit[i..i + w.len()].fill(true);
        }
    }
    let mut x = x;
    for (c, lit) in text.chars().zip(lit) {
        let style = if lit { fg(AMBER).add_modifier(Modifier::BOLD) } else { fg(colour) };
        x = put(buf, area, x, y, c.encode_utf8(&mut [0; 4]), style);
    }
}

pub fn draw(app: &App, c: &Chats, buf: &mut Buffer, all: Rect) -> Option<Position> {
    let bold = fg(WHITE).add_modifier(Modifier::BOLD);
    let a = popup(buf, all, 112, 29);
    let x = if c.query.is_empty() {
        put(buf, a, 0, 0, "Search what was said in every session", fg(FAINT));
        0
    } else {
        put(buf, a, 0, 0, &fit_left(&c.query, a.width.saturating_sub(30)), fg(WHITE))
    };
    let n = c.shown.len();
    let many = match (c.busy, &c.ticket) {
        (true, _) => "looking".into(),
        (_, Some(t)) => format!("{n} on {t}"),
        _ => format!("{n} session{}", if n == 1 { "" } else { "s" }),
    };
    put_right(buf, a, 0, &many, fg(FAINT));
    let hit = c.shown.get(c.at).and_then(|(_, h)| h.as_ref());
    // Room underneath for what was said around the match.
    let below = if hit.is_some() && a.height > 20 { 9 } else { 0 };
    let list = Rect { y: a.y + 2, height: a.height.saturating_sub(4 + below), ..a };
    if c.shown.is_empty() {
        put(buf, list, 0, 0, if c.busy { "Looking" } else { "Nothing matches." }, fg(DIM));
    }
    let tall = |h: &Option<Hit>| if h.is_some() { 2 } else { 1 };
    let mut from = c.at.min(n.saturating_sub(1));
    let mut used: u16 = c.shown.get(from).map_or(0, |(_, h)| tall(h));
    while from > 0 && used + tall(&c.shown[from - 1].1) <= list.height {
        from -= 1;
        used += tall(&c.shown[from].1);
    }
    let mut y = 0;
    for (i, (id, h)) in c.shown.iter().enumerate().skip(from) {
        if y + tall(h) > list.height {
            break;
        }
        let Some(s) = app.sessions.iter().find(|s| s.id == *id).or_else(|| app.any_session(id)) else { continue };
        if i == c.at {
            fill(buf, Rect { y: list.y + y, height: tall(h), ..list }, SELECTED);
        }
        let row = inset(list, 1);
        let more = h.as_ref().filter(|h| h.count > 1).map_or(String::new(), |h| format!("{} messages, ", h.count));
        let kept = if s.archived { "archived, " } else { "" };
        let right = format!("{kept}{more}{}", ago(h.as_ref().map_or(s.last_active, |h| h.at)));
        let style = if i == c.at { fg(name_colour(s)).add_modifier(Modifier::BOLD) } else { fg(name_colour(s)) };
        put(buf, row, 0, y, &fit_name(s, row.width.saturating_sub(width(&right) + 2)), style);
        put_right(buf, row, y, &right, fg(DIM));
        if let Some(h) = h {
            let x = if h.you { put(buf, row, 2, y + 1, "You: ", fg(DIM)) } else { 2 };
            put_found(buf, row, x, y + 1, &fit(&h.snippet, row.width.saturating_sub(x)), &to_find(&c.query, &h.snippet), TEXT);
        }
        y += tall(h);
    }
    if let Some(h) = hit.filter(|_| below > 0) {
        let area = Rect { y: a.bottom() - below - 1, height: below - 1, ..a };
        for x in 0..area.width {
            put(buf, area, x, 0, "─", fg(LINE));
        }
        said(h, &c.query, buf, Rect { y: area.y + 1, height: area.height - 1, ..area });
    }
    let mut keys = vec![("Enter", "open it")];
    if hit.is_some() {
        keys.push(("Ctrl-Y", "copy into this chat"));
    }
    if app.current().is_some_and(|s| !s.ticket.is_empty()) {
        keys.push(("Tab", if c.ticket.is_some() { "every session" } else { "only this ticket" }));
    }
    keys.push(("Esc", "close"));
    let mut at = 0;
    for (k, what) in keys {
        at = put(buf, a, at, a.height - 1, k, bold) + 1;
        at = put(buf, a, at, a.height - 1, what, fg(DIM)) + 3;
    }
    Some(Position::new(a.x + x.min(a.width - 1), a.y))
}

/// The message that matched, with a line of the ones either side.
fn said(h: &Hit, query: &str, buf: &mut Buffer, area: Rect) {
    const X: u16 = 8;
    let room = area.width.saturating_sub(X) as usize;
    let every: Vec<String> = query.to_lowercase().split_whitespace().map(String::from).collect();
    let found = |m: &Message| m.at == h.at && m.you == h.you && every.iter().all(|w| m.text.to_lowercase().contains(w.as_str()));
    let on = h.around.iter().position(found).unwrap_or(0);
    // One match can run over the end of a line, so go by the whole message.
    let words = h.around.get(on).map_or(vec![], |m| to_find(query, &m.text.split_whitespace().collect::<Vec<_>>().join(" ")));
    let mut y = 0;
    for (i, m) in h.around.iter().enumerate() {
        let lines: Vec<String> = crate::review::words(&m.text, room).into_iter().filter(|l| !l.trim().is_empty()).collect();
        let most = if i == on { (area.height as usize).saturating_sub(h.around.len() - 1) } else { 1 };
        // Starts just above the first line with a match, unless it all fits.
        let first = lines.iter().position(|l| words.iter().any(|w| l.to_lowercase().contains(w.as_str()))).unwrap_or(0);
        let skip = if i == on && lines.len() > most { first.saturating_sub(1).min(lines.len() - most) } else { 0 };
        put(buf, area, 0, y, if m.you { "You" } else { "Claude" }, fg(DIM));
        for l in lines.iter().skip(skip).take(most) {
            put_found(buf, area, X, y, l, if i == on { &words } else { &[] }, if i == on { TEXT } else { DIM });
            y += 1;
        }
    }
}
