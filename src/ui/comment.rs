//! The comment you're writing, in a gap opened beside its lines.
use super::*;
use crate::comment::Writing;

/// Moves rows of the screen apart to make room for `height` rows in place of `old` ones at `top`.
/// Goes down where it can, and up when the bottom is in the way.
fn open_gap(buf: &mut Buffer, area: Rect, top: u16, old: u16, height: u16) -> Rect {
    let height = height.min(area.height);
    let top = top.min(area.height);
    let old = old.min(area.height - top);
    let up = (top + height).saturating_sub(area.height);
    let row = |buf: &Buffer, y: u16| (area.x..area.right()).map(|x| buf[(x, area.y + y)].clone()).collect::<Vec<_>>();
    let before: Vec<_> = (up..top).map(|y| row(buf, y)).collect();
    let after: Vec<_> = (top + old..area.height).map(|y| row(buf, y)).collect();
    let gap = Rect { y: area.y + top - up, height, ..area };
    let below = (gap.bottom() - area.y..area.height).zip(after);
    for (y, cells) in (0u16..).zip(before).chain(below) {
        for (x, c) in (area.x..).zip(cells) {
            buf[(x, area.y + y)] = c;
        }
    }
    // When it replaces something taller, the rows left at the bottom are blank.
    let used = gap.bottom() - area.y + (area.height - (top + old).min(area.height));
    for blank in [gap, Rect { y: area.y + used.min(area.height), height: area.height.saturating_sub(used), ..area }] {
        Clear.render(blank, buf);
        fill(buf, blank, BG);
    }
    gap
}

pub fn draw(app: &App, w: &Writing, buf: &mut Buffer) -> Option<Position> {
    let area = app.areas.main;
    // Where the gap goes, and how many rows of an old comment it covers.
    let (top, old, left) = match &app.file {
        Some(f) => {
            let left = if app.mode() == Mode::Changes { DIFF_GUTTER - 2 } else { 4 };
            (f.drawn.iter().rposition(|l| *l == w.note.place().1).map_or(area.height, |y| y as u16 + 1), 0, left)
        }
        None => {
            let r = app.reviews.get(&w.worktree)?;
            let rows = r.rows_of(&w.note, w.editing);
            let on_screen = |y: usize| y.saturating_sub(r.scroll).min(area.height as usize) as u16;
            let (top, end) = (on_screen(rows.start), on_screen(rows.end));
            (top, end - top, DIFF_GUTTER - 2)
        }
    };
    let room = area.width.saturating_sub(left + 4);
    let (rows, (row, col)) = w.lay_out(room as usize);
    // Leaves a little of the code on show.
    let shown = rows.len().min(area.height.saturating_sub(5).max(1) as usize);
    let skip = (row + 1).saturating_sub(shown);
    let gap = open_gap(buf, area, top, old, shown as u16 + 2);
    let a = Rect { x: gap.x + left, width: gap.width.saturating_sub(left + 1), ..gap };
    fill(buf, a, BAR);
    for y in 0..a.height {
        put(buf, a, 0, y, "┃", fg(AMBER));
    }
    let a = Rect { x: a.x + 2, width: room, ..a };
    let lines = w.note.lines();
    let lines = lines[..1].to_uppercase() + &lines[1..];
    let x = put(buf, a, 0, 0, &lines, fg(WHITE).add_modifier(Modifier::BOLD));
    put(buf, a, x + 2, 0, if w.editing.is_some() { "editing your comment" } else { "your comment" }, fg(DIM));
    for (y, text) in rows.iter().skip(skip).take(shown).enumerate() {
        put(buf, a, 0, 1 + y as u16, text, fg(TEXT));
    }
    let (enter, tab) = enter_and_tab();
    let keys: &[(&str, &str)] = if app.prs.on {
        &[("Enter", "keep"), ("Ctrl-J", "new line"), ("Esc", "cancel")]
    } else {
        &[("Enter", enter), ("Tab", tab), ("Ctrl-J", "new line"), ("Esc", "cancel")]
    };
    let mut x = 0;
    for (key, what) in keys {
        if x + width(key) + 1 + width(what) > a.width {
            break;
        }
        x = put(buf, a, x, a.height - 1, key, fg(WHITE).add_modifier(Modifier::BOLD)) + 1;
        x = put(buf, a, x, a.height - 1, what, fg(DIM)) + 3;
    }
    Some(Position::new(a.x + (col as u16).min(a.width.saturating_sub(1)), a.y + 1 + (row - skip) as u16))
}

/// What each does with a comment, which can be swapped.
pub fn enter_and_tab() -> (&'static str, &'static str) {
    let (send, keep) = ("send to Claude", "keep for later");
    if set::get().is(Id::CommentEnter, set::KEEPS) { (keep, send) } else { (send, keep) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn makes_room_where_there_is_some() {
        let area = Rect::new(1, 1, 3, 6);
        let after = |top, old, height| {
            let mut buf = Buffer::empty(Rect::new(0, 0, 5, 8));
            for y in 0..6 {
                put(&mut buf, area, 0, y, &y.to_string(), fg(TEXT));
            }
            let gap = open_gap(&mut buf, area, top, old, height);
            for y in 0..gap.height {
                put(&mut buf, gap, 0, y, "#", fg(TEXT));
            }
            (0..6).map(|y| buf[(1, 1 + y)].symbol().to_string()).collect::<String>()
        };
        assert_eq!(after(2, 0, 2), "01##23");
        assert_eq!(after(6, 0, 2), "2345##");
        assert_eq!(after(5, 0, 3), "234###");
        // In place of one or more rows.
        assert_eq!(after(2, 1, 2), "01##34");
        assert_eq!(after(1, 4, 2), "0##5  ");
        assert_eq!(after(4, 2, 3), "123###");
        assert_eq!(after(0, 0, 9), "######");
    }
}
