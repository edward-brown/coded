//! What a worktree looked like when you last replied, so what Claude did next can be told apart.
//!
//! Each reply has its own folder outside the repository, with a git index and the objects that only it
//! needs. The repository's own index and objects are read but never written.
use crate::diff::{self, FileDiff};
use crate::repo::{self, git, git_with};
use anyhow::{Context, Result};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Clone, Debug, PartialEq)]
pub struct Reply {
    pub at: i64,
    pub worktree: PathBuf,
    /// Its folder.
    pub store: PathBuf,
    /// The files, as a git tree.
    pub tree: String,
    /// Where the branch began at the time. Merging the main branch moves it.
    pub base: String,
}

/// Records every file in a worktree that git doesn't ignore.
fn record(worktree: &Path, store: &Path) -> Result<String> {
    let index = store.join("index");
    let objects = store.join("objects");
    std::fs::create_dir_all(&objects)?;
    let inside = |what: &str| -> Result<PathBuf> {
        let out = git(worktree, &["rev-parse", "--path-format=absolute", "--git-path", what])?;
        Ok(String::from_utf8_lossy(&out).trim().into())
    };
    if !index.exists() {
        // Starting from the real one means only files that have changed need reading.
        let _ = std::fs::copy(inside("index")?, &index);
    }
    let theirs = inside("objects")?;
    let env = [("GIT_INDEX_FILE", index.as_path()), ("GIT_OBJECT_DIRECTORY", &objects), ("GIT_ALTERNATE_OBJECT_DIRECTORIES", &theirs)];
    git_with(worktree, &["-c", "core.safecrlf=false", "add", "--all", "--ignore-errors"], &env)?;
    let tree = git_with(worktree, &["write-tree"], &env)?;
    Ok(String::from_utf8_lossy(&tree).trim().into())
}

impl Reply {
    pub fn take(worktree: &Path, store: PathBuf, at: i64) -> Result<Reply> {
        let tree = record(worktree, &store).inspect_err(|_| drop(std::fs::remove_dir_all(&store)))?;
        Ok(Reply { at, worktree: worktree.into(), store, tree, base: repo::base(worktree) })
    }

    pub fn forget(&self) {
        let _ = std::fs::remove_dir_all(&self.store);
    }

    /// What has changed since, in plain text. `None` if nothing has moved since `last`, the tree returned before.
    pub fn changes(&self, last: Option<&str>) -> Result<Option<(String, Vec<FileDiff>)>> {
        let dir = &self.worktree;
        let now = record(dir, &self.store)?;
        if last == Some(&now) {
            return Ok(None);
        }
        let objects = self.store.join("objects");
        let mut files = diff::between_kept(dir, &self.tree, &now, &objects)?;
        let base = repo::base(dir);
        if base != self.base {
            // The main branch was merged in. Leave out what came with it.
            let names = |from: &str, to: &str| -> Result<HashSet<PathBuf>> {
                let env = [("GIT_ALTERNATE_OBJECT_DIRECTORIES", objects.as_path())];
                let out = git_with(dir, &["diff", "--name-only", "--no-renames", "-z", from, to], &env)?;
                Ok(String::from_utf8_lossy(&out).split('\0').map(PathBuf::from).collect())
            };
            let ours: HashSet<PathBuf> = names(&base, &now)?.union(&names(&self.base, &self.tree)?).cloned().collect();
            files.retain(|f| ours.contains(&f.path));
        }
        Ok(Some((now, files)))
    }

    pub fn colour(&self, now: &str, files: &mut [FileDiff], before: &[FileDiff]) {
        diff::colour_kept(&self.worktree, &self.tree, now, &self.store.join("objects"), files, before);
    }

    fn to_json(&self) -> serde_json::Value {
        serde_json::json!({"at": self.at, "worktree": self.worktree, "store": self.store, "tree": self.tree, "base": self.base})
    }

    fn from_json(v: &serde_json::Value) -> Option<Reply> {
        let text = |k: &str| v[k].as_str().map(String::from);
        let r = Reply { at: v["at"].as_i64()?, worktree: text("worktree")?.into(), store: text("store")?.into(), tree: text("tree")?, base: text("base")? };
        (r.store.is_dir() && r.worktree.is_dir()).then_some(r)
    }
}

type Json = serde_json::Map<String, serde_json::Value>;

