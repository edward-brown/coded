//! Read-only git queries. Nothing here changes the repository.
use anyhow::{Context, Result, bail};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Debug, PartialEq)]
pub struct Worktree {
    pub path: PathBuf,
    /// Branch name, or a short commit id when detached.
    pub branch: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Change {
    New,
    Edited,
}

pub fn git(dir: &Path, args: &[&str]) -> Result<Vec<u8>> {
    git_with(dir, args, &[])
}

/// With environment variables that point git at other files.
pub fn git_with(dir: &Path, args: &[&str], env: &[(&str, &Path)]) -> Result<Vec<u8>> {
    let out = Command::new("git")
        .arg("--no-optional-locks")
        .arg("-C")
        .arg(dir)
        .args(["-c", "core.quotepath=off"])
        .args(args)
        .envs(env.iter().copied())
        .output()
        .context("could not run git")?;
    if !out.status.success() {
        bail!("{}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(out.stdout)
}

fn git_line(dir: &Path, args: &[&str]) -> Option<String> {
    let out = git(dir, args).ok()?;
    let s = String::from_utf8_lossy(&out).trim().to_string();
    (!s.is_empty()).then_some(s)
}

/// All worktrees that still exist on disk. The main one comes first.
pub fn worktrees(dir: &Path) -> Result<Vec<Worktree>> {
    let out = git(dir, &["worktree", "list", "--porcelain"])?;
    Ok(parse_worktrees(&String::from_utf8_lossy(&out)).into_iter().filter(|w| w.path.is_dir()).collect())
}

fn parse_worktrees(text: &str) -> Vec<Worktree> {
    let mut all: Vec<Worktree> = Vec::new();
    for line in text.lines() {
        if let Some(p) = line.strip_prefix("worktree ") {
            all.push(Worktree { path: p.into(), branch: String::new() });
        } else if let Some(w) = all.last_mut() {
            if let Some(h) = line.strip_prefix("HEAD ") {
                w.branch = h.chars().take(8).collect();
            } else if let Some(b) = line.strip_prefix("branch refs/heads/") {
                w.branch = b.into();
            }
        }
    }
    all
}

/// The main branch's latest commit, as last fetched.
pub fn main_commit(dir: &Path) -> Option<String> {
    let all = ["origin/HEAD", "origin/main", "origin/master", "main", "master"];
    all.iter().find_map(|b| git_line(dir, &["rev-parse", "--verify", "--quiet", &format!("{b}^{{commit}}")]))
}

/// The commit this worktree branched from, so "changed" means everything done on the branch.
pub fn base(dir: &Path) -> String {
    let remote_head = git_line(dir, &["symbolic-ref", "--quiet", "--short", "refs/remotes/origin/HEAD"]);
    remote_head
        .into_iter()
        .chain(["origin/main", "origin/master", "main", "master"].map(String::from))
        .find_map(|b| git_line(dir, &["merge-base", "HEAD", &b]))
        .unwrap_or_else(|| "HEAD".into())
}

/// Files that differ from the base commit, committed or not, by path relative to `dir`.
pub fn changes(dir: &Path) -> Result<BTreeMap<PathBuf, Change>> {
    let base = base(dir);
    let mut map = BTreeMap::new();
    let out = git(dir, &["diff", "--name-status", "--no-renames", "-z", &base])?;
    let text = String::from_utf8_lossy(&out);
    let mut parts = text.split('\0');
    while let (Some(kind), Some(path)) = (parts.next(), parts.next()) {
        match kind {
            "A" => map.insert(path.into(), Change::New),
            "D" => None,
            _ => map.insert(path.into(), Change::Edited),
        };
    }
    let out = git(dir, &["ls-files", "--others", "--exclude-standard", "-z"])?;
    for p in String::from_utf8_lossy(&out).split('\0').filter(|p| !p.is_empty()) {
        map.insert(p.into(), Change::New);
    }
    Ok(map)
}

/// 1-based numbers of the lines that are new or changed. `None` means the whole file is new.
pub fn changed_lines(dir: &Path, file: &Path) -> Option<HashSet<usize>> {
    let rel = file.strip_prefix(dir).ok()?.to_str()?;
    git(dir, &["ls-files", "--error-unmatch", "--", rel]).ok()?;
    let out = git(dir, &["diff", "--no-color", "--no-ext-diff", "-U0", &base(dir), "--", rel]).ok()?;
    Some(parse_hunks(&String::from_utf8_lossy(&out)))
}

fn parse_hunks(diff: &str) -> HashSet<usize> {
    let mut lines = HashSet::new();
    for h in diff.lines().filter(|l| l.starts_with("@@ ")) {
        let Some(plus) = h.split(' ').find(|p| p.starts_with('+')) else { continue };
        let mut nums = plus[1..].split(',').map(|n| n.parse::<usize>().unwrap_or(0));
        let start = nums.next().unwrap_or(0);
        let count = nums.next().unwrap_or(1);
        lines.extend(start..start + count);
    }
    lines
}

/// Lines containing `text`, as "path:line" and the line itself. Capitals only matter if you type some.
pub fn search(dir: &Path, text: &str, limit: usize) -> Vec<(String, String)> {
    use std::io::{BufRead, BufReader};
    let mut cmd = Command::new("git");
    cmd.arg("--no-optional-locks").arg("-C").arg(dir);
    cmd.args(["grep", "--untracked", "-I", "-n", "-z", "--no-color", "--fixed-strings"]);
    if !text.chars().any(char::is_uppercase) {
        cmd.arg("--ignore-case");
    }
    cmd.args(["-e", text]).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null());
    let Ok(mut child) = cmd.spawn() else { return vec![] };
    let mut found = Vec::new();
    if let Some(out) = child.stdout.take() {
        for line in BufReader::new(out).split(b'\n').map_while(Result::ok) {
            let line = String::from_utf8_lossy(&line);
            let mut parts = line.splitn(3, '\0');
            if let (Some(path), Some(n), Some(text)) = (parts.next(), parts.next(), parts.next()) {
                found.push((format!("{path}:{n}"), text.trim().chars().take(300).collect()));
            }
            if found.len() >= limit {
                break;
            }
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    found
}

/// Every file git doesn't ignore, for "find file".
pub fn all_files(dir: &Path) -> Vec<String> {
    let out = git(dir, &["ls-files", "--cached", "--others", "--exclude-standard", "-z"]).unwrap_or_default();
    let mut files: Vec<String> =
        String::from_utf8_lossy(&out).split('\0').filter(|p| !p.is_empty()).map(String::from).collect();
    files.sort();
    files.dedup();
    files
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_worktrees_with_branches_and_detached_heads() {
        let w = parse_worktrees(
            "worktree /r\nHEAD aaaaaaaaaaaa\nbranch refs/heads/main\n\nworktree /r/.claude/worktrees/x\nHEAD 1d781f8280ca\ndetached\n",
        );
        assert_eq!(w.len(), 2);
        assert_eq!(w[0].branch, "main");
        assert_eq!(w[1].branch, "1d781f82");
    }

    #[test]
    fn reads_changed_line_numbers() {
        let l = parse_hunks("@@ -1,0 +2,3 @@ x\n+a\n@@ -9 +12 @@\n@@ -20,2 +22,0 @@\n");
        assert_eq!(l, HashSet::from([2, 3, 4, 12]));
    }
}
