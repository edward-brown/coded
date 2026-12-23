//! Every change in a worktree in one scroll, with what you've seen and your comments.
use crate::diff::{self, FileDiff, Item, Kind, Scope, What};
use crate::files::tree_order;
use crate::follow::{self, Change, Found};
use crate::prs::Thread;
use crate::ui::{DIM, GREEN, WHITE, change_colours};
use crate::viewer::{self, Line, TEXT, clean};
use std::collections::HashSet;
use std::ops::Range;
use std::path::{Path, PathBuf};
use unicode_width::UnicodeWidthStr;

/// What a row on screen belongs to. The numbers are the file, then the item or comment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum At {
    Head(usize),
    Item(usize, usize),
    Message(usize),
    Note(usize, usize),
    /// Someone's comments on a pull request.
    Thread(usize, usize),
    Space,
}

impl At {
    pub fn file(self) -> Option<usize> {
        match self {
            At::Head(f) | At::Item(f, _) | At::Message(f) | At::Note(f, _) | At::Thread(f, _) => Some(f),
            At::Space => None,
        }
    }
}

/// Columns kept free beside a comment.
const NOTE_TAIL: usize = 26;

pub struct Row {
    pub at: At,
    /// Wrapped lines have more than one row.
    pub first: bool,
    pub text: Line,
}

#[derive(Clone, Debug, Default)]
pub struct Note {
    pub path: PathBuf,
    /// Line numbers count in the old file when only removed lines were picked.
    pub removed: bool,
    pub from: usize,
    pub to: usize,
    /// The first line's words, in case the numbers move.
    pub quote: String,
    pub text: String,
    /// The whole file when you wrote this, to follow the lines from. Empty if they can't be.
    pub was: String,
    /// Where the lines have got to, once the file has changed.
    pub now: Option<Found>,
    /// When it went to Claude.
    pub sent: Option<i64>,
    /// You've seen what Claude did about it.
    pub done: bool,
}

/// A row of the changed files, drawn as folders.
#[derive(Clone, Debug, PartialEq)]
pub enum Branch {
    Folder {
        path: PathBuf,
        /// Has several parts when each folder only holds the next.
        name: String,
        depth: usize,
        open: bool,
        files: usize,
        seen: usize,
        added: usize,
        removed: usize,
        /// Open discussions on a pull request.
        threads: usize,
    },
    File { at: usize, depth: usize },
}

pub struct Review {
    pub scope: Scope,
    pub loaded: bool,
    pub files: Vec<FileDiff>,
    pub notes: Vec<Note>,
    pub threads: Vec<Thread>,
    /// Row under the cursor, and where a selection began.
    pub cursor: usize,
    pub anchor: Option<usize>,
    pub scroll: usize,
    unfolded: HashSet<PathBuf>,
    folded: HashSet<PathBuf>,
    /// Folders in the list of files that you opened or closed by hand.
    opened: HashSet<PathBuf>,
    closed: HashSet<PathBuf>,
    /// The file the list last brought into view.
    listed: Option<PathBuf>,
    rows: Vec<Row>,
    width: usize,
}

impl Review {
    pub fn new() -> Self {
        Self::on(Scope::Branch)
    }

