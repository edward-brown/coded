//! Pull requests in Azure DevOps, through the `az` command line and whatever it's signed in to.
//!
//! Reading happens in the background. The only thing written is your vote, once you confirm it.
use crate::diff::{self, FileDiff};
use crate::repo::git;
use crate::sessions::parse_time;
use crate::viewer::clean;
use anyhow::{Context, Result, anyhow, bail};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Where the repository lives.
#[derive(Clone, Debug, PartialEq)]
pub struct Remote {
    pub org: String,
    pub project: String,
    pub repo: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Reviewer {
    pub name: String,
    pub vote: i64,
    pub you: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, PartialOrd, Eq, Ord)]
pub enum Group {
    Review,
    Yours,
    Voted,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pr {
    pub id: u64,
    pub title: String,
    pub author: String,
    pub draft: bool,
    pub source: String,
    pub target: String,
    /// Latest commits on each side, when Azure DevOps has worked them out.
    pub source_commit: String,
    pub target_commit: String,
    pub created: i64,
    pub reviewers: Vec<Reviewer>,
    pub my_vote: i64,
    pub group: Group,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Comment {
    pub author: String,
    pub when: i64,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Thread {
    pub id: u64,
    pub file: Option<PathBuf>,
    pub line: usize,
    /// On a removed line, so the number counts in the old file.
    pub removed: bool,
    pub open: bool,
    pub comments: Vec<Comment>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Check {
    Passed,
    Running,
    Failed,
}

#[derive(Clone, Debug, Default)]
pub struct Details {
    pub description: String,
    pub work_items: Vec<(u64, String)>,
    pub checks: Vec<(String, Check)>,
    pub threads: Vec<Thread>,
    /// Why the comments couldn't be fetched.
    pub threads_problem: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Vote {
    Approve,
    Suggestions,
    Wait,
    Reject,
}

impl Vote {
    pub const ALL: [Vote; 4] = [Vote::Approve, Vote::Suggestions, Vote::Wait, Vote::Reject];

    pub fn label(self) -> &'static str {
        match self {
            Vote::Approve => "Approve",
            Vote::Suggestions => "Approve with suggestions",
            Vote::Wait => "Wait for author",
            Vote::Reject => "Reject",
        }
    }

    pub fn number(self) -> i64 {
        match self {
            Vote::Approve => 10,
            Vote::Suggestions => 5,
            Vote::Wait => -5,
            Vote::Reject => -10,
        }
    }

    fn argument(self) -> &'static str {
        match self {
            Vote::Approve => "approve",
            Vote::Suggestions => "approve-with-suggestions",
            Vote::Wait => "wait-for-author",
            Vote::Reject => "reject",
        }
    }
}

/// What a vote's number means.
pub fn vote_name(vote: i64) -> &'static str {
    match vote {
        10 => "approved",
        5 => "approved with suggestions",
        -5 => "waiting for author",
        -10 => "rejected",
        _ => "no vote yet",
    }
}

impl Remote {
    /// `None` if the repository isn't in Azure DevOps.
    pub fn of(dir: &Path) -> Option<Self> {
        let url = git(dir, &["config", "--get", "remote.origin.url"]).ok()?;
        Self::parse(String::from_utf8_lossy(&url).trim())
    }

    fn parse(url: &str) -> Option<Self> {
        let new = |org: &str, project: &str, repo: &str| {
            let repo = repo.trim_end_matches('/');
            Some(Self { org: org.into(), project: plain(project), repo: plain(repo) }).filter(|r| !r.repo.is_empty())
        };
        if let Some(rest) = url.strip_prefix("git@ssh.dev.azure.com:v3/") {
            let mut p = rest.splitn(3, '/');
            return new(&format!("https://dev.azure.com/{}", p.next()?), p.next()?, p.next()?);
        }
        let rest = url.strip_prefix("https://")?;
        // The address may start with a user name.
        let rest = rest.split_once('@').filter(|(user, _)| !user.contains('/')).map_or(rest, |(_, r)| r);
        let (place, repo) = rest.split_once("/_git/")?;
        let (host, path) = place.split_once('/').unwrap_or((place, ""));
        if host == "dev.azure.com" {
            let (org, project) = path.split_once('/').unwrap_or((path, repo));
            return new(&format!("https://dev.azure.com/{org}"), project, repo);
        }
        host.ends_with(".visualstudio.com").then(|| {
            let project = path.strip_prefix("DefaultCollection/").unwrap_or(path);
            new(&format!("https://{host}"), if project.is_empty() { repo } else { project }, repo)
        })?
    }

    pub fn address(&self, id: u64) -> String {
        let safe = |s: &str| s.replace(' ', "%20");
        format!("{}/{}/_git/{}/pullrequest/{id}", self.org, safe(&self.project), safe(&self.repo))
    }

    pub fn work_item_address(&self, id: u64) -> String {
        format!("{}/{}/_workitems/edit/{id}", self.org, self.project.replace(' ', "%20"))
    }
}

fn plain(s: &str) -> String {
    s.replace("%20", " ")
}

/// Runs `az` and reads its JSON.
pub fn az(args: &[&str]) -> Result<Value> {
    let out = Command::new("az")
        .args(args)
        .args(["--only-show-errors", "-o", "json"])
        .env("AZURE_CORE_NO_COLOR", "true")
        .stdin(Stdio::null())
        .output()
        .map_err(|_| anyhow!("Couldn't run az. Install the Azure CLI, then its azure-devops extension."))?;
    if !out.status.success() {
        let said = String::from_utf8_lossy(&out.stderr);
        let line = said.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("az stopped without saying why");
        // When az itself breaks, what matters is at the end.
        let broke = line.contains("failed with an unexpected error");
        let line = if broke { said.lines().map(str::trim).rfind(|l| !l.is_empty() && !l.starts_with("To ")).unwrap_or(line) } else { line };
        let line = line.trim_start_matches("ERROR: ");
        bail!("{}", without_json(line));
    }
    if out.stdout.iter().all(u8::is_ascii_whitespace) {
        return Ok(Value::Null);
    }
    serde_json::from_slice(&out.stdout).context("az answered with something that isn't JSON")
}

/// `az rest` wraps what Azure DevOps said in the whole of its reply. This is only what it said.
fn without_json(line: &str) -> String {
    let reply = line.split_once("({").and_then(|(_, r)| serde_json::from_str::<Value>(&format!("{{{}", r.strip_suffix(')')?)).ok());
    reply.and_then(|r| Some(r["message"].as_str()?.to_string())).unwrap_or(line.into())
}

pub fn text(v: &Value) -> String {
    v.as_str().unwrap_or("").to_string()
}

pub fn list<'a>(v: &'a Value) -> impl Iterator<Item = &'a Value> {
    v.as_array().into_iter().flatten()
}