fn read(folder: &Path) -> Json {
    std::fs::read(folder.join("replies.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// The last reply in each session, from before coded was closed.
pub fn load(folder: &Path) -> Vec<(String, Reply)> {
    let saved: Vec<(String, Reply)> = read(folder).iter().filter_map(|(id, v)| Some((id.clone(), Reply::from_json(v)?))).collect();
    // Another coded may be using a new one it hasn't saved yet.
    let old = |p: &Path, days: u64| {
        let age = std::fs::metadata(p).ok().and_then(|m| m.modified().ok()?.elapsed().ok());
        age.is_some_and(|a| a > Duration::from_secs(days * 86400))
    };
    for e in std::fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()) {
        let used = saved.iter().any(|(_, r)| r.store == e);
        if old(&e, if used { 30 } else { 1 }) {
            let _ = std::fs::remove_dir_all(e);
        }
    }
    saved.into_iter().filter(|(_, r)| r.store.is_dir()).collect()
}

/// Saves one session's reply beside the others, which another coded may have written.
pub fn save(folder: &Path, id: &str, reply: &Reply) -> Result<()> {
    let mut all = read(folder);
    all.retain(|_, v| Reply::from_json(v).is_some());
    all.insert(id.into(), reply.to_json());
    let file = folder.join("replies.json");
    let new = folder.join(format!("replies.json.{}", std::process::id()));
    std::fs::write(&new, serde_json::Value::Object(all).to_string()).context("couldn't save the reply")?;
    Ok(std::fs::rename(new, file)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_only_what_changed_since() {
        let dir = std::env::temp_dir().join(format!("coded-since-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let at = dir.join("repo");
        std::fs::create_dir_all(&at).unwrap();
        let run = |args: &[&str]| {
            let mut all = vec!["-c", "user.name=A", "-c", "user.email=a@example.com", "-c", "commit.gpgsign=false"];
            all.extend(args);
            git(&at, &all).unwrap()
        };
        let write = |name: &str, text: &str| std::fs::write(at.join(name), text).unwrap();
        run(&["init", "--quiet", "--initial-branch=main"]);
        write(".gitignore", "secret\n");
        for f in ["kept", "edited", "gone", "theirs", "both"] {
            write(f, "one\ntwo\nthree\nfour\nfive\nsix\nseven\neight\n");
        }
        run(&["add", "--all"]);
        run(&["commit", "--quiet", "--message=Start"]);
        run(&["checkout", "--quiet", "-b", "work"]);
        // Before the reply: one file changed, one new, one staged.
        write("edited", "before\n");
        write("new", "before\n");
        write("staged", "before\n");
        run(&["add", "staged"]);
        let count = || String::from_utf8_lossy(&run(&["count-objects"])).to_string();
        let (objects, status) = (count(), run(&["status", "--porcelain"]));
        let reply = Reply::take(&at, dir.join("store"), 5).unwrap();
        let (seal, files) = reply.changes(None).unwrap().unwrap();
        assert!(files.is_empty());
        assert!(reply.changes(Some(&seal)).unwrap().is_none());

        write("new", "after\n");
        write("secret", "x\n");
        write("another", "x\n");
        std::fs::remove_file(at.join("gone")).unwrap();
        let names = |r: &Reply| r.changes(None).unwrap().unwrap().1.iter().map(|f| f.path.to_string_lossy().into_owned()).collect::<Vec<_>>();
        assert_eq!(names(&reply), ["another", "gone", "new"]);
        let (now, mut files) = reply.changes(Some(&seal)).unwrap().unwrap();
        reply.colour(&now, &mut files, &[]);
        assert_eq!((files[2].added, files[2].removed), (1, 1));
        // The repository is just as it was.
        assert_eq!(count(), objects);
        std::fs::remove_file(at.join("another")).unwrap();
        write("gone", "one\ntwo\nthree\nfour\nfive\nsix\nseven\neight\n");
        assert_eq!(run(&["status", "--porcelain"]), status);

        // Merging the main branch brings in someone else's work, which isn't Claude's.
        run(&["add", "--all"]);
        run(&["commit", "--quiet", "--message=Work"]);
        run(&["checkout", "--quiet", "main"]);
        write("theirs", "changed\n");
        run(&["commit", "--quiet", "--all", "--message=Theirs"]);
        run(&["checkout", "--quiet", "work"]);
        run(&["merge", "--quiet", "--no-edit", "main"]);
        assert_eq!(names(&reply), ["new"]);

        save(&dir, "a", &reply).unwrap();
        save(&dir, "b", &Reply { worktree: "/nowhere".into(), ..reply.clone() }).unwrap();
        assert_eq!(load(&dir), [("a".to_string(), reply.clone())]);
        reply.forget();
        assert!(load(&dir).is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
