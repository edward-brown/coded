//! Works out which worktrees are safe to remove, and removes them.
//!
//! Nothing here uses --force, so git itself still refuses if a worktree has changes.
use crate::repo::{Worktree, git};
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    /// Everything on it is in the main branch.
    Merged,
    /// Its branch has commits the main branch doesn't. Removing the worktree keeps the branch.
    Unmerged(usize),
    /// Can't be removed, and why.
    Keep(String),
}

#[derive(Clone, Debug)]
pub struct Candidate {
    pub path: PathBuf,
    pub state: State,
    /// Unix seconds of the last commit.
    pub last_commit: i64,
    pub picked: bool,
}

/// Looks at every worktree except the main one.
pub fn look(worktrees: &[Worktree], in_use: &[PathBuf]) -> Vec<Candidate> {
    let mut all: Vec<Candidate> = std::thread::scope(|s| {
        let jobs: Vec<_> = worktrees
            .iter()
            .skip(1)
            .filter(|w| w.path.is_dir())
            .map(|w| {
                let in_use = in_use.contains(&w.path);
                s.spawn(move || {
                    let state = if in_use {
                        State::Keep("a session or terminal is open in it".into())
                    } else {
                        state(&w.path)
                    };
                    let last_commit = line(&w.path, &["log", "-1", "--format=%ct"]).and_then(|t| t.parse().ok()).unwrap_or(0);
                    Candidate { path: w.path.clone(), state, last_commit, picked: false }
                })
            })
            .collect();
        jobs.into_iter().filter_map(|j| j.join().ok()).collect()
    });
    all.sort_by_key(|c| {
        let rank = match c.state {
            State::Merged => 0,
            State::Unmerged(_) => 1,
            State::Keep(_) => 2,
        };
        (rank, c.last_commit)
    });
    all
}

fn line(dir: &Path, args: &[&str]) -> Option<String> {
    let s = String::from_utf8_lossy(&git(dir, args).ok()?).trim().to_string();
    (!s.is_empty()).then_some(s)
}

enum Lock {
    None,
    /// Claude Code locks the worktrees it makes, and leaves the lock behind when the session ends.
    LeftByClaude,
    Held(String),
}

fn lock(dir: &Path) -> Lock {
    let Some(file) = line(dir, &["rev-parse", "--path-format=absolute", "--git-path", "locked"]) else { return Lock::None };
    let Ok(reason) = std::fs::read_to_string(file) else { return Lock::None };
    let pid = reason.trim().strip_prefix("claude session ").and_then(|r| r.rsplit_once("(pid ")).map(|(_, r)| r);
    let pid: String = pid.unwrap_or("").chars().take_while(char::is_ascii_digit).collect();
    if pid.is_empty() {
        return Lock::Held("locked".into());
    }
    match Command::new("ps").args(["-p", &pid]).output() {
        Ok(o) if !o.status.success() => Lock::LeftByClaude,
        _ => Lock::Held("a session or terminal is open in it".into()),
    }
}

fn state(dir: &Path) -> State {
    if let Lock::Held(why) = lock(dir) {
        return State::Keep(why);
    }
    match git(dir, &["status", "--porcelain", "--untracked-files=all"]) {
        Err(_) => return State::Keep("git can't read it".into()),
        Ok(out) => match out.split(|b| *b == b'\n').filter(|l| !l.is_empty()).count() {
            0 => {}
            1 => return State::Keep("1 uncommitted file".into()),
            n => return State::Keep(format!("{n} uncommitted files")),
        },
    }
    let main = ["refs/remotes/origin/HEAD", "origin/main", "origin/master", "main", "master"]
        .into_iter()
        .find(|b| line(dir, &["rev-parse", "--verify", "--quiet", b]).is_some());
    let Some(main) = main else { return State::Keep("no main branch to compare with".into()) };
    let ahead = line(dir, &["rev-list", "--count", &format!("{main}..HEAD")]).and_then(|n| n.parse().ok());
    match ahead {
        Some(0) => State::Merged,
        _ if adds_nothing(dir, main) => State::Merged,
        // With no branch, removing it could lose the only way back to its commits.
        Some(n) if on_no_branch(dir) => State::Keep(format!("{} on no branch", count(n))),
        Some(n) => State::Unmerged(n),
        None => State::Keep("git can't compare it".into()),
    }
}

pub fn count(n: usize) -> String {
    if n == 1 { "1 commit".into() } else { format!("{n} commits") }
}

fn on_no_branch(dir: &Path) -> bool {
    line(dir, &["for-each-ref", "--contains", "HEAD", "--count=1", "--format=%(refname)", "refs/heads", "refs/remotes"]).is_none()
}