/// Every open pull request that you opened or are a reviewer on.
pub fn mine(r: &Remote) -> Result<Vec<Pr>> {
    let ask = |who: &str| {
        az(&["repos", "pr", "list", "--org", &r.org, "--project", &r.project, "--repository", &r.repo, "--status", "active", "--top", "100", who, "me"])
    };
    // Each call takes a second or two, so make them together.
    let (opened, reviewing) = std::thread::scope(|s| {
        let opened = s.spawn(|| ask("--creator"));
        let reviewing = ask("--reviewer");
        (opened.join().unwrap_or_else(|_| Err(anyhow!("az stopped"))), reviewing)
    });
    let account = az(&["account", "show"]).map(|a| text(&a["user"]["name"])).unwrap_or_default();
    Ok(sort_out(&opened?, &reviewing?, &account))
}

fn sort_out(opened: &Value, reviewing: &Value, account: &str) -> Vec<Pr> {
    // Azure DevOps filters by you but doesn't say which reviewer you are.
    let me = list(opened).map(|p| text(&p["createdBy"]["id"])).find(|id| !id.is_empty()).or_else(|| {
        let named = |v: &Value| v["uniqueName"].as_str().is_some_and(|n| !account.is_empty() && n.eq_ignore_ascii_case(account));
        list(reviewing).flat_map(|p| list(&p["reviewers"])).find(|v| named(v)).map(|v| text(&v["id"]))
    });
    let me = me.or_else(|| {
        // The one person on every pull request you review.
        let mut prs = list(reviewing);
        let first: Vec<String> = list(&prs.next()?["reviewers"]).map(|v| text(&v["id"])).collect();
        let rest: Vec<&Value> = prs.collect();
        let on_all: Vec<&String> = first.iter().filter(|id| rest.iter().all(|p| list(&p["reviewers"]).any(|v| v["id"] == **id))).collect();
        (on_all.len() == 1).then(|| on_all[0].clone())
    });
    let me = me.unwrap_or_default();
    let mut all: Vec<Pr> = list(opened).filter_map(|p| read_pr(p, &me, true)).collect();
    for p in list(reviewing).filter_map(|p| read_pr(p, &me, false)) {
        if !all.iter().any(|a| a.id == p.id) {
            all.push(p);
        }
    }
    all.sort_by_key(|p| (p.group, std::cmp::Reverse(p.created)));
    all
}

