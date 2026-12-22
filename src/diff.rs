//! Compares a worktree with where its branch began, or with its last commit.
use crate::files::tree_order;
use crate::repo::{self, git, git_with};
use crate::viewer::{self, Line, TEXT};
use anyhow::Result;
use ratatui::style::Color;
use std::path::{Path, PathBuf};
use unicode_width::UnicodeWidthChar;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Scope {
    /// Everything since the branch left the main one.
    Branch,
    /// Only what isn't committed yet.
    Uncommitted,
    /// Only what's new since you last looked at a pull request.
    SinceLooked,
    /// Only what has changed since you last replied to Claude.
    SinceReply,
}

impl Scope {
    fn base(self, dir: &Path) -> String {
        match self {
            Scope::Branch | Scope::SinceLooked | Scope::SinceReply => repo::base(dir),
            Scope::Uncommitted => "HEAD".into(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Same,
    Added,
    Removed,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DiffLine {
    pub kind: Kind,
    pub old: Option<usize>,
    pub new: Option<usize>,
    pub text: Line,
}

impl DiffLine {
    pub fn plain(&self) -> String {
        self.text.iter().map(|(_, t)| t.as_str()).collect()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Line(DiffLine),
    /// Unchanged lines left out.
    Skipped(usize),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum What {
    New,
    Edited,
    Deleted,
    /// Only here because you've commented on it.
    Same,
}

#[derive(Clone, Debug)]
pub struct FileDiff {
    /// Relative to the worktree.
    pub path: PathBuf,
    pub what: What,
    pub added: usize,
    pub removed: usize,
    pub items: Vec<Item>,
    /// Shown instead of the lines.
    pub message: Option<String>,
    /// Changes when the added or removed text does.
    pub id: u64,
}

/// More lines than this in one file is a generated file, not something to read.
const MAX_LINES: usize = 4000;

fn mix(hash: u64, bytes: &[u8]) -> u64 {
    // FNV-1a: the same on every run, unlike Rust's own hasher, so it can be saved.
    bytes.iter().chain(&[0]).fold(hash, |h, b| (h ^ *b as u64).wrapping_mul(0x100_0000_01b3))
}
const SEED: u64 = 0xcbf2_9ce4_8422_2325;

impl FileDiff {
    fn new(path: PathBuf, what: What) -> Self {
        Self { path, what, added: 0, removed: 0, items: vec![], message: None, id: 0 }
    }

    fn finish(mut self) -> Self {
        let mut id = mix(SEED, self.path.to_string_lossy().as_bytes());
        for l in self.lines().filter(|l| l.kind != Kind::Same) {
            id = mix(mix(id, if l.kind == Kind::Added { b"+" } else { b"-" }), l.plain().as_bytes());
        }
        self.id = mix(id, self.message.as_deref().unwrap_or("").as_bytes());
        let total = self.added + self.removed;
        if total > MAX_LINES {
            self.items.clear();
            self.message = Some(format!("{total} changed lines, too many to show here."));
        } else if self.items.is_empty() && self.message.is_none() {
            self.message = Some(if self.what == What::New { "This file is empty." } else { "Only its details changed, not its text." }.into());
        }
        self
    }

    pub fn lines(&self) -> impl Iterator<Item = &DiffLine> {
        self.items.iter().filter_map(|i| match i {
            Item::Line(l) => Some(l),
            Item::Skipped(_) => None,
        })
    }

    /// Adds syntax colours, taken from the whole file so strings and comments come out right.
    /// The new text is on disk, or in the commit `to`.
    fn colour(&mut self, dir: &Path, base: &str, to: Option<&str>, kept: Option<&Path>) {
        let full = dir.join(&self.path);
        let new = match to {
            None => viewer::read(&full).map(|t| viewer::colour(&full, &t)).unwrap_or_default(),
            Some(to) => viewer::colour(&full, &text_at(dir, to, &self.path, kept)),
        };
        let old = if self.removed > 0 {
            viewer::colour(&full, &text_at(dir, base, &self.path, kept))
        } else {
            vec![]
        };
        for i in &mut self.items {
            let Item::Line(l) = i else { continue };
            let from = if l.kind == Kind::Removed { l.old.and_then(|n| old.get(n - 1)) } else { l.new.and_then(|n| new.get(n - 1)) };
            // The file may have changed since the comparison.
            if let Some(c) = from.filter(|c| c.iter().map(|(_, t)| t.as_str()).collect::<String>() == l.plain()) {
                l.text = c.clone();
            }
        }
    }
}

fn text_at(dir: &Path, commit: &str, path: &Path, kept: Option<&Path>) -> String {
    let text = git_with(dir, &["show", &format!("{commit}:{}", path.to_string_lossy())], &also(kept)).unwrap_or_default();
    let text = String::from_utf8_lossy(&text);
    text.strip_prefix('\u{feff}').unwrap_or(&text).to_string()
}

fn run(dir: &Path, base: &str, context: usize, path: Option<&str>) -> Result<Vec<u8>> {
    run_between(dir, &[base], context, path, None)
}

/// Has git look for objects in another folder as well as the repository.
fn also(kept: Option<&Path>) -> Vec<(&'static str, &Path)> {
    kept.map(|k| ("GIT_ALTERNATE_OBJECT_DIRECTORIES", k)).into_iter().collect()
}

fn run_between(dir: &Path, commits: &[&str], context: usize, path: Option<&str>, kept: Option<&Path>) -> Result<Vec<u8>> {
    let context = format!("-U{context}");
    let mut args = vec!["diff", "--no-color", "--no-ext-diff", "--no-textconv", "--no-renames", "--src-prefix=a/", "--dst-prefix=b/", &context];
    args.extend(commits);
    args.push("--");
    args.extend(path);
    git_with(dir, &args, &also(kept))
}

fn untracked(dir: &Path) -> Vec<PathBuf> {
    let out = git(dir, &["ls-files", "--others", "--exclude-standard", "-z"]).unwrap_or_default();
    String::from_utf8_lossy(&out).split('\0').filter(|p| !p.is_empty()).map(PathBuf::from).collect()
}

fn whole_new(dir: &Path, path: PathBuf) -> FileDiff {
    let mut f = FileDiff::new(path, What::New);
    match viewer::read(&dir.join(&f.path)) {
        Err(m) => f.message = Some(m),
        Ok(text) => {
            let line = |(i, l): (usize, &str)| {
                Item::Line(DiffLine { kind: Kind::Added, old: None, new: Some(i + 1), text: vec![(TEXT, viewer::clean(l))] })
            };
            f.items = text.lines().enumerate().map(line).collect();
            f.added = f.items.len();
        }
    }
    f.finish()
}

/// The lines around some places in a file that hasn't changed.
pub fn around(dir: &Path, path: &Path, places: &[(usize, usize)]) -> Option<FileDiff> {
    const CONTEXT: usize = 3;
    let full = dir.join(path);
    let lines = viewer::colour(&full, &viewer::read(&full).ok()?);
    let mut f = FileDiff::new(path.into(), What::Same);
    let mut skipped = 0;
    for (i, text) in lines.into_iter().enumerate() {
        let n = i + 1;
        if places.iter().any(|(from, to)| n + CONTEXT >= *from && n <= to + CONTEXT) {
            if skipped > 0 {
                f.items.push(Item::Skipped(std::mem::take(&mut skipped)));
            }
            f.items.push(Item::Line(DiffLine { kind: Kind::Same, old: Some(n), new: Some(n), text }));
        } else {
            skipped += 1;
        }
    }
    Some(f.finish())
}

/// Every changed file. `None` if nothing has changed since `last`, which is the number returned before.
pub fn all(dir: &Path, scope: Scope, last: Option<u64>) -> Result<Option<(u64, Vec<FileDiff>)>> {
    let base = scope.base(dir);
    let raw = run(dir, &base, 3, None)?;
    let new = untracked(dir);
    let mut seal = mix(SEED, &raw);
    for p in &new {
        seal = mix(seal, p.to_string_lossy().as_bytes());
        if let Ok(m) = std::fs::metadata(dir.join(p)) {
            let time = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos());
            seal = mix(mix(seal, &m.len().to_le_bytes()), &time.to_le_bytes());
        }
    }
    if last == Some(seal) {
        return Ok(None);
    }
    let mut files = parse(&String::from_utf8_lossy(&raw));
    files.extend(new.into_iter().map(|p| whole_new(dir, p)));
    files.sort_by(|a, b| tree_order(&a.path, &b.path));
    Ok(Some((seal, files)))
}

/// Colours every file. Ones that haven't changed since `before` keep the colours they had.
pub fn colour_all(dir: &Path, scope: Scope, files: &mut [FileDiff], before: &[FileDiff]) {
    colour_with(dir, &scope.base(dir), None, None, files, before);
}

/// The changes from one commit to another, in plain text.
pub fn between(dir: &Path, from: &str, to: &str) -> Result<Vec<FileDiff>> {
    compare(dir, from, to, None)
}

/// The changes between two trees that may be kept outside the repository.
pub fn between_kept(dir: &Path, from: &str, to: &str, kept: &Path) -> Result<Vec<FileDiff>> {
    compare(dir, from, to, Some(kept))
}

fn compare(dir: &Path, from: &str, to: &str, kept: Option<&Path>) -> Result<Vec<FileDiff>> {
    let mut files = parse(&String::from_utf8_lossy(&run_between(dir, &[from, to], 3, None, kept)?));
    files.sort_by(|a, b| tree_order(&a.path, &b.path));
    Ok(files)
}

pub fn colour_between(dir: &Path, from: &str, to: &str, files: &mut [FileDiff]) {
    colour_with(dir, from, Some(to), None, files, &[]);
}

pub fn colour_kept(dir: &Path, from: &str, to: &str, kept: &Path, files: &mut [FileDiff], before: &[FileDiff]) {
    colour_with(dir, from, Some(to), Some(kept), files, before);
}

fn colour_with(dir: &Path, base: &str, to: Option<&str>, kept: Option<&Path>, files: &mut [FileDiff], before: &[FileDiff]) {
    let mut left: Vec<&mut FileDiff> = Vec::new();
    for f in files.iter_mut().filter(|f| !f.items.is_empty()) {
        let same = |b: &&FileDiff| b.path == f.path && b.id == f.id && b.items.len() == f.items.len() && b.lines().zip(f.lines()).all(|(x, y)| x.plain() == y.plain());
        match before.iter().find(same) {
            Some(b) => {
                let old: Vec<Line> = b.lines().map(|l| l.text.clone()).collect();
                let lines = f.items.iter_mut().filter_map(|i| if let Item::Line(l) = i { Some(l) } else { None });
                lines.zip(old).for_each(|(l, text)| l.text = text);
            }
            None => left.push(f),
        }
    }
    // Half the cores, so Claude and everything else keep the rest.
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get() / 2).max(1);
    let share = left.len().div_ceil(threads).max(1);
    std::thread::scope(|s| {
        for part in left.chunks_mut(share) {
            s.spawn(move || part.iter_mut().for_each(|f| f.colour(dir, base, to, kept)));
        }
    });
}

/// One whole file with its changes in place. `None` if it hasn't changed.
pub fn one(dir: &Path, file: &Path) -> Option<FileDiff> {
    let rel = file.strip_prefix(dir).ok()?;
    let name = rel.to_str()?;
    let base = Scope::Branch.base(dir);
    let mut f = if git(dir, &["ls-files", "--error-unmatch", "--", name]).is_err() {
        whole_new(dir, rel.into())
    } else {
        parse(&String::from_utf8_lossy(&run(dir, &base, 1_000_000, Some(name)).ok()?)).pop()?
    };
    f.colour(dir, &base, None, None);
    Some(f)
}

fn parse(text: &str) -> Vec<FileDiff> {
    let mut files: Vec<FileDiff> = Vec::new();
    let (mut old, mut new, mut in_hunk) = (0, 0, false);
    for line in text.split('\n') {
        if let Some(names) = line.strip_prefix("diff --git ") {
            // "a/PATH b/PATH", the same path twice as renames are off.
            let path = names.get(2..2 + names.len().saturating_sub(5) / 2).unwrap_or(names);
            files.push(FileDiff::new(path.into(), What::Edited));
            in_hunk = false;
            continue;
        }
        let Some(f) = files.last_mut() else { continue };
        if let Some(h) = line.strip_prefix("@@ ") {
            let start = |sign: char| {
                let part = h.split(' ').find(|p| p.starts_with(sign))?;
                let mut n = part[1..].split(',').map(|n| n.parse::<usize>().unwrap_or(0));
                let (at, count) = (n.next()?, n.next().unwrap_or(1));
                // An empty side is given as the line before it.
                Some(if count == 0 { at + 1 } else { at })
            };
            let (o, n) = (start('-').unwrap_or(1), start('+').unwrap_or(1));
            let skipped = if in_hunk { n.saturating_sub(new) } else { n.saturating_sub(1) };
            if skipped > 0 {
                f.items.push(Item::Skipped(skipped));
            }
            (old, new, in_hunk) = (o, n, true);
        } else if in_hunk {
            let kind = match line.bytes().next() {
                Some(b'+') => Kind::Added,
                Some(b'-') => Kind::Removed,
                Some(b' ') => Kind::Same,
                _ => continue,
            };
            let l = DiffLine {
                kind,
                old: (kind != Kind::Added).then_some(old),
                new: (kind != Kind::Removed).then_some(new),
                text: vec![(TEXT, viewer::clean(&line[1..]))],
            };
            old += l.old.is_some() as usize;
            new += l.new.is_some() as usize;
            f.added += (kind == Kind::Added) as usize;
            f.removed += (kind == Kind::Removed) as usize;
            f.items.push(Item::Line(l));
        } else if line.starts_with("new file") {
            f.what = What::New;
        } else if line.starts_with("deleted file") {
            f.what = What::Deleted;
        } else if line.starts_with("Binary files") {
            f.message = Some("This isn't a text file.".into());
        }
    }
    files.into_iter().map(FileDiff::finish).collect()
}

/// Splits a line into pieces that fit.
pub fn wrap(line: &Line, max: usize) -> Vec<Line> {
    let max = max.max(1);
    let mut rows: Vec<Line> = vec![vec![]];
    let mut width = 0;
    for (colour, text) in line {
        for c in text.chars() {
            let w = c.width().unwrap_or(0);
            if width + w > max {
                rows.push(vec![]);
                width = 0;
            }
            width += w;
            let row = rows.last_mut().expect("never empty");
            match row.last_mut() {
                Some((last, t)) if last == colour => t.push(c),
                _ => row.push((*colour as Color, c.to_string())),
            }
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\
diff --git a/src/a b.cs b/src/a b.cs
index 1..2 100644
--- a/src/a b.cs
+++ b/src/a b.cs
@@ -3,3 +3,4 @@ class A
 same
-old
+new
+-- more
 end
@@ -20 +21,0 @@
-gone
diff --git a/x.png b/x.png
new file mode 100644
Binary files /dev/null and b/x.png differ
diff --git a/dead.txt b/dead.txt
deleted file mode 100644
--- a/dead.txt
+++ /dev/null
@@ -1 +0,0 @@
-bye
\\ No newline at end of file
";

    #[test]
    fn reads_git_diffs() {
        let f = parse(SAMPLE);
        assert_eq!(f.iter().map(|f| f.path.to_str().unwrap()).collect::<Vec<_>>(), ["src/a b.cs", "x.png", "dead.txt"]);
        assert_eq!((f[0].added, f[0].removed, f[0].what), (2, 2, What::Edited));
        let numbers: Vec<_> = f[0].lines().map(|l| (l.old, l.new)).collect();
        assert_eq!(numbers, [(Some(3), Some(3)), (Some(4), None), (None, Some(4)), (None, Some(5)), (Some(5), Some(6)), (Some(20), None)]);
        assert_eq!(f[0].items[0], Item::Skipped(2));
        assert_eq!(f[0].items[6], Item::Skipped(15));
        assert_eq!(f[1].message.as_deref(), Some("This isn't a text file."));
        assert_eq!((f[2].what, f[2].removed), (What::Deleted, 1));
    }

    #[test]
    fn a_files_id_follows_its_changes_only() {
        let id = |s: &str| parse(s)[0].id;
        assert_eq!(id(SAMPLE), id(&SAMPLE.replace("@@ -3,3 +3,4", "@@ -9,3 +9,4").replace(" same", " other")));
        assert_ne!(id(SAMPLE), id(&SAMPLE.replace("+new", "+newer")));
    }

    #[test]
    fn wraps_without_losing_text() {
        let line = vec![(TEXT, "abcde".to_string()), (Color::Red, "日本".to_string())];
        let rows = wrap(&line, 4);
        assert_eq!(rows.iter().map(|r| r.iter().map(|(_, t)| t.as_str()).collect::<String>()).collect::<Vec<_>>(), ["abcd", "e日", "本"]);
        assert_eq!(wrap(&vec![], 4).len(), 1);
    }
}