/// Whether merging it would change nothing, which is how a squashed pull request looks.
fn adds_nothing(dir: &Path, main: &str) -> bool {
    let Some(objects) = line(dir, &["rev-parse", "--path-format=absolute", "--git-path", "objects"]) else { return false };
    let scratch = std::env::temp_dir().join(format!(
        "coded-merge-{}-{}",
        std::process::id(),
        dir.file_name().unwrap_or_default().to_string_lossy()
    ));
    if std::fs::create_dir_all(&scratch).is_err() {
        return false;
    }
    // The trial merge writes to a scratch folder, not to the repository.
    let merged = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["merge-tree", "--write-tree", main, "HEAD"])
        .env("GIT_OBJECT_DIRECTORY", &scratch)
        .env("GIT_ALTERNATE_OBJECT_DIRECTORIES", objects)
        .output();
    let _ = std::fs::remove_dir_all(&scratch);
    let tree = line(dir, &["rev-parse", &format!("{main}^{{tree}}")]);
    merged.is_ok_and(|m| m.status.success() && Some(String::from_utf8_lossy(&m.stdout).trim()) == tree.as_deref())
}

/// Removes worktrees one by one. Returns how many went, and what git said about the rest.
pub fn remove(root: &Path, paths: &[PathBuf]) -> (usize, Vec<String>) {
    let mut problems = Vec::new();
    for p in paths {
        let name = p.file_name().unwrap_or_default().to_string_lossy();
        let path = p.to_string_lossy();
        // Things may have changed since the list was drawn.
        if let State::Keep(why) = state(p) {
            problems.push(format!("{name}: {why}"));
            continue;
        }
        if let Lock::LeftByClaude = lock(p) {
            let _ = git(root, &["worktree", "unlock", &path]);
        }
        if let Err(e) = git(root, &["worktree", "remove", &path]) {
            problems.push(format!("{name}: {e}"));
        }
    }
    (paths.len() - problems.len(), problems)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repo::worktrees;

    #[test]
    fn only_offers_worktrees_that_lose_nothing() {
        let dir = std::env::temp_dir().join(format!("coded-tidy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dir = dir.canonicalize().unwrap();
        let root = dir.join("repo");
        std::fs::create_dir_all(&root).unwrap();
        let run = |at: &Path, args: &[&str]| {
            let mut all = vec!["-c", "user.name=T", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"];
            all.extend(args);
            git(at, &all).unwrap();
        };
        let commit = |at: &Path, file: &str| {
            std::fs::write(at.join(file), file).unwrap();
            run(at, &["add", "--all"]);
            run(at, &["commit", "--quiet", "--message", file]);
        };
        run(&root, &["init", "--quiet", "--initial-branch=main"]);
        commit(&root, "start");
        let add = |name: &str, detached: bool| {
            let path = dir.join(name);
            let p = path.to_string_lossy().into_owned();
            if detached {
                run(&root, &["worktree", "add", "--quiet", "--detach", &p]);
            } else {
                run(&root, &["worktree", "add", "--quiet", "-b", name, &p]);
            }
            path
        };
        add("untouched", false);
        let squashed = add("squashed", false);
        commit(&squashed, "one");
        commit(&squashed, "two");
        commit(&add("ahead", false), "three");
        commit(&add("loose", true), "four");
        std::fs::write(add("dirty", false).join("new"), "x").unwrap();
        add("busy", false);
        add("locked", false);
        run(&root, &["worktree", "lock", &dir.join("locked").to_string_lossy()]);
        let claude = |name: &str, pid: u32| {
            let path = add(name, false).to_string_lossy().into_owned();
            let reason = format!("claude session {name} (pid {pid} start 5)");
            run(&root, &["worktree", "lock", "--reason", &reason, &path]);
        };
        claude("claude-open", std::process::id());
        claude("claude-done", 4_000_000);
        run(&root, &["merge", "--quiet", "--squash", "squashed"]);
        run(&root, &["commit", "--quiet", "--message", "Squashed"]);

        let found = look(&worktrees(&root).unwrap(), &[dir.join("busy")]);
        let state = |name: &str| found.iter().find(|c| c.path == dir.join(name)).unwrap().state.clone();
        assert_eq!(state("untouched"), State::Merged);
        assert_eq!(state("squashed"), State::Merged);
        assert_eq!(state("ahead"), State::Unmerged(1));
        assert_eq!(state("loose"), State::Keep("1 commit on no branch".into()));
        assert_eq!(state("dirty"), State::Keep("1 uncommitted file".into()));
        assert_eq!(state("busy"), State::Keep("a session or terminal is open in it".into()));
        assert_eq!(state("locked"), State::Keep("locked".into()));
        assert_eq!(state("claude-open"), State::Keep("a session or terminal is open in it".into()));
        assert_eq!(state("claude-done"), State::Merged);

        let (gone, problems) = remove(&root, &["squashed", "ahead", "claude-done", "dirty"].map(|n| dir.join(n)));
        assert_eq!((gone, problems.len()), (3, 1));
        assert!(!dir.join("squashed").exists() && dir.join("dirty").exists());
        assert!(git(&root, &["rev-parse", "--verify", "ahead"]).is_ok(), "the branch must stay");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