    pub fn on(scope: Scope) -> Self {
        Self {
            scope,
            loaded: false,
            files: vec![],
            notes: vec![],
            threads: vec![],
            cursor: 0,
            anchor: None,
            scroll: 0,
            unfolded: HashSet::new(),
            folded: HashSet::new(),
            opened: HashSet::new(),
            closed: HashSet::new(),
            listed: None,
            rows: vec![],
            width: 0,
        }
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    pub fn set_files(&mut self, files: Vec<FileDiff>, seen: &HashSet<u64>) {
        let place = self.place();
        self.files = files;
        self.loaded = true;
        self.anchor = None;
        self.build(seen);
        self.go_to(place);
    }

    /// Where the cursor is, in terms that survive the rows changing.
    fn place(&self) -> Option<(PathBuf, usize)> {
        let at = self.rows.get(self.cursor)?.at;
        let f = self.files.get(at.file()?)?;
        let line = match at {
            At::Item(_, i) => match f.items.get(i) {
                Some(Item::Line(l)) => l.new.or(l.old).unwrap_or(0),
                _ => 0,
            },
            _ => 0,
        };
        Some((f.path.clone(), line))
    }

    fn go_to(&mut self, place: Option<(PathBuf, usize)>) {
        let Some((path, line)) = place else { return self.move_to(self.cursor) };
        let Some(f) = self.files.iter().position(|f| f.path == path) else { return self.move_to(self.cursor) };
        let row = self.rows.iter().position(|r| match r.at {
            At::Item(g, i) if g == f && line > 0 => matches!(&self.files[g].items[i], Item::Line(l) if l.new.or(l.old) >= Some(line)),
            _ => false,
        });
        self.move_to(row.or_else(|| self.head(f)).unwrap_or(0));
    }

    fn head(&self, file: usize) -> Option<usize> {
        self.rows.iter().position(|r| r.at == At::Head(file))
    }

    /// Seen files start folded. Folding by hand wins.
    pub fn is_folded(&self, file: &FileDiff, seen: &HashSet<u64>) -> bool {
        self.folded.contains(&file.path) || (seen.contains(&file.id) && !self.unfolded.contains(&file.path))
    }

    pub fn lay_out(&mut self, width: usize, seen: &HashSet<u64>) {
        if self.width != width {
            let place = self.place();
            self.width = width;
            self.build(seen);
            self.go_to(place);
        }
    }

    fn build(&mut self, seen: &HashSet<u64>) {
        let mut rows = Vec::new();
        let width = self.width.max(10);
        for (f, file) in self.files.iter().enumerate() {
            rows.push(Row { at: At::Head(f), first: true, text: vec![] });
            if self.is_folded(file, seen) {
                continue;
            }
            if file.message.is_some() {
                rows.push(Row { at: At::Message(f), first: true, text: vec![] });
            }
            let mut left: Vec<usize> = (0..self.notes.len()).filter(|n| self.notes[*n].path == file.path).collect();
            let mut theirs: Vec<usize> = (0..self.threads.len()).filter(|t| self.threads[*t].file.as_ref() == Some(&file.path)).collect();
            for (i, item) in file.items.iter().enumerate() {
                let Item::Line(l) = item else {
                    rows.push(Row { at: At::Item(f, i), first: true, text: vec![] });
                    continue;
                };
                for (n, text) in diff::wrap(&l.text, width).into_iter().enumerate() {
                    rows.push(Row { at: At::Item(f, i), first: n == 0, text });
                }
                theirs.retain(|t| {
                    let thread = &self.threads[*t];
                    let here = if thread.removed { l.old } else { l.new } == Some(thread.line);
                    if here {
                        rows.extend(thread_rows(thread, At::Thread(f, *t), width, false));
                    }
                    !here
                });
                left.retain(|n| {
                    let note = &self.notes[*n];
                    let here = if note.removed { l.old } else { l.new } == Some(note.place().1);
                    if here {
                        rows.extend(note_rows(note, At::Note(f, *n), width));
                    }
                    !here
                });
            }
            for t in theirs {
                rows.extend(thread_rows(&self.threads[t], At::Thread(f, t), width, true));
            }
            // Comments whose lines have gone still belong to the file.
            rows.extend(left.into_iter().flat_map(|n| note_rows(&self.notes[n], At::Note(f, n), width)));
            rows.push(Row { at: At::Space, first: true, text: vec![] });
        }
        self.rows = rows;
    }

    fn rebuild(&mut self, seen: &HashSet<u64>) {
        let place = self.place();
        self.build(seen);
        self.go_to(place);
    }

    pub fn move_to(&mut self, row: usize) {
        self.cursor = row.min(self.rows.len().saturating_sub(1));
        if let Some(a) = self.anchor {
            // A selection stays inside one file.
            let file = self.rows.get(a).and_then(|r| r.at.file());
            let same = |r: usize| matches!(self.rows[r].at, At::Item(f, _) if Some(f) == file);
            while self.cursor != a && !same(self.cursor) {
                self.cursor = if self.cursor > a { self.cursor - 1 } else { self.cursor + 1 };
            }
        }
    }

    pub fn move_by(&mut self, by: isize) {
        let mut to = self.cursor.saturating_add_signed(by).min(self.rows.len().saturating_sub(1));
        if self.rows.get(to).is_some_and(|r| r.at == At::Space) {
            to = if by < 0 { to.saturating_sub(1) } else { (to + 1).min(self.rows.len() - 1) };
        }
        self.move_to(to);
    }

    /// Keeps the cursor on screen.
    pub fn follow_cursor(&mut self, height: usize) {
        let margin = (height / 6).min(4);
        self.scroll = self.scroll.min(self.cursor.saturating_sub(margin)).max((self.cursor + margin + 1).saturating_sub(height));
        self.scroll = self.scroll.min(self.rows.len().saturating_sub(height));
    }

    pub fn scroll_by(&mut self, by: isize, height: usize) {
        self.scroll = self.scroll.saturating_add_signed(by).min(self.rows.len().saturating_sub(height));
        self.cursor = self.cursor.clamp(self.scroll, (self.scroll + height).max(1) - 1).min(self.rows.len().saturating_sub(1));
    }

    fn changed(&self, row: usize) -> bool {
        match self.rows[row].at {
            At::Item(f, i) => matches!(&self.files[f].items[i], Item::Line(l) if l.kind != Kind::Same),
            _ => false,
        }
    }

    pub fn next_change(&mut self, forward: bool) {
        self.anchor = None;
        let starts = |r: &usize| self.changed(*r) && (*r == 0 || !self.changed(*r - 1));
        let to = if forward {
            (self.cursor + 1..self.rows.len()).find(starts)
        } else {
            (0..self.cursor.min(self.rows.len())).rev().find(starts)
        };
        if let Some(r) = to {
            self.move_to(r);
        }
    }

    pub fn file(&self) -> Option<usize> {
        // The blank row after a file counts as that file.
        self.rows.get(..=self.cursor)?.iter().rev().find_map(|r| r.at.file())
    }

    pub fn next_file(&mut self, forward: bool) {
        self.anchor = None;
        let Some(f) = self.file() else { return };
        let to = if forward { (f + 1).min(self.files.len() - 1) } else { f.saturating_sub(1) };
        self.show_file(to);
    }

    /// Puts a file at the top of the screen.
    pub fn show_file(&mut self, file: usize) {
        self.anchor = None;
        if let Some(r) = self.head(file) {
            self.move_to(r);
            self.scroll = r;
        }
    }

    pub fn fold(&mut self, fold: bool, seen: &HashSet<u64>) {
        let Some(f) = self.file() else { return };
        let path = self.files[f].path.clone();
        self.anchor = None;
        if fold {
            self.unfolded.remove(&path);
            self.folded.insert(path);
        } else {
            self.folded.remove(&path);
            self.unfolded.insert(path);
        }
        self.build(seen);
        self.move_to(self.head(f).unwrap_or(0));
    }

    /// Marks the file as seen and goes to the next one you haven't, or takes the mark away.
    pub fn toggle_seen(&mut self, seen: &mut HashSet<u64>) {
        let Some(f) = self.file() else { return };
        let (id, path) = (self.files[f].id, self.files[f].path.clone());
        let now = !seen.remove(&id);
        if now {
            seen.insert(id);
        }
        self.anchor = None;
        self.folded.remove(&path);
        self.unfolded.remove(&path);
        // Finishing a folder closes it, even if you'd opened it before.
        self.opened.retain(|d| !path.starts_with(d));
        self.build(seen);
        let next = (f + 1..self.files.len()).find(|n| !seen.contains(&self.files[*n].id)).filter(|_| now);
        self.show_file(next.unwrap_or(f));
    }

    /// The files as folders. A folder closes once you've seen everything in it, unless you're in it.
    pub fn tree(&self, current: Option<usize>, seen: &HashSet<u64>) -> Vec<Branch> {
        let mut out = Vec::new();
        self.grow(0..self.files.len(), Path::new(""), 0, current, seen, &mut out);
        out
    }

    /// Adds what's in one folder. `files` are the ones inside it, which are next to each other.
    fn grow(&self, files: Range<usize>, folder: &Path, depth: usize, current: Option<usize>, seen: &HashSet<u64>, out: &mut Vec<Branch>) {
        let below = |i: usize, folder: &Path| -> Option<PathBuf> {
            let rest = self.files[i].path.strip_prefix(folder).ok()?;
            let first = rest.components().next()?;
            (rest.components().count() > 1).then(|| folder.join(first))
        };
        let mut at = files.start;
        while at < files.end {
            let Some(mut path) = below(at, folder) else {
                out.push(Branch::File { at, depth });
                at += 1;
                continue;
            };
            let end = (at..files.end).find(|i| !self.files[*i].path.starts_with(&path)).unwrap_or(files.end);
            while let Some(next) = below(at, &path).filter(|n| (at..end).all(|i| self.files[i].path.starts_with(n))) {
                path = next;
            }
            let inside = &self.files[at..end];
            let done = inside.iter().filter(|f| seen.contains(&f.id)).count();
            let here = current.is_some_and(|c| (at..end).contains(&c));
            let open = !self.closed.contains(&path) && (done < inside.len() || here || self.opened.contains(&path));
            let on_it = |t: &&Thread| t.open && t.file.as_ref().is_some_and(|f| f.starts_with(&path));
            out.push(Branch::Folder {
                name: path.strip_prefix(folder).unwrap_or(&path).to_string_lossy().into_owned(),
                depth,
                open,
                files: inside.len(),
                seen: done,
                added: inside.iter().map(|f| f.added).sum(),
                removed: inside.iter().map(|f| f.removed).sum(),
                threads: self.threads.iter().filter(on_it).count(),
                path: path.clone(),
            });
            if open {
                self.grow(at..end, &path, depth + 1, current, seen, out);
            }
            at = end;
        }
    }

    pub fn set_folder(&mut self, path: PathBuf, open: bool) {
        let (to, from) = if open { (&mut self.opened, &mut self.closed) } else { (&mut self.closed, &mut self.opened) };
        from.remove(&path);
        to.insert(path);
    }

    /// Opens the folders of the file you've moved to. True if you have moved.
    pub fn list_file(&mut self, current: Option<usize>) -> bool {
        let path = current.map(|c| self.files[c].path.clone());
        if path.is_none() || path == self.listed {
            return false;
        }
        self.closed.retain(|d| !path.as_ref().is_some_and(|p| p.starts_with(d)));
        self.listed = path;
        true
    }

    /// Closes the innermost open folder around the current file, or opens the outermost closed one.
    pub fn step_folder(&mut self, open: bool, seen: &HashSet<u64>) {
        let Some(path) = self.file().map(|f| self.files[f].path.clone()) else { return };
        let around = self.tree(self.file(), seen).into_iter().filter_map(|b| match b {
            Branch::Folder { path: d, open: o, .. } if path.starts_with(&d) && o != open => Some(d),
            _ => None,
        });
        if let Some(d) = around.last() {
            self.set_folder(d, open);
        }
    }

    /// The selected rows, or the one under the cursor.
    pub fn selection(&self) -> std::ops::RangeInclusive<usize> {
        let a = self.anchor.unwrap_or(self.cursor);
        a.min(self.cursor)..=a.max(self.cursor)
    }

    /// A comment on the selection, without its words yet.
    pub fn draft(&self) -> Option<Note> {
        let rows = self.rows.get(self.selection())?;
        let lines: Vec<(usize, &diff::DiffLine)> = rows
            .iter()
            .filter_map(|r| match r.at {
                At::Item(f, i) => match &self.files[f].items[i] {
                    Item::Line(l) => Some((f, l)),
                    Item::Skipped(_) => None,
                },
                _ => None,
            })
            .collect();
        let (file, _) = *lines.first()?;
        let removed = lines.iter().all(|(_, l)| l.kind == Kind::Removed);
        let numbers: Vec<usize> = lines.iter().filter_map(|(_, l)| if removed { l.old } else { l.new }).collect();
        let quote = lines.iter().filter(|(_, l)| removed || l.new.is_some()).map(|(_, l)| l.plain()).find(|t| !t.trim().is_empty());
        Some(Note {
            path: self.files[file].path.clone(),
            removed,
            from: *numbers.iter().min()?,
            to: *numbers.iter().max()?,
            quote: quote.unwrap_or_default().trim().chars().take(80).collect(),
            ..Note::default()
        })
    }

    /// Goes to the nearest line you can comment on in this file, if it isn't on one.
    pub fn to_code(&mut self, seen: &HashSet<u64>) {
        if self.draft().is_some() {
            return;
        }
        self.anchor = None;
        let Some(file) = self.file() else { return };
        if self.is_folded(&self.files[file], seen) {
            self.fold(false, seen);
        }
        let line = |r: &usize| match self.rows[*r].at {
            At::Item(f, i) => f == file && matches!(self.files[f].items[i], Item::Line(_)),
            _ => false,
        };
        // A comment belongs to the line above it, a heading to the lines below.
        let above = matches!(self.rows.get(self.cursor).map(|r| r.at), Some(At::Note(..) | At::Thread(..) | At::Space));
        let before = (0..self.cursor).rev().find(line);
        let after = (self.cursor..self.rows.len()).find(line);
        if let Some(r) = if above { before.or(after) } else { after.or(before) } {
            self.move_to(r);
        }
    }

    pub fn add_note(&mut self, note: Note, seen: &HashSet<u64>) {
        self.anchor = None;
        self.notes.push(note);
        self.rebuild(seen);
    }

    /// The comment under the cursor.
    pub fn note(&self) -> Option<usize> {
        match self.rows.get(self.cursor)?.at {
            At::Note(_, n) => Some(n),
            _ => None,
        }
    }

    /// Gives a comment new words, or takes it away.
    pub fn change_note(&mut self, n: usize, text: Option<String>, seen: &HashSet<u64>) {
        if n >= self.notes.len() {
            return;
        }
        let is_it = |r: &Row| matches!(r.at, At::Note(_, m) if m == n);
        let row = self.rows.iter().position(is_it).unwrap_or(self.cursor);
        let gone = text.is_none();
        match text {
            Some(t) => self.notes[n].text = t,
            None => drop(self.notes.remove(n)),
        }
        self.build(seen);
        self.move_to(row.saturating_sub(gone as usize));
    }

    /// The rows a comment you're writing goes in place of: the old one, or none after its last line.
    pub fn rows_of(&self, note: &Note, editing: Option<usize>) -> Range<usize> {
        let theirs = |at: At| match (editing, at) {
            (Some(n), At::Note(_, m)) => n == m,
            (None, At::Item(f, i)) => {
                let line = match &self.files[f].items[i] {
                    Item::Line(l) => if note.removed { l.old } else { l.new },
                    Item::Skipped(_) => None,
                };
                self.files[f].path == note.path && line == Some(note.place().1)
            }
            _ => false,
        };
        let end = self.rows.iter().rposition(|r| theirs(r.at)).map_or(self.cursor, |r| r) + 1;
        let start = if editing.is_some() { self.rows.iter().position(|r| theirs(r.at)).unwrap_or(end) } else { end };
        start..end
    }

    /// Deletes the comment under the cursor.
    pub fn delete_note(&mut self, seen: &HashSet<u64>) -> bool {
        let Some(At::Note(_, n)) = self.rows.get(self.cursor).map(|r| r.at) else { return false };
        self.change_note(n, None, seen);
        true
    }

    pub fn set_threads(&mut self, threads: Vec<Thread>, seen: &HashSet<u64>) {
        if self.threads != threads {
            self.threads = threads;
            self.rebuild(seen);
        }
    }

    /// Goes to a line in a file, unfolding it if it has to.
    pub fn show_line(&mut self, file: usize, line: Option<usize>, height: usize, seen: &HashSet<u64>) {
        let Some(path) = self.files.get(file).map(|f| f.path.clone()) else { return };
        self.show_file(file);
        self.fold(false, seen);
        if let Some(line) = line {
            self.go_to(Some((path, line)));
            self.scroll = self.cursor.saturating_sub(height / 3);
        }
    }

    /// The comments you haven't sent.
    pub fn take_notes(&mut self, seen: &HashSet<u64>) -> Vec<Note> {
        let (sent, notes) = std::mem::take(&mut self.notes).into_iter().partition(|n| n.sent.is_some());
        self.notes = sent;
        self.rebuild(seen);
        notes
    }

    pub fn unsent(&self) -> usize {
        self.notes.iter().filter(|n| n.sent.is_none()).count()
    }

    /// Sent comments whose lines have changed since.
    pub fn to_check(&self) -> usize {
        self.notes.iter().filter(|n| n.to_check()).count()
    }

    /// Files with changes, leaving out those that are only here for a comment.
    pub fn changed_files(&self) -> usize {
        self.files.iter().filter(|f| f.what != What::Same).count()
    }

    /// Finds where commented lines are now, and brings in files that only have comments.
    pub fn follow_notes(&mut self, dir: &Path, seen: &HashSet<u64>) {
        for n in &mut self.notes {
            n.follow(dir);
        }
        let had = self.files.len();
        self.files.retain(|f| f.what != What::Same);
        let mut paths: Vec<&PathBuf> = self.notes.iter().filter(|n| !n.was.is_empty()).map(|n| &n.path).collect();
        paths.sort();
        paths.dedup();
        paths.retain(|p| !self.files.iter().any(|f| f.path == **p));
        let extra: Vec<FileDiff> = paths
            .into_iter()
            .filter_map(|p| diff::around(dir, p, &self.notes.iter().filter(|n| n.path == *p).map(Note::place).collect::<Vec<_>>()))
            .collect();
        if had > 0 || !extra.is_empty() {
            let place = self.place();
            self.files.extend(extra);
            self.files.sort_by(|a, b| tree_order(&a.path, &b.path));
            self.build(seen);
            self.go_to(place);
        }
    }

    /// Goes to the next or previous comment that isn't finished with.
    pub fn next_note(&mut self, forward: bool, seen: &HashSet<u64>) -> bool {
        // One you're after may be in a folded file.
        let hidden: Vec<PathBuf> = self.files.iter().filter(|f| self.is_folded(f, seen) && self.notes.iter().any(|n| n.path == f.path && !n.done)).map(|f| f.path.clone()).collect();
        if !hidden.is_empty() {
            let place = self.place();
            for p in hidden {
                self.folded.remove(&p);
                self.unfolded.insert(p);
            }
            self.build(seen);
            self.go_to(place);
        }
        self.anchor = None;
        let on = self.note();
        let starts: Vec<usize> = (0..self.rows.len())
            .filter(|r| matches!(self.rows[*r].at, At::Note(_, n) if self.rows[*r].first && !self.notes[n].done && Some(n) != on))
            .collect();
        // Round to the other end after the last.
        let to = if forward {
            starts.iter().find(|r| **r > self.cursor).or(starts.first())
        } else {
            starts.iter().rev().find(|r| **r < self.cursor).or(starts.last())
        };
        if let Some(to) = to {
            self.move_to(*to);
        }
        to.is_some() || on.is_some()
    }

    /// Marks the comment under the cursor as finished with, or not. False if it isn't one you've sent.
    pub fn toggle_done(&mut self, seen: &HashSet<u64>) -> bool {
        let Some(n) = self.note().filter(|n| self.notes[*n].sent.is_some()) else { return false };
        self.notes[n].done = !self.notes[n].done;
        let is_it = |r: &Row| matches!(r.at, At::Note(_, m) if m == n);
        self.build(seen);
        self.move_to(self.rows.iter().position(is_it).unwrap_or(self.cursor));
        true
    }
}

fn note_rows(note: &Note, at: At, width: usize) -> impl Iterator<Item = Row> {
    // Room for what's said beside the first row.
    let room = width.saturating_sub(NOTE_TAIL).max(10);
    let mut rows: Vec<Line> = Vec::new();
    if note.done {
        rows.push(vec![(GREEN, "✓ ".into()), (DIM, short(&note.text, room))]);
    } else if note.sent.is_some() {
        // The first row says who and when, which moves on without the rows being built again.
        rows.push(vec![]);
        rows.extend(words(&note.text, width.saturating_sub(4).max(10)).into_iter().map(|l| vec![(WHITE, l)]));
        for (lines, sign, colour) in note.now.iter().flat_map(|f| [(&f.old, "- ", change_colours().1.0), (&f.new, "+ ", change_colours().0.0)]) {
            let indent = lines.iter().filter(|l| !l.trim().is_empty()).map(|l| l.len() - l.trim_start().len()).min().unwrap_or(0);
            rows.extend(lines.iter().take(MOST_CHANGED).map(|l| vec![(colour, format!("{sign}{}", short(l.get(indent..).unwrap_or(""), width.saturating_sub(6))))]));
            if lines.len() > MOST_CHANGED {
                rows.push(vec![(colour, format!("{sign}and {} more", lines.len() - MOST_CHANGED))]);
            }
        }
    } else {
        rows.extend(words(&note.text, room).into_iter().map(|l| vec![(WHITE, l)]));
    }
    rows.into_iter().enumerate().map(move |(i, text)| Row { at, first: i == 0, text })
}

/// How many lines of a change to show under a comment.
const MOST_CHANGED: usize = 4;

/// One line of this width.
fn short(text: &str, width: usize) -> String {
    let text = clean(&text.replace('\n', " "));
    if text.width() <= width {
        return text;
    }
    let mut out = String::new();
    for c in text.chars() {
        if out.width() + 2 > width {
            break;
        }
        out.push(c);
    }
    out + "…"
}

/// Open threads in full, settled ones on a single row.
fn thread_rows(t: &Thread, at: At, width: usize, say_line: bool) -> Vec<Row> {
    let row = |first, text: String| Row { at, first, text: vec![(TEXT, text)] };
    let place = if say_line && t.line > 0 { format!(", line {}", t.line) } else { String::new() };
    if !t.open {
        let c = &t.comments[0];
        return vec![row(true, format!("{}{place}: {}", c.author, clean(&c.text.replace('\n', " "))))];
    }
    let mut rows = Vec::new();
    for (i, c) in t.comments.iter().enumerate() {
        let place = if i == 0 { place.as_str() } else { "" };
        rows.push(row(true, format!("{}{place}, {}", c.author, crate::ui::ago(c.when))));
        rows.extend(words(&c.text, width.saturating_sub(2)).into_iter().map(|l| row(false, l)));
    }
    rows
}

/// Wraps between words, or inside one that's too long.
pub fn words(text: &str, width: usize) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        let mut now = String::new();
        for word in clean(line).split(' ') {
            if !now.is_empty() && now.width() + 1 + word.width() > width {
                out.push(std::mem::take(&mut now));
            } else if !now.is_empty() {
                now.push(' ');
            }
            now.push_str(word);
            while now.width() > width {
                let cut = now.char_indices().map(|(i, _)| i).skip(1).find(|i| now[..*i].width() >= width).unwrap_or(now.len());
                let rest = now.split_off(cut);
                out.push(std::mem::replace(&mut now, rest));
            }
        }
        out.push(now);
    }
    out
}

