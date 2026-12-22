//! The file explorer. Folders are read from disk only while they are open.
use crate::repo::Change;
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

pub struct Row {
    pub path: PathBuf,
    pub name: String,
    pub depth: usize,
    pub is_dir: bool,
    pub open: bool,
    pub change: Option<Change>,
    /// A closed or open folder with changes somewhere inside.
    pub has_changes: bool,
}

pub struct Tree {
    pub root: PathBuf,
    pub rows: Vec<Row>,
    pub selected: usize,
    pub scroll: usize,
    open: HashSet<PathBuf>,
    changes: Option<BTreeMap<PathBuf, Change>>,
}

/// With more changed files than this, opening all their folders would bury the tree.
const AUTO_OPEN_LIMIT: usize = 15;

/// The order files have in a tree: folders before files, and capitals ignored.
pub fn tree_order(a: &Path, b: &Path) -> Ordering {
    let (mut a, mut b) = (a.components().peekable(), b.components().peekable());
    loop {
        let (x, y) = match (a.next(), b.next()) {
            (Some(x), Some(y)) if x == y => continue,
            (Some(x), Some(y)) => (x, y),
            (x, y) => return x.is_some().cmp(&y.is_some()),
        };
        let name = |c: std::path::Component| c.as_os_str().to_string_lossy().to_lowercase();
        return b.peek().is_some().cmp(&a.peek().is_some()).then_with(|| name(x).cmp(&name(y))).then(x.cmp(&y));
    }
}

impl Tree {
    pub fn new(root: PathBuf) -> Self {
        let mut t = Self { root, rows: vec![], selected: 0, scroll: 0, open: HashSet::new(), changes: None };
        t.refresh();
        t
    }

    pub fn set_changes(&mut self, changes: BTreeMap<PathBuf, Change>) {
        if self.changes.is_none() && changes.len() <= AUTO_OPEN_LIMIT {
            for p in changes.keys() {
                self.open_parents(&self.root.join(p));
            }
        }
        self.changes = Some(changes);
        self.refresh();
    }

    fn open_parents(&mut self, path: &Path) {
        for a in path.ancestors().skip(1).take_while(|a| *a != self.root && a.starts_with(&self.root)) {
            self.open.insert(a.into());
        }
    }

    pub fn refresh(&mut self) {
        let keep = self.rows.get(self.selected).map(|r| r.path.clone());
        let mut rows = Vec::new();
        self.read(&self.root, 0, &mut rows);
        self.rows = rows;
        self.selected = keep
            .and_then(|k| self.rows.iter().position(|r| r.path == k))
            .unwrap_or(self.selected)
            .min(self.rows.len().saturating_sub(1));
    }

    fn read(&self, dir: &Path, depth: usize, rows: &mut Vec<Row>) {
        let mut entries: Vec<(bool, String, PathBuf)> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| (e.path().is_dir(), e.file_name().to_string_lossy().into_owned(), e.path()))
            .filter(|(_, n, _)| n != ".git" && n != ".DS_Store")
            .collect();
        entries.sort_by_cached_key(|(is_dir, n, _)| (!is_dir, n.to_lowercase()));
        for (is_dir, name, path) in entries {
            let rel = path.strip_prefix(&self.root).unwrap_or(&path);
            let changes = self.changes.as_ref();
            let change = changes.and_then(|c| c.get(rel)).copied();
            let has_changes = is_dir
                && changes.is_some_and(|c| {
                    c.range(rel.to_path_buf()..).take_while(|(p, _)| p.starts_with(rel)).next().is_some()
                });
            let open = is_dir && self.open.contains(&path);
            rows.push(Row { path: path.clone(), name, depth, is_dir, open, change, has_changes });
            if open {
                self.read(&path, depth + 1, rows);
            }
        }
    }

    /// Changed files that still exist, in order.
    pub fn changed(&self) -> Vec<PathBuf> {
        let mut files: Vec<&PathBuf> = self.changes.iter().flatten().map(|(p, _)| p).collect();
        files.sort_by(|a, b| tree_order(a, b));
        files.into_iter().map(|p| self.root.join(p)).collect()
    }

    pub fn move_by(&mut self, by: isize) {
        self.selected = self.selected.saturating_add_signed(by).min(self.rows.len().saturating_sub(1));
    }

    /// Opens or closes a folder. Returns the path when the row is a file.
    pub fn activate(&mut self, i: usize) -> Option<PathBuf> {
        let row = self.rows.get(i)?;
        self.selected = i;
        if !row.is_dir {
            return Some(row.path.clone());
        }
        let (path, open) = (row.path.clone(), row.open);
        self.set_open(path, !open);
        None
    }

    fn set_open(&mut self, path: PathBuf, open: bool) {
        if open {
            self.open.insert(path);
        } else {
            self.open.remove(&path);
        }
        self.refresh();
    }

    pub fn right(&mut self) {
        match self.rows.get(self.selected) {
            Some(r) if r.is_dir && !r.open => self.set_open(r.path.clone(), true),
            Some(r) if r.is_dir => self.move_by(1),
            _ => {}
        }
    }

    pub fn left(&mut self) {
        let Some(r) = self.rows.get(self.selected) else { return };
        if r.is_dir && r.open {
            return self.set_open(r.path.clone(), false);
        }
        let depth = r.depth;
        if let Some(i) = self.rows[..self.selected].iter().rposition(|r| r.depth < depth) {
            self.selected = i;
        }
    }

    pub fn reveal(&mut self, path: &Path) {
        self.open_parents(path);
        self.refresh();
        if let Some(i) = self.rows.iter().position(|r| r.path == path) {
            self.selected = i;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn puts_folders_before_files() {
        let mut p: Vec<&Path> = ["b.cs", "src/z.cs", "Docs/a.md", "src/Orders/x.cs", "src/Api/y.cs", "A.cs"].map(Path::new).to_vec();
        p.sort_by(|a, b| tree_order(a, b));
        assert_eq!(p, ["Docs/a.md", "src/Api/y.cs", "src/Orders/x.cs", "src/z.cs", "A.cs", "b.cs"].map(Path::new));
    }

    #[test]
    fn opens_to_changed_files_and_keeps_the_selection() {
        let root = std::env::temp_dir().join(format!("coded-tree-{}", std::process::id()));
        for f in ["src/Orders/A.cs", "src/Orders-old/B.cs", "docs/x.md", "z.txt"] {
            let p = root.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "x").unwrap();
        }
        let mut t = Tree::new(root.clone());
        let names = |t: &Tree| t.rows.iter().map(|r| r.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&t), ["docs", "src", "z.txt"]);
        t.selected = 2;
        t.set_changes([(PathBuf::from("src/Orders/A.cs"), Change::New)].into());
        assert_eq!(names(&t), ["docs", "src", "Orders", "A.cs", "Orders-old", "z.txt"]);
        assert_eq!(t.rows[t.selected].name, "z.txt");
        let marked: Vec<_> = t.rows.iter().filter(|r| r.has_changes).map(|r| r.name.as_str()).collect();
        assert_eq!(marked, ["src", "Orders"]);
        t.selected = 3;
        t.left();
        assert_eq!(t.rows[t.selected].name, "Orders");
        t.left();
        assert_eq!(names(&t), ["docs", "src", "Orders", "Orders-old", "z.txt"]);
        std::fs::remove_dir_all(root).unwrap();
    }
}
