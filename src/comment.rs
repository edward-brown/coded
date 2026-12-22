//! The comment you're writing, with its cursor and how it wraps.
use crate::review::Note;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::cell::Cell;
use std::ops::Range;
use std::path::PathBuf;
use unicode_width::UnicodeWidthChar;

pub struct Writing {
    pub worktree: PathBuf,
    /// The lines it's about, and its words once you've finished.
    pub note: Note,
    /// The kept comment you're changing, if it isn't a new one.
    pub editing: Option<usize>,
    text: Vec<char>,
    cursor: usize,
    /// As last drawn, for moving up and down.
    width: Cell<usize>,
}

impl Writing {
    pub fn new(worktree: PathBuf, note: Note, editing: Option<usize>) -> Self {
        let text: Vec<char> = note.text.chars().collect();
        Self { worktree, note, editing, cursor: text.len(), text, width: Cell::new(80) }
    }

    pub fn text(&self) -> String {
        self.text.iter().collect::<String>().trim().into()
    }

    pub fn insert(&mut self, text: &str) {
        let text = text.replace("\r\n", "\n").replace('\r', "\n").replace('\t', "    ");
        let new: Vec<char> = text.chars().filter(|c| *c == '\n' || !c.is_control()).collect();
        let n = new.len();
        self.text.splice(self.cursor..self.cursor, new);
        self.cursor += n;
    }

    /// Everything but the keys that finish the comment.
    pub fn key(&mut self, k: KeyEvent) {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let word = ctrl || k.modifiers.contains(KeyModifiers::ALT);
        match k.code {
            KeyCode::Enter => self.insert("\n"),
            KeyCode::Char('j') if ctrl => self.insert("\n"),
            KeyCode::Char('w') if ctrl => self.delete(self.word_before()..self.cursor),
            KeyCode::Char('u') if ctrl => self.delete(self.line_start()..self.cursor),
            KeyCode::Char('a') if ctrl => self.cursor = self.line_start(),
            KeyCode::Char('e') if ctrl => self.cursor = self.line_end(),
            // What Option with the arrows sends in some terminals.
            KeyCode::Char('b') if word && !ctrl => self.cursor = self.word_before(),
            KeyCode::Char('f') if word && !ctrl => self.cursor = self.word_after(),
            KeyCode::Char(c) if !ctrl => self.insert(c.encode_utf8(&mut [0; 4])),
            KeyCode::Backspace if word => self.delete(self.word_before()..self.cursor),
            KeyCode::Backspace => self.delete(self.cursor.saturating_sub(1)..self.cursor),
            KeyCode::Delete => self.delete(self.cursor..(self.cursor + 1).min(self.text.len())),
            KeyCode::Left if word => self.cursor = self.word_before(),
            KeyCode::Right if word => self.cursor = self.word_after(),
            KeyCode::Left => self.cursor = self.cursor.saturating_sub(1),
            KeyCode::Right => self.cursor = (self.cursor + 1).min(self.text.len()),
            KeyCode::Home => self.cursor = self.line_start(),
            KeyCode::End => self.cursor = self.line_end(),
            KeyCode::Up => self.up_or_down(false),
            KeyCode::Down => self.up_or_down(true),
            _ => {}
        }
    }

    fn delete(&mut self, what: Range<usize>) {
        self.cursor = what.start;
        self.text.drain(what);
    }

    fn line_start(&self) -> usize {
        self.text[..self.cursor].iter().rposition(|c| *c == '\n').map_or(0, |i| i + 1)
    }

    fn line_end(&self) -> usize {
        self.text[self.cursor..].iter().position(|c| *c == '\n').map_or(self.text.len(), |i| self.cursor + i)
    }

    fn word_before(&self) -> usize {
        let before = &self.text[..self.cursor];
        let end = before.iter().rposition(|c| !c.is_whitespace()).map_or(0, |i| i + 1);
        before[..end].iter().rposition(|c| c.is_whitespace()).map_or(0, |i| i + 1)
    }

    fn word_after(&self) -> usize {
        let after = |from: usize, space: bool| self.text[from..].iter().position(|c| c.is_whitespace() == space).map_or(self.text.len(), |i| from + i);
        after(after(self.cursor, false), true)
    }