fn read_pr(p: &Value, me: &str, yours: bool) -> Option<Pr> {
    let branch = |v: &Value| text(v).trim_start_matches("refs/heads/").to_string();
    let reviewers: Vec<Reviewer> = list(&p["reviewers"])
        .map(|v| Reviewer { name: text(&v["displayName"]), vote: v["vote"].as_i64().unwrap_or(0), you: !me.is_empty() && v["id"] == me })
        .collect();
    let my_vote = reviewers.iter().find(|v| v.you).map_or(0, |v| v.vote);
    Some(Pr {
        id: p["pullRequestId"].as_u64()?,
        title: clean(&text(&p["title"])),
        author: text(&p["createdBy"]["displayName"]),
        draft: p["isDraft"] == true,
        source: branch(&p["sourceRefName"]),
        target: branch(&p["targetRefName"]),
        source_commit: text(&p["lastMergeSourceCommit"]["commitId"]),
        target_commit: text(&p["lastMergeTargetCommit"]["commitId"]),
        created: p["creationDate"].as_str().and_then(parse_time).unwrap_or(0),
        reviewers,
        my_vote,
        group: if yours { Group::Yours } else if my_vote == 0 { Group::Review } else { Group::Voted },
    })
}

/// The parts of a pull request that need asking for one by one.
pub fn details(r: &Remote, id: u64) -> Result<Details> {
    let n = id.to_string();
    std::thread::scope(|s| {
        let show = s.spawn(|| az(&["repos", "pr", "show", "--org", &r.org, "--id", &n]));
        let items = s.spawn(|| az(&["repos", "pr", "work-item", "list", "--org", &r.org, "--id", &n]));
        let checks = s.spawn(|| az(&["repos", "pr", "policy", "list", "--org", &r.org, "--id", &n]));
        let threads = threads(r, id);
        let get = |j: std::thread::ScopedJoinHandle<Result<Value>>| j.join().unwrap_or_else(|_| Err(anyhow!("az stopped")));
        let show = get(show)?;
        let (threads, threads_problem) = match threads {
            Ok(t) => (t, None),
            Err(e) => (vec![], Some(format!("{e:#}"))),
        };
        Ok(Details {
            // The list cuts long descriptions short, so this comes from the pull request itself.
            description: text(&show["description"]),
            // Neither of these is worth failing over.
            work_items: get(items).map(|v| read_work_items(&v)).unwrap_or_default(),
            checks: get(checks).map(|v| read_checks(&v)).unwrap_or_default(),
            threads,
            threads_problem,
        })
    })
}