impl Note {
    /// The first and last line now.
    pub fn place(&self) -> (usize, usize) {
        self.now.as_ref().map_or((self.from, self.to), |f| (f.from, f.to))
    }

    pub fn change(&self) -> Change {
        self.now.as_ref().map_or(Change::No, |f| f.change)
    }

    pub fn to_check(&self) -> bool {
        self.sent.is_some() && !self.done && self.change() != Change::No
    }

    pub fn follow(&mut self, dir: &Path) {
        if !self.was.is_empty() && !self.removed {
            let text = viewer::read(&dir.join(&self.path)).unwrap_or_default();
            self.now = Some(follow::follow(&self.was, self.from, self.to, &text));
        }
    }

    pub fn lines(&self) -> String {
        let (from, to) = self.place();
        let kind = if self.removed { "removed " } else { "" };
        if from == to { format!("{kind}line {from}") } else { format!("{kind}lines {from}-{to}") }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diff::{DiffLine, What};
    use crate::viewer::TEXT;

    fn line(kind: Kind, old: Option<usize>, new: Option<usize>, text: &str) -> Item {
        Item::Line(DiffLine { kind, old, new, text: vec![(TEXT, text.into())] })
    }

    fn file(path: &str, id: u64) -> FileDiff {
        let items = vec![
            Item::Skipped(2),
            line(Kind::Same, Some(3), Some(3), "a"),
            line(Kind::Removed, Some(4), None, "old one"),
            line(Kind::Added, None, Some(4), "new one"),
            line(Kind::Added, None, Some(5), "new two that is long"),
            line(Kind::Same, Some(5), Some(6), "z"),
        ];
        FileDiff { path: path.into(), what: What::Edited, added: 2, removed: 1, items, message: None, id }
    }

    fn review() -> (Review, HashSet<u64>) {
        let (mut r, seen) = (Review::new(), HashSet::new());
        r.lay_out(10, &seen);
        r.set_files(vec![file("a", 1), file("b", 2), file("c", 3)], &seen);
        (r, seen)
    }

    #[test]
    fn moves_between_changes_and_files() {
        let (mut r, _) = review();
        r.next_change(true);
        assert_eq!(r.rows()[r.cursor].at, At::Item(0, 2));
        r.next_change(true);
        assert_eq!(r.rows()[r.cursor].at, At::Item(1, 2));
        r.next_change(false);
        assert_eq!(r.file(), Some(0));
        r.next_file(true);
        assert_eq!(r.rows()[r.cursor].at, At::Head(1));
    }

    #[test]
    fn seeing_a_file_folds_it_and_moves_on() {
        let (mut r, mut seen) = review();
        r.toggle_seen(&mut seen);
        assert!(seen.contains(&1));
        assert_eq!(r.rows()[r.cursor].at, At::Head(1));
        assert_eq!(r.rows().iter().filter(|x| x.at.file() == Some(0)).count(), 1);
        // New changes to the file mean it needs looking at again.
        r.set_files(vec![file("a", 9), file("b", 2)], &seen);
        assert!(r.rows().iter().filter(|x| x.at.file() == Some(0)).count() > 1);
        assert_eq!(r.rows()[r.cursor].at, At::Head(1));
    }

    #[test]
    fn comments_sit_under_their_lines_and_survive_changes() {
        let (mut r, seen) = review();
        r.next_change(true);
        assert_eq!(r.draft().map(|n| (n.lines(), n.quote)), Some(("removed line 4".into(), "old one".into())));
        r.anchor = Some(r.cursor);
        r.move_by(20);
        let mut n = r.draft().unwrap();
        assert_eq!((n.lines().as_str(), n.quote.as_str()), ("lines 4-6", "new one"));
        (n.text, n.to) = ("why?".into(), 5);
        r.add_note(n, &seen);
        let at = r.rows().iter().position(|x| x.at == At::Note(0, 0)).unwrap();
        assert_eq!(r.rows()[at - 1].at, At::Item(0, 4));
        let mut shorter = file("a", 7);
        shorter.items.truncate(3);
        r.set_files(vec![shorter], &seen);
        r.cursor = r.rows().iter().position(|x| matches!(x.at, At::Note(..))).unwrap();
        assert!(r.delete_note(&seen));
        assert!(r.notes.is_empty());
    }

    #[test]
    fn copes_with_nothing_to_show() {
        let (mut r, mut seen) = (Review::new(), HashSet::new());
        r.lay_out(10, &seen);
        r.set_files(vec![], &seen);
        r.move_by(3);
        r.next_change(true);
        r.next_file(true);
        r.toggle_seen(&mut seen);
        r.fold(true, &seen);
        r.follow_cursor(10);
        r.scroll_by(5, 10);
        assert!(r.draft().is_none());
    }

    #[test]
    fn wraps_comments_between_words() {
        assert_eq!(words("one two three\n\nabcdefgh", 7), ["one two", "three", "", "abcdefg", "h"]);
    }

    #[test]
    fn shows_threads_by_their_lines() {
        let comment = |text: &str| crate::prs::Comment { author: "Tom".into(), when: 0, text: text.into() };
        let thread = |line, open| crate::prs::Thread { id: 1, file: Some("a".into()), line, removed: false, open, comments: vec![comment("Why?")] };
        let line = |n| crate::diff::Item::Line(diff::DiffLine { kind: Kind::Added, old: None, new: Some(n), text: vec![] });
        let file = FileDiff { path: "a".into(), what: diff::What::New, added: 2, removed: 0, items: vec![line(1), line(2)], message: None, id: 1 };
        let (mut r, seen) = (Review::new(), HashSet::new());
        r.set_files(vec![file], &seen);
        // Open on line 1 with a heading and a row of text, settled on line 2, and one whose line isn't here.
        r.set_threads(vec![thread(1, true), thread(2, false), thread(9, false)], &seen);
        let at: Vec<At> = r.rows().iter().map(|r| r.at).collect();
        use At::*;
        assert_eq!(at, [Head(0), Item(0, 0), Thread(0, 0), Thread(0, 0), Item(0, 1), Thread(0, 1), Thread(0, 2), Space]);
        assert!(r.rows()[6].text[0].1.contains("line 9"));
    }

    #[test]
    fn lists_files_as_folders_that_close_once_seen() {
        let paths = ["docs/work/plan.md", "src/Api/a.cs", "src/Orders/Cards/b.cs", "src/Orders/Cards/c.cs", "src/Orders/d.cs", "README.md"];
        let file = |(i, p): (usize, &&str)| FileDiff { path: p.into(), what: diff::What::New, added: 1, removed: 0, items: vec![], message: Some("x".into()), id: i as u64 };
        let (mut r, mut seen) = (Review::new(), HashSet::new());
        r.set_files(paths.iter().enumerate().map(file).collect(), &seen);
        let show = |r: &Review, seen: &HashSet<u64>| -> Vec<String> {
            let row = |b| match b {
                Branch::Folder { name, depth, open, files, seen, .. } => format!("{}{} {name} {seen}/{files}", " ".repeat(depth), if open { "-" } else { "+" }),
                Branch::File { at, depth } => format!("{}{}", " ".repeat(depth), paths[at].rsplit('/').next().unwrap()),
            };
            r.tree(r.file(), seen).into_iter().map(row).collect()
        };
        let all = ["- docs/work 0/1", " plan.md", "- src 0/4", " - Api 0/1", "  a.cs", " - Orders 0/3", "  - Cards 0/2", "   b.cs", "   c.cs", "  d.cs", "README.md"];
        assert_eq!(show(&r, &seen), all);
        // Seeing the plan moves you on, and closes its folder.
        r.list_file(r.file());
        r.toggle_seen(&mut seen);
        assert_eq!(show(&r, &seen)[..2], ["+ docs/work 1/1", "- src 0/4"]);
        // Going back into it opens it while you're there.
        r.next_file(false);
        assert_eq!(show(&r, &seen)[..2], ["- docs/work 1/1", " plan.md"]);
        // Closing one by hand works from inside, a level at a time, until you move to another file in it.
        r.show_file(2);
        assert!(r.list_file(r.file()));
        r.step_folder(false, &seen);
        assert_eq!(show(&r, &seen)[4..6], [" - Orders 0/3", "  + Cards 0/2"]);
        r.step_folder(false, &seen);
        assert_eq!(show(&r, &seen)[4..6], [" + Orders 0/3", "README.md"]);
        r.next_file(true);
        assert!(r.list_file(r.file()));
        assert_eq!(show(&r, &seen)[6], "   b.cs");
    }
}