    fn up_or_down(&mut self, down: bool) {
        let rows = self.wrap(self.width.get());
        let (row, x) = self.place(&rows);
        let to = if down { row + 1 } else { row.wrapping_sub(1) };
        let Some(r) = rows.get(to) else {
            self.cursor = if down { self.text.len() } else { 0 };
            return;
        };
        let mut w = 0;
        let wrapped = rows.get(to + 1).is_some_and(|n| n.start == r.end);
        let last = if wrapped { r.end - 1 } else { r.end };
        self.cursor = (r.start..last)
            .find(|i| {
                w += self.text[*i].width().unwrap_or(0);
                w > x
            })
            .unwrap_or(last);
    }

    /// Rows of text that fit, breaking after a space where there is one. Nothing is left out but the line ends.
    fn wrap(&self, width: usize) -> Vec<Range<usize>> {
        let mut rows = Vec::new();
        let (mut start, mut w, mut space) = (0, 0, None);
        for (i, c) in self.text.iter().enumerate() {
            if *c == '\n' {
                rows.push(start..i);
                (start, w, space) = (i + 1, 0, None);
                continue;
            }
            let cw = c.width().unwrap_or(0);
            // One column is left for the cursor.
            while w + cw >= width.max(3) && i > start {
                let cut = space.unwrap_or(i);
                rows.push(start..cut);
                start = cut;
                w = self.text[start..i].iter().map(|c| c.width().unwrap_or(0)).sum();
                space = None;
            }
            w += cw;
            if *c == ' ' {
                space = Some(i + 1);
            }
        }
        rows.push(start..self.text.len());
        rows
    }

    fn place(&self, rows: &[Range<usize>]) -> (usize, usize) {
        let row = rows.iter().rposition(|r| r.start <= self.cursor).unwrap_or(0);
        (row, self.text[rows[row].start..self.cursor].iter().map(|c| c.width().unwrap_or(0)).sum())
    }

    /// The rows to draw, and the row and column of the cursor.
    pub fn lay_out(&self, width: usize) -> (Vec<String>, (usize, usize)) {
        self.width.set(width);
        let rows = self.wrap(width);
        let at = self.place(&rows);
        (rows.into_iter().map(|r| self.text[r].iter().collect()).collect(), at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn writing(text: &str) -> Writing {
        let note = Note { path: "a".into(), removed: false, from: 1, to: 1, quote: String::new(), text: text.into() };
        Writing::new(PathBuf::new(), note, None)
    }

    fn press(w: &mut Writing, code: KeyCode, m: KeyModifiers) {
        w.key(KeyEvent::new(code, m));
    }

    #[test]
    fn edits_in_the_middle() {
        let mut w = writing("one two");
        press(&mut w, KeyCode::Left, KeyModifiers::ALT);
        w.insert("and ");
        press(&mut w, KeyCode::Char('j'), KeyModifiers::CONTROL);
        assert_eq!(w.text(), "one and \ntwo");
        press(&mut w, KeyCode::Up, KeyModifiers::NONE);
        press(&mut w, KeyCode::Delete, KeyModifiers::NONE);
        press(&mut w, KeyCode::End, KeyModifiers::NONE);
        press(&mut w, KeyCode::Char('w'), KeyModifiers::CONTROL);
        assert_eq!(w.text(), "ne \ntwo");
        press(&mut w, KeyCode::Down, KeyModifiers::NONE);
        press(&mut w, KeyCode::Down, KeyModifiers::NONE);
        press(&mut w, KeyCode::Backspace, KeyModifiers::NONE);
        w.insert("\r\n\x1b日本");
        assert_eq!(w.text(), "ne \ntw\n日本");
        for _ in 0..30 {
            press(&mut w, KeyCode::Backspace, KeyModifiers::NONE);
        }
        assert_eq!(w.lay_out(10), (vec![String::new()], (0, 0)));
    }

    #[test]
    fn wraps_without_losing_anything() {
        let text = "a fairly long comment with averyveryverylongword in it\n\nand 日本語日本語日本語 end ";
        for width in 0..40 {
            let mut w = writing(text);
            let (rows, _) = w.lay_out(width);
            assert_eq!(rows.concat(), text.replace('\n', ""));
            assert!(width < 4 || rows.iter().all(|r| unicode_width::UnicodeWidthStr::width(r.as_str()) < width), "{width} {rows:?}");
            // Up and down always get to the ends.
            for (code, end) in [(KeyCode::Up, 0), (KeyCode::Down, w.text.len())] {
                for _ in 0..=rows.len() {
                    press(&mut w, code, KeyModifiers::NONE);
                }
                assert_eq!(w.cursor, end);
            }
        }
    }
}