fn read_work_items(v: &Value) -> Vec<(u64, String)> {
    list(v).filter_map(|w| Some((w["id"].as_u64()?, text(&w["fields"]["System.Title"])))).collect()
}

fn read_checks(v: &Value) -> Vec<(String, Check)> {
    let read = |p: &Value| {
        let state = match p["status"].as_str()? {
            "approved" => Check::Passed,
            "running" | "queued" => Check::Running,
            "rejected" | "broken" => Check::Failed,
            _ => return None,
        };
        let c = &p["configuration"];
        if c["isEnabled"] == false || c["isDeleted"] == true {
            return None;
        }
        let own = text(&c["settings"]["displayName"]);
        let name = if own.is_empty() { text(&c["type"]["displayName"]) } else { own };
        Some((name, state))
    };
    list(v).filter_map(read).collect()
}

pub fn threads(r: &Remote, id: u64) -> Result<Vec<Thread>> {
    // `az repos pr` has no command for comments, so this is the general one. It's only ever used to read.
    let (project, repo, pr) = (format!("project={}", r.project), format!("repositoryId={}", r.repo), format!("pullRequestId={id}"));
    let what = ["devops", "invoke", "--org", &r.org, "--area", "git", "--resource", "pullRequestThreads"];
    let how = ["--http-method", "GET", "--api-version", "7.1", "--route-parameters", &project, &repo, &pr];
    Ok(read_threads(&az(&[&what[..], &how[..]].concat())?))
}

fn read_threads(v: &Value) -> Vec<Thread> {
    let read = |t: &Value| {
        let comments: Vec<Comment> = list(&t["comments"])
            .filter(|c| c["isDeleted"] != true && c["commentType"] != "system")
            .map(|c| Comment {
                author: text(&c["author"]["displayName"]),
                when: c["publishedDate"].as_str().and_then(parse_time).unwrap_or(0),
                text: text(&c["content"]).trim().to_string(),
            })
            .filter(|c| !c.text.is_empty())
            .collect();
        if t["isDeleted"] == true || comments.is_empty() {
            return None;
        }
        let place = &t["threadContext"];
        let right = place["rightFileEnd"]["line"].as_u64().or(place["rightFileStart"]["line"].as_u64());
        let left = place["leftFileEnd"]["line"].as_u64().or(place["leftFileStart"]["line"].as_u64());
        Some(Thread {
            id: t["id"].as_u64()?,
            file: place["filePath"].as_str().map(|p| p.trim_start_matches('/').into()),
            line: right.or(left).unwrap_or(0) as usize,
            removed: right.is_none() && left.is_some(),
            // Comments from tools often have no status at all, and nobody is waiting on those.
            open: matches!(t["status"].as_str(), Some("active" | "pending")),
            comments,
        })
    };
    list(&v["value"]).filter_map(read).collect()
}

/// Git, without ever stopping to ask for a password in the middle of the screen.
pub fn quiet_git(dir: &Path, args: &[&str]) -> Result<()> {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .envs([("GIT_TERMINAL_PROMPT", "0"), ("GCM_INTERACTIVE", "never")])
        .stdin(Stdio::null())
        .output()?;
    if !out.status.success() {
        let said = String::from_utf8_lossy(&out.stderr);
        bail!("{}", said.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("git stopped without saying why").trim());
    }
    Ok(())
}

pub fn has(dir: &Path, commit: &str) -> bool {
    !commit.is_empty() && git(dir, &["cat-file", "-e", &format!("{commit}^{{commit}}")]).is_ok()
}

pub fn one_line(dir: &Path, args: &[&str]) -> Result<String> {
    Ok(String::from_utf8_lossy(&git(dir, args)?).trim().to_string())
}

