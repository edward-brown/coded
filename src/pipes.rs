//! Azure Pipelines, through the `az` command line and whatever it's signed in to.
//!
//! Everything here reads, except `answer`, which approves or rejects one stage. The app only calls
//! that once you've confirmed it.
use crate::prs::{Remote, az, has, list, one_line, quiet_git, text};
use crate::sessions::parse_time;
use crate::viewer::clean;
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::Path;

/// What `az` calls Azure DevOps when it asks for a token.
const AZURE_DEVOPS: &str = "499b84ac-1321-427f-aa17-267ca6975798";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Waiting,
    Running,
    Passed,
    /// Finished with warnings, or with only some of its stages.
    Partly,
    Failed,
    Cancelled,
    Skipped,
    NotStarted,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pipeline {
    pub id: u64,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub id: u64,
    pub pipeline: u64,
    pub number: String,
    pub state: State,
    pub branch: String,
    pub commit: String,
    pub by: String,
    pub started: i64,
    pub finished: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Approval {
    pub id: String,
    /// Unknown if Azure DevOps doesn't say. It refuses you anyway if it isn't.
    pub yours: Option<bool>,
    pub since: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub id: String,
    pub job: String,
    pub name: String,
    pub state: State,
    pub started: i64,
    pub finished: i64,
    pub log: Option<u64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stage {
    /// The same in every run of a pipeline, unlike its id.
    pub key: String,
    pub name: String,
    pub state: State,
    pub started: i64,
    pub finished: i64,
    pub approvals: Vec<Approval>,
    pub steps: Vec<Step>,
    pub error: String,
}

/// The build a run is made of. A deploy has the build it deploys, not its own.
#[derive(Clone, Debug, PartialEq)]
pub struct Build {
    pub number: String,
    pub branch: String,
    pub commit: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Change {
    /// Empty for a commit that didn't come from a pull request.
    pub pr: String,
    pub title: String,
    pub author: String,
}

/// How one build differs from another.
#[derive(Clone, Debug, PartialEq)]
pub struct Inside {
    pub was: Build,
    pub now: Build,
    pub added: Vec<Change>,
    /// Changes that go away, because the new build doesn't have them.
    pub lost: Vec<Change>,
    pub migrations: Vec<String>,
}

/// Lines of a step's log, without their times.
pub type Log = Vec<(Mark, String)>;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mark {
    Plain,
    Heading,
    Warning,
    Error,
}

impl Stage {
    /// Waiting on you, as far as Azure DevOps says.
    pub fn for_you(&self) -> usize {
        self.approvals.iter().filter(|a| a.yours != Some(false)).count()
    }
}

impl Remote {
    fn api(&self, path: &str) -> String {
        format!("{}/{}/_apis/{path}", self.org, self.project.replace(' ', "%20"))
    }

    pub fn run_address(&self, id: u64) -> String {
        format!("{}/{}/_build/results?buildId={id}&view=results", self.org, self.project.replace(' ', "%20"))
    }
}

pub fn get(r: &Remote, path: &str) -> Result<Value> {
    // Without the header, logs come back as plain text, which az can't pass on.
    az(&["rest", "--method", "get", "--url", &r.api(path), "--resource", AZURE_DEVOPS, "--headers", "Accept=application/json"])
}

fn time(v: &Value) -> i64 {
    v.as_str().and_then(parse_time).unwrap_or(0)
}

pub fn pipelines(r: &Remote) -> Result<Vec<Pipeline>> {
    let v = az(&["pipelines", "list", "--org", &r.org, "--project", &r.project, "--repository", &r.repo, "--repository-type", "tfsgit"])?;
    let mut all: Vec<Pipeline> = list(&v).filter_map(|p| Some(Pipeline { id: p["id"].as_u64()?, name: clean(&text(&p["name"])) })).collect();
    all.sort_by_key(|p| p.name.to_lowercase());
    Ok(all)
}

/// Runs of one pipeline, or of them all, newest first.
pub fn runs(r: &Remote, pipeline: Option<u64>) -> Result<Vec<Run>> {
    let id = pipeline.map(|p| p.to_string());
    let mut args = vec!["pipelines", "runs", "list", "--org", &r.org, "--project", &r.project, "--query-order", "QueueTimeDesc", "--top"];
    match &id {
        Some(id) => args.extend(["30", "--pipeline-ids", id]),
        None => args.push("100"),
    }
    let mut runs: Vec<Run> = list(&az(&args)?).filter_map(read_run).collect();
    runs.sort_by_key(|r| std::cmp::Reverse(r.id));
    Ok(runs)
}

fn read_run(v: &Value) -> Option<Run> {
    let state = match (v["status"].as_str()?, v["result"].as_str().unwrap_or("")) {
        ("completed", "succeeded") => State::Passed,
        ("completed", "partiallySucceeded") => State::Partly,
        ("completed", "canceled") => State::Cancelled,
        ("completed", _) => State::Failed,
        ("notStarted" | "postponed", _) => State::NotStarted,
        _ => State::Running,
    };
    let queued = time(&v["queueTime"]);
    Some(Run {
        id: v["id"].as_u64()?,
        pipeline: v["definition"]["id"].as_u64()?,
        number: clean(&text(&v["buildNumber"])),
        state,
        branch: branch(&v["sourceBranch"]),
        commit: text(&v["sourceVersion"]),
        by: clean(&text(&v["requestedFor"]["displayName"])),
        started: Some(time(&v["startTime"])).filter(|t| *t > 0).unwrap_or(queued),
        finished: time(&v["finishTime"]),
    })
}

fn branch(v: &Value) -> String {
    clean(text(v).trim_start_matches("refs/heads/"))
}

/// The stages of a run, and who they're waiting for.
pub fn stages(r: &Remote, run: u64) -> Result<Vec<Stage>> {
    let mut stages = read_stages(&get(r, &format!("build/builds/{run}/timeline?api-version=7.1"))?);
    let ids: Vec<&str> = stages.iter().flat_map(|s| &s.approvals).map(|a| a.id.as_str()).collect();
    if !ids.is_empty() {
        let v = get(r, &format!("pipelines/approvals?approvalIds={}&$expand=permissions&api-version=7.1", ids.join(",")))?;
        add_approvals(&mut stages, &v);
    }
    Ok(stages)
}

fn read_stages(v: &Value) -> Vec<Stage> {
    // A re-run stage has a record for each attempt, and the latest is the one still in the timeline.
    let records: Vec<&Value> = list(&v["records"]).collect();
    let under = |parent: &Value, kind: &str| -> Vec<&Value> {
        let mut found: Vec<&Value> = records.iter().filter(|c| c["type"] == kind && c["parentId"] == parent["id"]).copied().collect();
        found.sort_by_key(|c| c["order"].as_i64().unwrap_or(0));
        found
    };
    let mut tops: Vec<&Value> = records.iter().filter(|c| c["type"] == "Stage").copied().collect();
    tops.sort_by_key(|c| c["order"].as_i64().unwrap_or(0));
    let read = |s: &Value| {
        let jobs: Vec<&Value> = under(s, "Phase").into_iter().flat_map(|p| under(p, "Job")).collect();
        let step = |job: &Value, t: &Value| Step {
            id: text(&t["id"]),
            job: clean(&text(&job["name"])),
            name: clean(&text(&t["name"])),
            state: state(t),
            started: time(&t["startTime"]),
            finished: time(&t["finishTime"]),
            log: t["log"]["id"].as_u64(),
        };
        let steps: Vec<Step> = jobs.iter().flat_map(|j| under(j, "Task").into_iter().map(|t| step(j, t))).collect();
        let checks = under(s, "Checkpoint");
        let approvals = checks.iter().flat_map(|c| under(c, "Checkpoint.Approval")).filter(|a| a["state"] != "completed");
        let approvals: Vec<Approval> = approvals.map(|a| Approval { id: text(&a["id"]), yours: None, since: time(&a["startTime"]) }).collect();
        // The step's own error says more than the job's, which only says that a step failed.
        let failed = records.iter().filter(|t| t["type"] == "Task" && steps.iter().any(|s| t["id"] == s.id.as_str()));
        let errors = failed.flat_map(|t| list(&t["issues"])).chain(jobs.iter().flat_map(|j| list(&j["issues"])));
        let error = errors.filter(|i| i["type"] == "error").map(|i| text(&i["message"])).next().unwrap_or_default();
        let held = checks.iter().any(|c| c["state"] != "completed");
        Stage {
            key: text(&s["identifier"]),
            name: clean(&text(&s["name"])),
            state: if held && s["state"] != "completed" { State::Waiting } else { state(s) },
            started: time(&s["startTime"]),
            finished: time(&s["finishTime"]),
            approvals,
            steps,
            error: clean(error.lines().next().unwrap_or("")),
        }
    };
    // A pipeline without stages still has one, called __default.
    let mut stages: Vec<Stage> = tops.into_iter().map(read).collect();
    stages.iter_mut().filter(|s| s.name == "__default").for_each(|s| s.name = "Everything".into());
    stages
}

fn state(v: &Value) -> State {
    match (v["state"].as_str().unwrap_or(""), v["result"].as_str().unwrap_or("")) {
        ("completed", "succeeded") => State::Passed,
        ("completed", "succeededWithIssues") => State::Partly,
        ("completed", "canceled" | "abandoned") => State::Cancelled,
        ("completed", "skipped") => State::Skipped,
        ("completed", _) => State::Failed,
        ("inProgress", _) => State::Running,
        _ => State::NotStarted,
    }
}

fn add_approvals(stages: &mut [Stage], v: &Value) {
    for s in stages {
        s.approvals.retain_mut(|a| {
            let Some(found) = list(&v["value"]).find(|f| f["id"] == a.id.as_str()) else { return true };
            // Several permissions come as one string, such as "view, update".
            a.yours = found["permissions"].as_str().map(|p| p.split(',').any(|p| p.trim().eq_ignore_ascii_case("update")));
            a.since = Some(time(&found["createdOn"])).filter(|t| *t > 0).unwrap_or(a.since);
            matches!(found["status"].as_str(), Some("pending" | "uninitiated") | None)
        });
    }
}

/// Which build a run is made of.
pub fn build(r: &Remote, run: &Run) -> Result<Build> {
    let own = Build { number: run.number.clone(), branch: run.branch.clone(), commit: run.commit.clone() };
    let v = get(r, &format!("pipelines/{}/runs/{}?api-version=7.1", run.pipeline, run.id))?;
    let from = v["resources"]["pipelines"].as_object().into_iter().flatten().find_map(|(_, p)| p["pipeline"]["id"].as_u64());
    let Some(id) = from else { return Ok(own) };
    let v = az(&["pipelines", "runs", "show", "--org", &r.org, "--project", &r.project, "--id", &id.to_string()])?;
    let b = read_run(&v).context("the build it deploys couldn't be read")?;
    Ok(Build { number: b.number, branch: b.branch, commit: b.commit })
}

/// Compares two builds with git, fetching their branches if their commits aren't here.
pub fn inside(dir: &Path, was: &Build, now: &Build) -> Result<Inside> {
    for b in [was, now] {
        if !has(dir, &b.commit) {
            quiet_git(dir, &["fetch", "--quiet", "--no-tags", "origin", &format!("refs/heads/{}", b.branch)])
                .with_context(|| format!("couldn't fetch {}", b.branch))?;
        }
        if !has(dir, &b.commit) {
            bail!("the commit that {} was built from isn't on {} any more", b.number, b.branch);
        }
    }
    let changes = |from: &Build, to: &Build| -> Result<Vec<Change>> {
        let range = format!("{}..{}", from.commit, to.commit);
        Ok(one_line(dir, &["log", "--first-parent", "--format=%an%x09%s", &range])?.lines().map(read_change).collect())
    };
    let files = one_line(dir, &["diff", "--name-only", "--diff-filter=A", "--no-renames", &was.commit, &now.commit])?;
    Ok(Inside { was: was.clone(), now: now.clone(), added: changes(was, now)?, lost: changes(now, was)?, migrations: migrations(&files) })
}

fn read_change(line: &str) -> Change {
    let (author, subject) = line.split_once('\t').unwrap_or(("", line));
    let merged = subject.strip_prefix("Merged PR ").and_then(|s| s.split_once(": "));
    let (pr, title) = merged.unwrap_or(("", subject));
    Change { pr: pr.into(), title: clean(title), author: clean(author) }
}

/// New Entity Framework migrations, without the files it makes beside each one.
fn migrations(files: &str) -> Vec<String> {
    let name = |f: &str| {
        let f = Path::new(f);
        let folder = f.parent()?.file_name()?;
        let name = f.file_name()?.to_str()?.strip_suffix(".cs")?;
        let real = folder == "Migrations" && !name.ends_with(".Designer") && !name.ends_with("ModelSnapshot");
        // They start with the time they were made.
        real.then(|| name.split_once('_').filter(|(n, _)| n.bytes().all(|b| b.is_ascii_digit())).map_or(name, |(_, n)| n).to_string())
    };
    files.lines().filter_map(name).collect()
}

pub fn log(r: &Remote, run: u64, log: u64) -> Result<Log> {
    let v = get(r, &format!("build/builds/{run}/logs/{log}?api-version=7.1"))?;
    Ok(list(&v["value"]).filter_map(Value::as_str).map(read_line).collect())
}

fn read_line(line: &str) -> (Mark, String) {
    // Every line starts with the time, to a ten-millionth of a second.
    let line = line.trim_start_matches('\u{feff}');
    let timed = |(t, _): &(&str, &str)| t.len() > 19 && t.ends_with('Z') && parse_time(t).is_some();
    let line = line.split_once(' ').filter(timed).map_or(line, |(_, l)| l);
    let line = without_colours(line);
    let marks = [("##[error]", Mark::Error), ("##[warning]", Mark::Warning), ("##[section]", Mark::Heading), ("##[group]", Mark::Heading), ("##[command]", Mark::Heading), ("##[debug]", Mark::Plain), ("##[endgroup]", Mark::Plain)];
    let found = marks.iter().find_map(|(m, k)| Some((*k, line.strip_prefix(m)?)));
    let (mark, line) = found.unwrap_or((Mark::Plain, &line));
    (mark, clean(line))
}

fn without_colours(line: &str) -> String {
    let mut out = String::new();
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            out.push(c);
        } else if chars.next_if_eq(&'[').is_some() {
            // Up to the letter that ends it.
            while chars.next().is_some_and(|c| !c.is_ascii_alphabetic()) {}
        }
    }
    out
}

/// Approves or rejects one stage. The only thing here that changes anything in Azure DevOps.
pub fn answer(r: &Remote, approval: &str, approve: bool, comment: &str) -> Result<()> {
    let status = if approve { "approved" } else { "rejected" };
    let body = json!([{ "approvalId": approval, "comment": comment, "status": status }]).to_string();
    let url = r.api("pipelines/approvals?api-version=7.1");
    let v = az(&["rest", "--method", "patch", "--url", &url, "--resource", AZURE_DEVOPS, "--body", &body])?;
    // It can still be pending afterwards, if it needs more people than you.
    match list(&v["value"]).find(|a| a["id"] == approval).and_then(|a| a["status"].as_str()) {
        Some(s) if s == status || s == "pending" => Ok(()),
        Some(s) => bail!("Azure DevOps says it's {s}"),
        None => bail!("Azure DevOps didn't say whether it went through. Check on the web"),
    }
}

/// The last earlier run that put a build on this stage's environment.
pub fn last_on<'a>(key: &str, earlier: &'a [Run], stages: &HashMap<u64, Vec<Stage>>) -> Option<&'a Run> {
    let passed = |s: &Stage| s.key == key && matches!(s.state, State::Passed | State::Partly);
    earlier.iter().find(|r| stages.get(&r.id).is_some_and(|all| all.iter().any(passed)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(id: &str, parent: &str, kind: &str, name: &str, order: i64, state: &str, result: &str) -> Value {
        let result = if result.is_empty() { Value::Null } else { result.into() };
        json!({"id": id, "parentId": parent, "type": kind, "name": name, "identifier": name, "order": order, "state": state, "result": result, "issues": []})
    }

    #[test]
    fn reads_stages_steps_and_approvals() {
        let mut failed = record("t2", "j", "Task", "Update the database", 2, "completed", "failed");
        failed["issues"] = json!([{"type": "warning", "message": "slow"}, {"type": "error", "message": "Timed out\nmore"}]);
        failed["log"] = json!({"id": 7});
        let v = json!({"records": [
            record("s2", "", "Stage", "Live", 2, "pending", ""),
            record("c", "s2", "Checkpoint", "Checkpoint", 1, "inProgress", ""),
            record("a1", "c", "Checkpoint.Approval", "Checkpoint.Approval", 1, "inProgress", ""),
            record("a2", "c", "Checkpoint.Approval", "Checkpoint.Approval", 2, "completed", "succeeded"),
            record("s1", "", "Stage", "Test", 1, "completed", "failed"),
            record("p", "s1", "Phase", "Deploy", 1, "completed", "failed"),
            record("j", "p", "Job", "Deploy", 1, "completed", "failed"),
            failed,
            record("t1", "j", "Task", "Download", 1, "completed", "succeeded"),
            record("s3", "", "Stage", "__default", 3, "pending", "")
        ]});
        let mut s = read_stages(&v);
        let short: Vec<_> = s.iter().map(|s| (s.name.as_str(), s.state, s.approvals.len())).collect();
        assert_eq!(short, [("Test", State::Failed, 0), ("Live", State::Waiting, 1), ("Everything", State::NotStarted, 0)]);
        assert_eq!(s[0].error, "Timed out");
        assert_eq!(s[0].steps.iter().map(|s| (s.name.as_str(), s.log)).collect::<Vec<_>>(), [("Download", None), ("Update the database", Some(7))]);
        for (permissions, yours) in [("view, update", 1), ("view", 0)] {
            add_approvals(&mut s, &json!({"value": [{"id": "a1", "status": "pending", "permissions": permissions, "createdOn": "2026-12-22T11:58:50Z"}]}));
            assert_eq!((s[1].for_you(), s[1].approvals[0].since > 0), (yours, true));
        }
        add_approvals(&mut s, &json!({"value": [{"id": "a1", "status": "approved"}]}));
        assert!(s[1].approvals.is_empty());
    }

    #[test]
    fn finds_what_is_on_an_environment() {
        let run = |id| Run { id, pipeline: 1, number: id.to_string(), state: State::Partly, branch: "main".into(), commit: String::new(), by: String::new(), started: 0, finished: 0 };
        let stage = |state| vec![Stage { key: "live".into(), name: "Live".into(), state, started: 0, finished: 0, approvals: vec![], steps: vec![], error: String::new() }];
        let stages = HashMap::from([(3, stage(State::Failed)), (2, stage(State::Passed)), (1, stage(State::Passed))]);
        assert_eq!(last_on("live", &[run(3), run(2), run(1)], &stages).map(|r| r.id), Some(2));
        assert_eq!(last_on("other", &[run(3), run(2)], &stages), None);
    }

    #[test]
    fn reads_log_lines() {
        assert_eq!(read_line("2026-12-22T11:58:50.1234567Z ##[error]It \u{1b}[31mbroke\u{1b}[0m"), (Mark::Error, "It broke".into()));
        assert_eq!(read_line("No time here"), (Mark::Plain, "No time here".into()));
        assert_eq!(read_line("2026-12-22T11:58:50.1234567Z ##[section]Starting: Build"), (Mark::Heading, "Starting: Build".into()));
    }

    #[test]
    fn reads_changes_and_migrations() {
        assert_eq!(read_change("Priya Shah\tMerged PR 412: 214: Gift cards"), Change { pr: "412".into(), title: "214: Gift cards".into(), author: "Priya Shah".into() });
        assert_eq!(read_change("Tom Reed\tFix typo").pr, "");
        let files = "a/Migrations/20261201_AddGiftCards.cs\na/Migrations/20261201_AddGiftCards.Designer.cs\na/Migrations/ShopModelSnapshot.cs\nsrc/Gift.cs";
        assert_eq!(migrations(files), ["AddGiftCards"]);
    }
}