/// Gets the commits if they aren't here yet. Returns where the branch began, and its latest commit.
pub fn commits(dir: &Path, pr: &Pr) -> Result<(String, String)> {
    let (source, target) = (format!("refs/heads/{}", pr.source), format!("refs/heads/{}", pr.target));
    if !has(dir, &pr.source_commit) || !has(dir, &pr.target_commit) {
        quiet_git(dir, &["fetch", "--quiet", "--no-tags", "origin", &source, &target]).context("couldn't fetch the branch")?;
    }
    let known = |commit: &str, branch: &str| {
        if has(dir, commit) { Ok(commit.to_string()) } else { one_line(dir, &["rev-parse", "--verify", &format!("origin/{branch}")]) }
    };
    let (head, target) = (known(&pr.source_commit, &pr.source)?, known(&pr.target_commit, &pr.target)?);
    Ok((one_line(dir, &["merge-base", &target, &head])?, head))
}

/// Shows the files a pull request changes, in plain text and then again with colours. With `since`,
/// only what's new after that commit.
pub fn files(dir: &Path, pr: &Pr, since: Option<&str>, mut show: impl FnMut(Vec<FileDiff>)) -> Result<()> {
    let (mut from, head) = commits(dir, pr)?;
    let mut files = diff::between(dir, &from, &head)?;
    if let Some(since) = since.filter(|s| has(dir, s)) {
        // Merging the main branch in brings other people's changes, which aren't part of this.
        let mut new = diff::between(dir, since, &head)?;
        new.retain(|f| files.iter().any(|a| a.path == f.path));
        (from, files) = (since.into(), new);
    }
    show(files.clone());
    diff::colour_between(dir, &from, &head, &mut files);
    show(files);
    Ok(())
}

/// Checks the pull request out in a worktree of its own, or brings the one it has up to date.
pub fn check_out(root: &Path, pr: &Pr) -> Result<PathBuf> {
    let (_, head) = commits(root, pr)?;
    let dir = root.join(format!(".claude/worktrees/pr-{}", pr.id));
    if !dir.is_dir() {
        quiet_git(root, &["worktree", "add", "--quiet", "--detach", &dir.to_string_lossy(), &head])?;
    } else if one_line(&dir, &["rev-parse", "HEAD"])? != head && git(&dir, &["status", "--porcelain"])?.is_empty() {
        quiet_git(&dir, &["checkout", "--quiet", "--detach", &head])?;
    }
    Ok(dir)
}

pub fn is_at(dir: &Path, commit: &str) -> bool {
    one_line(dir, &["rev-parse", "HEAD"]).is_ok_and(|h| h == commit)
}

/// Casts your vote. This is the only thing here that writes to Azure DevOps.
pub fn vote(r: &Remote, id: u64, vote: Vote) -> Result<()> {
    az(&["repos", "pr", "set-vote", "--org", &r.org, "--id", &id.to_string(), "--vote", vote.argument()]).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn says_only_what_azure_said() {
        assert_eq!(without_json(r#"Forbidden({"$id": "1", "message": "You can't (yet)."})"#), "You can't (yet).");
        assert_eq!(without_json("Not (json)"), "Not (json)");
    }

    #[test]
    fn reads_azure_addresses() {
        let want = Some(Remote { org: "https://dev.azure.com/acme".into(), project: "My Books".into(), repo: "Paperback".into() });
        assert_eq!(Remote::parse("https://acme@dev.azure.com/acme/My%20Books/_git/Paperback"), want);
        assert_eq!(Remote::parse("https://dev.azure.com/acme/My%20Books/_git/Paperback/"), want);
        assert_eq!(Remote::parse("git@ssh.dev.azure.com:v3/acme/My%20Books/Paperback"), want);
        assert_eq!(Remote::parse("https://dev.azure.com/acme/_git/Paperback").unwrap().project, "Paperback");
        assert_eq!(Remote::parse("https://acme.visualstudio.com/DefaultCollection/P/_git/R").unwrap().org, "https://acme.visualstudio.com");
        assert_eq!(Remote::parse("https://github.com/acme/paperback.git"), None);
        assert_eq!(want.unwrap().address(4), "https://dev.azure.com/acme/My%20Books/_git/Paperback/pullrequest/4");
    }

    fn pr(id: u64, by: &str, votes: &[(&str, i64)]) -> Value {
        let reviewers: Vec<Value> = votes.iter().map(|(n, v)| json!({"id": n, "displayName": n, "uniqueName": format!("{n}@x.com"), "vote": v})).collect();
        json!({"pullRequestId": id, "title": "T", "createdBy": {"id": by, "displayName": by}, "creationDate": "2026-12-22T11:58:50.1Z",
            "sourceRefName": "refs/heads/feature/a", "targetRefName": "refs/heads/main", "reviewers": reviewers, "isDraft": false,
            "lastMergeSourceCommit": {"commitId": "abc"}})
    }

    fn groups(prs: &[Pr]) -> Vec<(u64, Group, i64)> {
        prs.iter().map(|p| (p.id, p.group, p.my_vote)).collect()
    }

    #[test]
    fn sorts_pull_requests_into_groups() {
        let reviewing = json!([pr(1, "tom", &[("sam", 10), ("me", 0)]), pr(2, "tom", &[("me", -5)])]);
        let want = [(1, Group::Review, 0), (3, Group::Yours, 0), (2, Group::Voted, -5)];
        assert_eq!(groups(&sort_out(&json!([pr(3, "me", &[("tom", 0)])]), &reviewing, "")), want);
        // With none of your own, you're found by the name az is signed in with, or by being on them all.
        for account in ["ME@x.com", ""] {
            assert_eq!(groups(&sort_out(&json!([]), &reviewing, account)), [want[0], want[2]]);
        }
        let p = &sort_out(&json!([]), &reviewing, "")[0];
        assert_eq!((p.source.as_str(), p.target.as_str(), p.source_commit.as_str()), ("feature/a", "main", "abc"));
    }

    #[test]
    fn reads_threads_and_leaves_out_noise() {
        let c = |t: &str, kind: &str| json!({"author": {"displayName": "Tom"}, "content": t, "commentType": kind, "publishedDate": "2026-12-22T11:58:50Z"});
        let v = json!({"value": [
            {"id": 1, "status": "active", "comments": [c("Why?", "text"), c("Because", "text")], "threadContext": {"filePath": "/src/a.cs", "rightFileStart": {"line": 3}, "rightFileEnd": {"line": 5}}},
            {"id": 2, "comments": [c("Tom voted 10", "system")]},
            {"id": 3, "status": "fixed", "comments": [c("Old", "text")], "threadContext": {"filePath": "/b.cs", "leftFileStart": {"line": 7}, "leftFileEnd": {"line": 7}}},
            {"id": 4, "status": "active", "isDeleted": true, "comments": [c("Gone", "text")]},
            {"id": 5, "status": "active", "comments": [c("General", "text")], "threadContext": null}
        ]});
        let t = read_threads(&v);
        let short: Vec<_> = t.iter().map(|t| (t.id, t.line, t.removed, t.open, t.comments.len())).collect();
        assert_eq!(short, [(1, 5, false, true, 2), (3, 7, true, false, 1), (5, 0, false, true, 1)]);
        assert_eq!(t[0].file.as_deref(), Some(Path::new("src/a.cs")));
        assert_eq!(t[2].file, None);
    }

    #[test]
    fn reads_checks() {
        let p = |name: &str, own: &str, status: &str| json!({"status": status, "configuration": {"isEnabled": true, "type": {"displayName": name}, "settings": {"displayName": own}}});
        let v = json!([p("Build", "PR build", "approved"), p("Minimum number of reviewers", "", "running"), p("Work item linking", "", "notApplicable")]);
        assert_eq!(read_checks(&v), [("PR build".into(), Check::Passed), ("Minimum number of reviewers".into(), Check::Running)]);
    }
}
