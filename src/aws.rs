//! AWS, through its `aws` command line and whichever profile you picked.
//!
//! Everything here reads. `READS` is the whole of what coded ever asks AWS to do, besides signing in, which
//! happens in your browser. coded never sees or keeps a key.
use crate::envs::{Kind, State, Thing};
use crate::prs::{list, text};
use crate::sessions::parse_time;
use crate::viewer::clean;
use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

/// Stopping a query is only ever one of ours that you've stopped waiting for.
const READS: [(&str, &str); 14] = [
    ("elasticbeanstalk", "describe-environments"),
    ("elasticbeanstalk", "describe-environment-health"),
    ("elasticbeanstalk", "describe-events"),
    ("ecs", "list-clusters"),
    ("ecs", "list-services"),
    ("ecs", "describe-services"),
    ("lambda", "list-functions"),
    ("rds", "describe-db-clusters"),
    ("rds", "describe-db-instances"),
    ("cloudwatch", "get-metric-data"),
    ("logs", "describe-log-groups"),
    ("logs", "start-query"),
    ("logs", "get-query-results"),
    ("logs", "stop-query"),
];

/// Which account, and where in it.
#[derive(Clone, Debug, PartialEq)]
pub struct Account {
    pub profile: String,
    /// Empty for the profile's own.
    pub region: String,
}

/// One you could sign in with, from `~/.aws/config`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Profile {
    pub name: String,
    pub region: String,
    /// What it signs in as, such as "ReadOnlyAccess".
    pub role: String,
    pub account: String,
    /// It signs in with your browser.
    pub sso: bool,
}

/// How a scheduled function has been doing for the last day.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Runs {
    pub ran: u64,
    pub failed: u64,
}

/// What's worth knowing about one thing once you're looking at it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Closer {
    pub said: String,
    pub causes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Happening {
    pub when: i64,
    pub thing: String,
    pub text: String,
    pub bad: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Error,
    Warn,
    Info,
    Unknown,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// In milliseconds, as several can share a second.
    pub when: i64,
    pub level: Level,
    pub text: String,
    /// The rest of it, such as where an error came from.
    pub more: Vec<String>,
}

/// What a search of the logs found, and how many bytes AWS had to read for it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Search {
    pub entries: Vec<Entry>,
    pub bytes: u64,
}

/// How often something is in one log group.
#[derive(Clone, Debug, PartialEq)]
pub struct Count {
    pub group: String,
    /// What the field that says whose it is has in it, in lower case. Empty if there isn't one.
    pub whose: String,
    pub times: u64,
    pub first: i64,
    pub last: i64,
}

/// Newest first, up to this many.
pub const MOST_LINES: usize = 200;
/// As many as one search can take.
const MOST_GROUPS: usize = 50;

fn config_file() -> Option<PathBuf> {
    let set = std::env::var_os("AWS_CONFIG_FILE").filter(|f| !f.is_empty()).map(PathBuf::from);
    set.or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".aws/config")))
}

pub fn profiles() -> Vec<Profile> {
    config_file().and_then(|f| std::fs::read_to_string(f).ok()).map(|t| read_profiles(&t)).unwrap_or_default()
}

fn read_profiles(config: &str) -> Vec<Profile> {
    let mut all: Vec<Profile> = vec![];
    let mut on = false;
    for line in config.lines() {
        let line = line.trim();
        if let Some(head) = line.strip_prefix('[').and_then(|l| l.split(']').next()) {
            let name = if head.trim() == "default" { Some("default") } else { head.trim().strip_prefix("profile ").map(str::trim) };
            on = name.is_some_and(|n| !n.starts_with('-'));
            if on {
                all.push(Profile { name: clean(name.unwrap_or_default().trim_matches('"')), ..Profile::default() });
            }
        } else if let (true, Some(p), Some((k, v))) = (on, all.last_mut(), line.split_once('=')) {
            let v = clean(v.trim());
            match k.trim() {
                "region" => p.region = v,
                "sso_role_name" => p.role = v,
                "sso_account_id" => p.account = v,
                "sso_session" | "sso_start_url" => p.sso = true,
                "role_arn" if p.role.is_empty() => p.role = v.rsplit('/').next().unwrap_or("").into(),
                _ => {}
            }
        }
    }
    all
}

/// Whether that's what AWS says when you've been signed out.
pub fn signed_out(said: &str) -> bool {
    let said = said.to_lowercase();
    ["sso session", "sso login", "aws login", "token has expired", "expiredtoken", "expired token", "is expired", "token included in the request is invalid", "unable to locate credentials", "error loading sso token", "invalidclienttokenid", "unrecognizedclient", "requestexpired"].iter().any(|w| said.contains(w))
}

impl Account {
    fn command(&self) -> Command {
        let mut c = Command::new("aws");
        c.args(["--profile", &self.profile, "--output", "json", "--cli-connect-timeout", "10", "--cli-read-timeout", "60"]);
        if !self.region.is_empty() {
            c.args(["--region", &self.region]);
        }
        c.env("AWS_PAGER", "").env("AWS_CLI_AUTO_PROMPT", "off").env("AWS_CLI_FILE_ENCODING", "UTF-8").stdin(Stdio::null());
        c
    }

    fn ask(&self, service: &str, what: &str, args: &[&str]) -> Result<Value> {
        // Whatever else changes, nothing gets past here that isn't on the list.
        if !READS.contains(&(service, what)) {
            bail!("coded doesn't do that");
        }
        let out = self.command().args([service, what]).args(args).output().map_err(|_| anyhow!("Couldn't run aws. Install version 2 of the AWS command line."))?;
        if !out.status.success() {
            bail!("{}", tidy(&String::from_utf8_lossy(&out.stderr)));
        }
        if out.stdout.iter().all(u8::is_ascii_whitespace) {
            return Ok(Value::Null);
        }
        serde_json::from_slice(&out.stdout).context("aws answered with something that isn't JSON")
    }

    /// Opens your browser and waits for you to finish there.
    pub fn sign_in(&self) -> Result<()> {
        let out = Command::new("aws").args(["sso", "login", "--profile", &self.profile]).stdin(Stdio::null()).output();
        let out = out.map_err(|_| anyhow!("Couldn't run aws. Install version 2 of the AWS command line."))?;
        if !out.status.success() {
            bail!("{}", tidy(&String::from_utf8_lossy(&out.stderr)));
        }
        Ok(())
    }

    /// Everything of the kinds that are wanted. One you aren't allowed to see doesn't hide the others.
    pub fn things(&self, kinds: &BTreeSet<Kind>) -> (Vec<Thing>, Vec<String>) {
        let found: Vec<Result<Vec<Thing>>> = std::thread::scope(|s| {
            let all: Vec<_> = kinds
                .iter()
                .map(|k| {
                    s.spawn(move || match k {
                        Kind::Beanstalk => self.beanstalks(),
                        Kind::Ecs => self.services(),
                        Kind::Lambda => self.functions(),
                        Kind::Database => self.databases(),
                    })
                })
                .collect();
            all.into_iter().map(|h| h.join().unwrap_or_else(|_| Err(anyhow!("coded couldn't read what AWS said")))).collect()
        });
        let (mut things, mut problems) = (vec![], vec![]);
        for f in found {
            match f {
                Ok(t) => things.extend(t),
                Err(e) => {
                    let e = format!("{e:#}");
                    if !problems.contains(&e) {
                        problems.push(e);
                    }
                }
            }
        }
        (things, problems)
    }

    fn beanstalks(&self) -> Result<Vec<Thing>> {
        let v = self.ask("elasticbeanstalk", "describe-environments", &["--no-include-deleted"])?;
        Ok(list(&v["Environments"]).filter(|e| e["Status"] != "Terminated").map(read_beanstalk).collect())
    }

    fn functions(&self) -> Result<Vec<Thing>> {
        let v = self.ask("lambda", "list-functions", &[])?;
        let read = |f: &Value| Thing { kind: Kind::Lambda, name: name(&f["FunctionName"]), state: State::Good, said: String::new(), label: String::new(), id: String::new(), changed: time(&f["LastModified"]) };
        Ok(list(&v["Functions"]).map(read).collect())
    }

    /// Clusters, and the ones that aren't in a cluster.
    fn databases(&self) -> Result<Vec<Thing>> {
        let clusters = self.ask("rds", "describe-db-clusters", &[])?;
        let mut all: Vec<Thing> = list(&clusters["DBClusters"]).map(|d| read_database(d, "cluster")).collect();
        let own = self.ask("rds", "describe-db-instances", &[])?;
        all.extend(list(&own["DBInstances"]).filter(|d| d["DBClusterIdentifier"].as_str().is_none_or(str::is_empty)).map(|d| read_database(d, "instance")));
        Ok(all)
    }

    fn services(&self) -> Result<Vec<Thing>> {
        let clusters = self.ask("ecs", "list-clusters", &[])?;
        let mut all = vec![];
        for c in list(&clusters["clusterArns"]).filter_map(Value::as_str) {
            let v = self.ask("ecs", "list-services", &["--cluster", c])?;
            let arns: Vec<&str> = list(&v["serviceArns"]).filter_map(Value::as_str).collect();
            for some in arns.chunks(10) {
                let v = self.ask("ecs", "describe-services", &[&["--cluster", c, "--services"], some].concat())?;
                all.extend(list(&v["services"]).filter(|s| s["status"] != "INACTIVE").map(read_service));
            }
        }
        Ok(all)
    }

    /// How each function has done in the last day.
    pub fn runs(&self, functions: &[String], now: i64) -> Result<HashMap<String, Runs>> {
        let mut all = HashMap::new();
        // Each needs two, and it takes 500 at a time.
        for some in functions.chunks(250) {
            let want = |i: usize, what: &str, f: &str| metric(&format!("{what}{i}"), "AWS/Lambda", if what == "r" { "Invocations" } else { "Errors" }, "Sum", 86400, &[("FunctionName", f)]);
            let queries: Vec<Value> = some.iter().enumerate().flat_map(|(i, f)| [want(i, "r", f), want(i, "e", f)]).collect();
            let v = self.metrics(queries, now - 86400, now)?;
            for (i, f) in some.iter().enumerate() {
                let sum = |what: &str| v.get(&format!("{what}{i}")).map_or(0.0, |all: &Vec<(i64, f64)>| all.iter().map(|p| p.1).sum()) as u64;
                all.insert(f.clone(), Runs { ran: sum("r"), failed: sum("e") });
            }
        }
        Ok(all)
    }

    /// By the id each was asked for with, oldest first.
    fn metrics(&self, queries: Vec<Value>, from: i64, to: i64) -> Result<HashMap<String, Vec<(i64, f64)>>> {
        if queries.is_empty() {
            return Ok(HashMap::new());
        }
        let v = self.ask("cloudwatch", "get-metric-data", &["--metric-data-queries", &Value::from(queries).to_string(), "--start-time", &from.to_string(), "--end-time", &to.to_string()])?;
        let read = |m: &Value| {
            let mut points: Vec<(i64, f64)> = list(&m["Timestamps"]).map(time).zip(list(&m["Values"]).filter_map(Value::as_f64)).collect();
            points.sort_by_key(|p| p.0);
            (text(&m["Id"]), points)
        };
        Ok(list(&v["MetricDataResults"]).map(read).collect())
    }

    /// A closer look at the things in one environment, in the same order, and what's happened to them lately.
    pub fn closer(&self, things: &[Thing], now: i64) -> (Vec<Closer>, Vec<Happening>, Option<String>) {
        std::thread::scope(|s| {
            let numbers = s.spawn(|| self.numbers(things, now));
            let each: Vec<_> = things
                .iter()
                .map(|t| {
                    s.spawn(move || match t.kind {
                        // Only environments with enhanced health can say more, and most of it is a bonus.
                        Kind::Beanstalk => (self.health(t).unwrap_or_default(), self.events(t)),
                        Kind::Ecs => (Closer::default(), self.service_events(t)),
                        _ => (Closer::default(), Ok(vec![])),
                    })
                })
                .collect();
            let (mut closer, mut lately, mut problem) = (vec![], vec![], None);
            for h in each {
                let (c, events) = h.join().unwrap_or_else(|_| (Closer::default(), Ok(vec![])));
                closer.push(c);
                match events {
                    Ok(e) => lately.extend(e),
                    Err(e) => problem = Some(format!("{e:#}")),
                }
            }
            match numbers.join().unwrap_or_else(|_| Ok(vec![])) {
                Ok(n) => n.into_iter().for_each(|(i, said)| closer[i].said = said),
                Err(e) => problem = Some(format!("{e:#}")),
            }
            lately.sort_by_key(|h| std::cmp::Reverse(h.when));
            (closer, lately, problem)
        })
    }

    fn health(&self, t: &Thing) -> Result<Closer> {
        let v = self.ask("elasticbeanstalk", "describe-environment-health", &["--environment-name", &t.name, "--attribute-names", "Causes", "ApplicationMetrics", "InstancesHealth"])?;
        Ok(read_health(&v))
    }

    fn events(&self, t: &Thing) -> Result<Vec<Happening>> {
        let v = self.ask("elasticbeanstalk", "describe-events", &["--environment-name", &t.name, "--severity", "INFO", "--max-items", "8"])?;
        let read = |e: &Value| Happening {
            when: time(&e["EventDate"]),
            thing: t.name.clone(),
            text: name(&e["Message"]),
            bad: matches!(e["Severity"].as_str(), Some("WARN" | "ERROR" | "FATAL")),
        };
        Ok(list(&v["Events"]).map(read).collect())
    }

    fn service_events(&self, t: &Thing) -> Result<Vec<Happening>> {
        let v = self.ask("ecs", "describe-services", &["--cluster", &t.id, "--services", &t.name])?;
        let read = |e: &Value| {
            let text = name(&e["message"]);
            Happening { when: time(&e["createdAt"]), thing: t.name.clone(), bad: text.contains("unhealthy") || text.contains("unable to"), text }
        };
        Ok(list(&v["services"][0]["events"]).take(8).map(read).collect())
    }

    /// How busy each database is, and when each function last ran.
    fn numbers(&self, things: &[Thing], now: i64) -> Result<Vec<(usize, String)>> {
        let mut queries = vec![];
        for (i, t) in things.iter().enumerate() {
            match t.kind {
                Kind::Lambda => {
                    let of = |id: &str, what: &str, stat: &str| metric(&format!("{id}{i}"), "AWS/Lambda", what, stat, 300, &[("FunctionName", &t.name)]);
                    queries.extend([of("r", "Invocations", "Sum"), of("e", "Errors", "Sum"), of("d", "Duration", "Maximum")]);
                }
                Kind::Database => {
                    let by = if t.id == "cluster" { "DBClusterIdentifier" } else { "DBInstanceIdentifier" };
                    let of = |id: &str, what: &str| metric(&format!("{id}{i}"), "AWS/RDS", what, "Average", 300, &[(by, &t.name)]);
                    queries.extend([of("c", "CPUUtilization"), of("n", "DatabaseConnections")]);
                }
                _ => {}
            }
        }
        let v = self.metrics(queries, now - 86400, now)?;
        let last = |id: String| v.get(&id).and_then(|p| p.last()).copied();
        let mut out = vec![];
        for (i, t) in things.iter().enumerate() {
            let said = match t.kind {
                Kind::Database => {
                    let cpu = last(format!("c{i}")).map(|(_, v)| format!("{v:.0}% busy"));
                    let used = last(format!("n{i}")).map(|(_, v)| format!("{v:.0} connection{}", if v.round() == 1.0 { "" } else { "s" }));
                    [cpu, used].into_iter().flatten().collect::<Vec<_>>().join(", ")
                }
                Kind::Lambda => {
                    let sum = |id: &str| v.get(&format!("{id}{i}")).map_or(0.0, |p| p.iter().map(|p| p.1).sum::<f64>());
                    let runs = Runs { ran: sum("r") as u64, failed: sum("e") as u64 };
                    let ran = v.get(&format!("r{i}")).and_then(|p| p.iter().rev().find(|p| p.1 > 0.0)).map(|p| p.0);
                    let took = last(format!("d{i}")).map_or(String::new(), |(_, ms)| format!(", took {}", took(ms)));
                    match ran {
                        Some(at) if runs.ran == 1 => format!("{} {}{took}", if runs.failed > 0 { "failed" } else { "ran" }, crate::ui::ago(at)),
                        Some(at) => format!("{}, last {}{took}", runs.said(), crate::ui::ago(at)),
                        None => runs.said(),
                    }
                }
                _ => continue,
            };
            out.push((i, said));
        }
        Ok(out)
    }

    /// Log groups whose names start with this.
    pub fn log_groups(&self, start: &str) -> Result<Vec<String>> {
        let v = self.ask("logs", "describe-log-groups", &["--log-group-name-prefix", start, "--max-items", "20"])?;
        Ok(list(&v["logGroups"]).map(|g| text(&g["logGroupName"])).collect())
    }

    /// The newest lines, oldest of them first.
    pub fn logs(&self, groups: &[String], only: &[(String, String)], errors: bool, words: &str, from: i64, to: i64) -> Result<Search> {
        let (rows, bytes) = self.query(groups, &log_query(only, errors, words), from, to)?;
        let mut entries: Vec<Entry> = rows.iter().map(|r| read_entry(stamp(&r["@timestamp"]), r["@message"].as_str().unwrap_or(""))).collect();
        entries.sort_by_key(|e| e.when);
        Ok(Search { entries, bytes })
    }

    /// Which of these log groups have something in them, most first. If they're shared, `by` is the field that says whose it is.
    pub fn count(&self, groups: &[String], only: &[(String, String)], by: Option<&str>, words: &str, from: i64, to: i64) -> Result<(Vec<Count>, u64)> {
        let query = count_query(only, by, words);
        let (mut all, mut read) = (vec![], 0);
        for some in groups.chunks(MOST_GROUPS) {
            let (rows, bytes) = self.query(some, &query, from, to)?;
            read += bytes;
            all.extend(rows.iter().map(|r| Count {
                // It comes with the account's number in front.
                group: r["@log"].as_str().unwrap_or("").split_once(':').map_or("", |g| g.1).into(),
                whose: by.and_then(|f| r[f].as_str()).unwrap_or("").to_lowercase(),
                times: r["times"].as_str().and_then(|n| n.parse::<f64>().ok()).unwrap_or(0.0) as u64,
                first: stamp(&r["first"]) / 1000,
                last: stamp(&r["last"]) / 1000,
            }));
        }
        all.sort_by_key(|c| std::cmp::Reverse(c.times));
        Ok((all, read))
    }

    /// Runs a search, which AWS does in the background, and waits for it.
    fn query(&self, groups: &[String], query: &str, from: i64, to: i64) -> Result<(Vec<Value>, u64)> {
        let mut args = vec!["--log-group-names"];
        args.extend(groups.iter().map(String::as_str));
        let (from, to) = (from.to_string(), to.to_string());
        args.extend(["--start-time", &from, "--end-time", &to, "--query-string", query]);
        let id = text(&self.ask("logs", "start-query", &args)?["queryId"]);
        // It's nearly always a few seconds.
        for wait in [400; 5].into_iter().chain([1500; 55]) {
            std::thread::sleep(Duration::from_millis(wait));
            let v = self.ask("logs", "get-query-results", &["--query-id", &id])?;
            match v["status"].as_str() {
                Some("Complete") => return Ok((list(&v["results"]).map(read_row).collect(), v["statistics"]["bytesScanned"].as_f64().unwrap_or(0.0) as u64)),
                Some("Scheduled" | "Running" | "Unknown") | None => {}
                Some(s) => bail!("AWS stopped looking: {}", s.to_lowercase()),
            }
        }
        let _ = self.ask("logs", "stop-query", &["--query-id", &id]);
        bail!("that took over a minute, so coded stopped it. Try a shorter time")
    }

    pub fn address(&self, region: &str, t: &Thing) -> String {
        let r = if region.is_empty() { "us-east-1" } else { region };
        let at = |rest: String| format!("https://{r}.console.aws.amazon.com/{rest}");
        match t.kind {
            Kind::Beanstalk => at(format!("elasticbeanstalk/home?region={r}#/environment/dashboard?environmentId={}", t.id)),
            Kind::Ecs => at(format!("ecs/v2/clusters/{}/services/{}/health?region={r}", t.id, t.name)),
            Kind::Lambda => at(format!("lambda/home?region={r}#/functions/{}", t.name)),
            Kind::Database => at(format!("rds/home?region={r}#database:id={};is-cluster={}", t.name, t.id == "cluster")),
        }
    }
}

impl Runs {
    pub fn said(self) -> String {
        match (self.ran, self.failed) {
            (0, _) => "hasn't run in the last day".into(),
            (1, 0) => "ran once in the last day".into(),
            (1, _) => "ran once in the last day, and failed".into(),
            (n, 0) => format!("ran {n} times in the last day"),
            (n, f) => format!("failed {f} of {n} times in the last day"),
        }
    }

    pub fn state(self) -> State {
        match (self.ran, self.failed) {
            (_, 0) => State::Good,
            (r, f) if f >= r => State::Bad,
            _ => State::Warn,
        }
    }
}

fn metric(id: &str, space: &str, name: &str, stat: &str, period: u32, by: &[(&str, &str)]) -> Value {
    let by: Vec<Value> = by.iter().map(|(n, v)| json!({"Name": n, "Value": v})).collect();
    json!({"Id": id, "MetricStat": {"Metric": {"Namespace": space, "MetricName": name, "Dimensions": by}, "Period": period, "Stat": stat}})
}

/// Seconds, from a date with or without its offset, or a number.
fn time(v: &Value) -> i64 {
    if let Some(n) = v.as_f64() {
        return n as i64;
    }
    let Some(s) = v.as_str() else { return 0 };
    let Some(t) = parse_time(s) else { return 0 };
    // "+01:00" or "+0000" at the end.
    let end = s.get(19..).unwrap_or("");
    let Some(at) = end.find(['+', '-']) else { return t };
    let digits: String = end[at + 1..].chars().filter(char::is_ascii_digit).collect();
    let (h, m) = (digits.get(..2).and_then(|d| d.parse::<i64>().ok()).unwrap_or(0), digits.get(2..4).and_then(|d| d.parse::<i64>().ok()).unwrap_or(0));
    let by = h * 3600 + m * 60;
    if end[at..].starts_with('+') { t - by } else { t + by }
}

/// Milliseconds, from the ways a log search says when something was.
fn stamp(v: &Value) -> i64 {
    let s = v.as_str().unwrap_or("");
    if let Ok(n) = s.parse::<f64>() {
        return n as i64;
    }
    let ms = s.get(20..23).and_then(|m| m.parse::<i64>().ok()).unwrap_or(0);
    parse_time(s).unwrap_or(0) * 1000 + ms
}

fn name(v: &Value) -> String {
    clean(v.as_str().unwrap_or(""))
}

fn took(ms: f64) -> String {
    match ms / 1000.0 {
        s if s < 1.0 => format!("{ms:.0} ms"),
        s if s < 60.0 => format!("{s:.0}s"),
        s => format!("{}m {}s", s as u64 / 60, s as u64 % 60),
    }
}

/// The part of an error that helps.
fn tidy(said: &str) -> String {
    let said = clean(&said.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" "));
    if let Some((_, what)) = said.split_once("is not authorized to perform: ") {
        return format!("Your profile isn't allowed {}", what.split_whitespace().next().unwrap_or("that"));
    }
    if said.contains("Could not connect to the endpoint") || said.contains("Connect timeout") {
        return "Couldn't reach AWS. Check your connection, and the region in settings".into();
    }
    if said.contains("You must specify a region") {
        return "Your profile has no region. Set one in settings".into();
    }
    // "An error occurred (ThrottlingException) when calling the ListFunctions operation: Rate exceeded"
    let short = said.split_once(" operation: ").or_else(|| said.split_once("operation (reached max retries: 4): ")).map_or(said.as_str(), |(_, w)| w);
    let short = short.trim_start_matches("aws: ").trim_start_matches("[ERROR]: ").trim_start_matches("An error occurred: ");
    if short.is_empty() { "aws stopped without saying why".into() } else { short.trim_end_matches('.').chars().take(300).collect() }
}

fn read_beanstalk(e: &Value) -> Thing {
    let status = e["Status"].as_str().unwrap_or("");
    let health = e["HealthStatus"].as_str().unwrap_or("").to_lowercase();
    let (state, said) = match (e["Health"].as_str(), status) {
        (Some("Red"), _) => (State::Bad, if health.is_empty() { "not healthy".into() } else { health }),
        (_, "Updating" | "Launching" | "Aborting") => (State::Busy, status.to_lowercase()),
        (_, "Terminating") => (State::Unknown, "being taken down".into()),
        (Some("Yellow"), _) => (State::Warn, if health.is_empty() { "warning".into() } else { health }),
        (Some("Green"), _) => (State::Good, "healthy".into()),
        _ if health == "suspended" => (State::Unknown, "suspended, so its health isn't known".into()),
        _ => (State::Unknown, "AWS doesn't know how it is yet".into()),
    };
    Thing { kind: Kind::Beanstalk, name: name(&e["EnvironmentName"]), state, said, label: name(&e["VersionLabel"]), id: text(&e["EnvironmentId"]), changed: time(&e["DateUpdated"]) }
}

fn read_database(d: &Value, what: &str) -> Thing {
    let status = d[if what == "cluster" { "Status" } else { "DBInstanceStatus" }].as_str().unwrap_or("");
    let state = match status {
        "available" => State::Good,
        "stopped" | "" => State::Unknown,
        s if s.contains("fail") || s.starts_with("inaccessible") || s.starts_with("incompatible") || s == "storage-full" || s == "restore-error" => State::Bad,
        _ => State::Busy,
    };
    let id = &d[if what == "cluster" { "DBClusterIdentifier" } else { "DBInstanceIdentifier" }];
    let engine = format!("{} {}", d["Engine"].as_str().unwrap_or(""), d["EngineVersion"].as_str().unwrap_or(""));
    Thing { kind: Kind::Database, name: name(id), state, said: clean(&status.replace('-', " ")), label: clean(engine.trim()), id: what.into(), changed: 0 }
}

fn read_service(s: &Value) -> Thing {
    let n = |k: &str| s[k].as_u64().unwrap_or(0);
    let (want, have) = (n("desiredCount"), n("runningCount"));
    let going = list(&s["deployments"]).any(|d| d["rolloutState"] == "IN_PROGRESS");
    let state = match (want, have) {
        (0, _) => State::Unknown,
        (_, 0) => State::Bad,
        _ if going => State::Busy,
        (w, h) if h < w => State::Warn,
        _ => State::Good,
    };
    let said = if want == 0 { "turned off".into() } else { format!("{have} of {want} running{}", if going { ", being deployed" } else { "" }) };
    let end = |v: &Value| v.as_str().unwrap_or("").rsplit('/').next().unwrap_or("").to_string();
    let changed = list(&s["deployments"]).map(|d| time(&d["createdAt"])).max().unwrap_or(0);
    Thing { kind: Kind::Ecs, name: name(&s["serviceName"]), state, said, label: end(&s["taskDefinition"]), id: end(&s["clusterArn"]), changed }
}

fn read_health(v: &Value) -> Closer {
    let n = |k: &str| v["InstancesHealth"][k].as_u64().unwrap_or(0);
    let all: u64 = ["NoData", "Unknown", "Pending", "Ok", "Info", "Warning", "Degraded", "Severe"].iter().map(|k| n(k)).sum();
    let bad = n("Degraded") + n("Severe") + n("NoData");
    let s = if all == 1 { "" } else { "s" };
    let mut said = match all {
        0 => vec![],
        1 if bad > 0 => vec!["its only instance isn't healthy".into()],
        _ if bad > 0 => vec![format!("{bad} of {all} instance{s} not healthy")],
        _ => vec![format!("{all} instance{s}")],
    };
    let m = &v["ApplicationMetrics"];
    if let Some(s) = m["Latency"]["P50"].as_f64() {
        said.push(format!("answering in {}", took(s * 1000.0)));
    }
    let (count, secs) = (m["RequestCount"].as_f64().unwrap_or(0.0), m["Duration"].as_f64().unwrap_or(0.0));
    if count > 0.0 && secs > 0.0 {
        said.push(format!("{:.0} requests a minute", count * 60.0 / secs));
    }
    let failed = m["StatusCodes"]["Status5xx"].as_u64().unwrap_or(0);
    if failed > 0 {
        said.push(format!("{failed} just failed"));
    }
    Closer { said: said.join(", "), causes: list(&v["Causes"]).map(name).collect() }
}

/// A row comes as a list of fields.
fn read_row(row: &Value) -> Value {
    let fields = list(row).filter_map(|f| Some((f["field"].as_str()?.to_string(), f["value"].clone())));
    Value::Object(fields.collect())
}

/// For between the slashes of a search.
fn escape(words: &str) -> String {
    let mut out = String::from("(?i)");
    for c in words.chars().filter(|c| !c.is_control()) {
        if c.is_ascii_punctuation() {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Only the lines where these fields are these.
fn narrowed(only: &[(String, String)]) -> String {
    let quoted = |v: &str| v.to_lowercase().replace(['"', '\\'], "");
    only.iter().map(|(f, v)| format!(" | filter tolower({f}) = \"{}\"", quoted(v))).collect()
}

fn count_query(only: &[(String, String)], by: Option<&str>, words: &str) -> String {
    let whose = by.map_or(String::new(), |f| format!(", {f}"));
    format!("filter @message like /{}/{} | stats count(*) as times, min(@timestamp) as first, max(@timestamp) as last by @log{whose}", escape(words), narrowed(only))
}

fn log_query(only: &[(String, String)], errors: bool, words: &str) -> String {
    let mut q = String::from("fields @timestamp, @message");
    // First, as it leaves the least to look through.
    q += &narrowed(only);
    if errors {
        q += " | filter @message like /(?i)(error|exception|fail|fatal|critical|timed out)/";
    }
    for w in words.split_whitespace() {
        q += &format!(" | filter @message like /{}/", escape(w));
    }
    q + &format!(" | sort @timestamp desc | limit {MOST_LINES}")
}

fn level_of(word: &str) -> Option<Level> {
    match word.to_lowercase().as_str() {
        "error" | "err" | "eror" | "fail" | "fatal" | "ftl" | "critical" | "crit" | "crt" | "severe" | "alert" | "emergency" => Some(Level::Error),
        "warn" | "warning" | "wrn" => Some(Level::Warn),
        "info" | "inf" | "information" | "debug" | "dbg" | "dbug" | "trace" | "trce" | "verbose" | "vrb" | "notice" => Some(Level::Info),
        _ => None,
    }
}

fn read_entry(when: i64, message: &str) -> Entry {
    let from_json = serde_json::from_str::<Value>(message.trim()).ok().filter(Value::is_object);
    let mut level = Level::Unknown;
    let mut lines: Vec<String> = vec![];
    if let Some(v) = &from_json {
        let first = |keys: &[&str]| keys.iter().find_map(|k| v[*k].as_str().filter(|s| !s.is_empty()).map(String::from));
        level = first(&["level", "Level", "LogLevel", "logLevel", "severity", "SeverityText", "@l", "lvl"]).and_then(|l| level_of(&l)).unwrap_or(Level::Unknown);
        let said = first(&["message", "Message", "RenderedMessage", "msg", "@m", "@mt", "Body", "body", "MessageTemplate"]);
        let error = first(&["exception", "Exception", "@x", "stackTrace", "StackTrace", "stack", "error"]);
        lines.extend(said.iter().chain(&error).flat_map(|t| t.lines().map(String::from)));
    }
    if lines.is_empty() {
        lines = message.lines().map(String::from).collect();
    }
    let mut lines: Vec<String> = lines.iter().map(|l| clean(l.trim_end())).filter(|l| !l.trim().is_empty()).collect();
    let text = if lines.is_empty() { String::new() } else { lines.remove(0).trim().to_string() };
    if level == Level::Unknown {
        // It's near the start if it's anywhere, as in "fail: Shop.Orders[0]" or "2026-12-23 11:52 [ERR] ...".
        level = text.split(|c: char| !c.is_alphanumeric()).take(14).find_map(level_of).unwrap_or(Level::Unknown);
    }
    // .NET puts where it's from on a line of its own, as in "fail: Shop.Orders[0]". What it says is more use.
    let only_where = text.split_once(": ").is_some_and(|(l, r)| level_of(l).is_some() && r.ends_with(']') && !r.contains(' '));
    let text = if only_where && !lines.is_empty() {
        lines.push(format!("from {}", text.split_once(": ").map_or("", |(_, r)| r)));
        lines.remove(0).trim().to_string()
    } else {
        text
    };
    if level == Level::Unknown && (text.contains("Exception") || text.contains("Traceback") || text.contains("Task timed out")) {
        level = Level::Error;
    }
    Entry { when, level, text, more: lines }
}

/// The part of an error that's likely to be the same each time: the longest run with no numbers or quotes in it.
pub fn common(text: &str) -> String {
    // Quotes around something, rather than the one in "couldn't", and anything that names a person.
    let words: Vec<String> = text.split(' ').map(|w| if w.contains('@') { "\"".into() } else { w.trim_matches('\'').to_string() + if w.len() > 1 && (w.starts_with('\'') || w.ends_with('\'')) { "\"" } else { "" } }).collect();
    let text = words.join(" ");
    let same = text.split(|c: char| c.is_ascii_digit() || "\"<>{}[]".contains(c)).map(str::trim);
    // Ids are made of letters as well, but they've been cut into short bits by now.
    same.max_by_key(|s| s.chars().count()).unwrap_or("").trim_matches(|c: char| !c.is_alphanumeric() && c != ')').chars().take(100).collect()
}

/// Source files a line mentions, as in "in /src/Orders/Checkout.cs:line 88" or "checkout.py", line 88.
pub fn places(line: &str) -> Vec<(String, usize)> {
    const CODE: [&str; 16] = ["cs", "ts", "tsx", "js", "jsx", "py", "java", "kt", "go", "rb", "php", "rs", "vb", "fs", "cshtml", "sql"];
    let mut found = vec![];
    let words: Vec<&str> = line.split([' ', '(', ')', ',', '"', '\'']).filter(|w| !w.is_empty()).collect();
    for (i, w) in words.iter().enumerate() {
        let w = w.replace('\\', "/");
        let mut bits = w.split(':').peekable();
        let mut path = bits.next().unwrap_or("").to_string();
        // A drive's letter.
        if path.len() == 1 && bits.peek().is_some() {
            path = bits.next().unwrap_or("").into();
        }
        if !path.rsplit_once('.').is_some_and(|(_, e)| CODE.contains(&e)) {
            continue;
        }
        let after = bits.next().unwrap_or("");
        let line = after.parse().ok().or_else(|| match (after, words.get(i + 1), words.get(i + 2)) {
            ("line", Some(n), _) | (_, Some(&"line"), Some(n)) => n.trim_end_matches(':').parse().ok(),
            _ => None,
        });
        if let Some(n) = line {
            found.push((path, n));
        }
    }
    found
}

/// Finds a file from where it was built, which was in some other folder.
pub fn here(root: &Path, path: &str) -> Option<PathBuf> {
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty() && *p != "." && *p != "..").collect();
    // With at least one folder, unless that's all there is.
    let most = parts.len().saturating_sub(1).max(1);
    (0..most).map(|i| root.join(parts[i..].join("/"))).find(|p| p.is_file())
}

/// Hides what could say who someone is, or let someone in. The same thing gets the same number each time.
pub fn hide(text: &str, seen: &mut Vec<(String, String)>) -> String {
    let mut named = |what: &str, value: &str| -> String {
        if let Some((_, n)) = seen.iter().find(|(v, _)| v == value) {
            return n.clone();
        }
        let n = seen.iter().filter(|(_, n)| n.starts_with(&format!("<{what} "))).count() + 1;
        let name = format!("<{what} {n}>");
        seen.push((value.into(), name.clone()));
        name
    };
    let part = |c: char| c.is_alphanumeric() || "@._%+-/=~:".contains(c);
    let mut out = String::new();
    let mut secret = false;
    let mut rest = text;
    while !rest.is_empty() {
        let end = rest.find(|c: char| !part(c)).unwrap_or(rest.len());
        if end == 0 {
            let c = rest.chars().next().unwrap();
            // What comes after "password" is hidden, up to where it must have ended.
            secret &= !matches!(c, ',' | ';' | '&' | '\n' | '}' | ')');
            out.push(c);
            rest = &rest[c.len_utf8()..];
            continue;
        }
        let word = &rest[..end];
        rest = &rest[end..];
        // "user=a@b.com" and "https://a.b/c" are names and values, or have punctuation around them.
        let mut start = 0;
        for (at, c) in word.char_indices().chain([(word.len(), ' ')]) {
            if at < word.len() && !"=:/".contains(c) {
                continue;
            }
            let bit = &word[start..at];
            let core = bit.trim_matches(|c: char| !c.is_alphanumeric());
            if !core.is_empty() {
                let (before, after) = bit.split_once(core).unwrap_or(("", ""));
                let lower = core.to_lowercase();
                let scheme = matches!(lower.as_str(), "bearer" | "basic");
                let shown = if secret && !scheme { named("secret", core) } else { what_is(core).map_or(core.to_string(), |w| named(w, core)) };
                secret = scheme || (secret && c == ':' && at < word.len() && scheme) || is_secret_name(&lower);
                out += &format!("{before}{shown}{after}");
            } else {
                out += bit;
            }
            if at < word.len() {
                out.push(c);
            }
            start = at + c.len_utf8();
        }
    }
    out
}

fn is_secret_name(w: &str) -> bool {
    let w = w.replace(['-', '_', '.'], "");
    ["password", "passwd", "pwd", "secret", "apikey", "accesskey", "secretkey", "token", "accesstoken", "refreshtoken", "idtoken", "authorization", "clientsecret", "connectionstring", "cookie"].iter().any(|s| w == *s || (s.len() > 5 && w.ends_with(s)))
}

/// What sort of thing a word is, if it shouldn't be passed on.
fn what_is(w: &str) -> Option<&'static str> {
    let digits = w.chars().filter(char::is_ascii_digit).count();
    let letters = w.chars().filter(|c| c.is_alphabetic()).count();
    let address = w.split('.').count() == 4 && w.split('.').all(|p| p.parse::<u8>().is_ok());
    let id = w.len() == 36 && w.split('-').map(str::len).eq([8, 4, 4, 4, 12]) && w.chars().all(|c| c == '-' || c.is_ascii_hexdigit());
    if w.split_once('@').is_some_and(|(a, b)| !a.is_empty() && b.contains('.')) {
        Some("email")
    } else if address {
        Some("address")
    } else if id {
        Some("id")
    } else if letters == 0 && digits >= 9 && w.chars().all(|c| c.is_ascii_digit() || "+-.".contains(c)) {
        Some("number")
    } else if (w.starts_with("eyJ") && w.len() > 20) || (["AKIA", "ASIA"].iter().any(|p| w.starts_with(p)) && w.len() == 20) || (w.len() >= 32 && digits >= 4 && letters >= 4 && !w.contains('.')) {
        Some("secret")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_ever_reads() {
        for (_, what) in READS {
            assert!(["describe-", "list-", "get-"].iter().any(|p| what.starts_with(p)) || ["start-query", "stop-query"].contains(&what), "{what}");
        }
        let a = Account { profile: "p".into(), region: String::new() };
        assert_eq!(a.ask("elasticbeanstalk", "restart-app-server", &[]).unwrap_err().to_string(), "coded doesn't do that");
    }

    #[test]
    fn reads_profiles() {
        let all = read_profiles("[default]\nregion = us-east-1\n[profile shop-readonly]\nsso_session = shop\nsso_role_name = ReadOnlyAccess\nsso_account_id=123\nregion=eu-west-2\n[sso-session shop]\nsso_region = eu-west-1\n[profile --bad]\nregion=x\n[profile deploy]\nrole_arn = arn:aws:iam::1:role/Deployer\n");
        let names: Vec<(&str, &str, &str, bool)> = all.iter().map(|p| (p.name.as_str(), p.role.as_str(), p.region.as_str(), p.sso)).collect();
        assert_eq!(names, [("default", "", "us-east-1", false), ("shop-readonly", "ReadOnlyAccess", "eu-west-2", true), ("deploy", "Deployer", "", false)]);
    }

    #[test]
    fn says_what_went_wrong_in_a_few_words() {
        let denied = "\nAn error occurred (AccessDenied) when calling the DescribeEnvironments operation: User: arn:aws:sts::1:assumed-role/a/b is not authorized to perform: elasticbeanstalk:DescribeEnvironments on resource: x because no identity-based policy allows it\n";
        assert_eq!(tidy(denied), "Your profile isn't allowed elasticbeanstalk:DescribeEnvironments");
        assert_eq!(tidy("An error occurred (Throttling) when calling the ListFunctions operation: Rate exceeded."), "Rate exceeded");
        assert!(signed_out("Error when retrieving token from sso: Token has expired and refresh failed"));
        assert!(signed_out("The SSO session associated with this profile has expired or is otherwise invalid. To refresh this SSO session run aws sso login"));
        assert!(!signed_out(&tidy(denied)));
    }

    #[test]
    fn reads_beanstalk_databases_and_services() {
        let b = |health: &str, status: &str, colour: &str| read_beanstalk(&json!({"EnvironmentName": "shop-a-web", "EnvironmentId": "e-1", "Health": colour, "HealthStatus": health, "Status": status, "VersionLabel": "4.12.0", "DateUpdated": "2026-12-18T10:00:00+00:00"}));
        assert_eq!((b("Ok", "Ready", "Green").state, b("Severe", "Updating", "Red").state, b("Info", "Updating", "Green").state, b("Warning", "Ready", "Yellow").state), (State::Good, State::Bad, State::Busy, State::Warn));
        assert_eq!(b("Suspended", "Ready", "Grey").said, "suspended, so its health isn't known");
        let c = read_health(&json!({"Causes": ["94% of memory is in use."], "InstancesHealth": {"Ok": 1, "Severe": 1}, "ApplicationMetrics": {"RequestCount": 60, "Duration": 10, "Latency": {"P50": 0.084}, "StatusCodes": {"Status5xx": 2}}}));
        assert_eq!((c.said.as_str(), c.causes.len()), ("1 of 2 instances not healthy, answering in 84 ms, 360 requests a minute, 2 just failed", 1));
        let d = |s: &str| read_database(&json!({"DBClusterIdentifier": "shop-a", "Status": s, "Engine": "aurora-postgresql", "EngineVersion": "16.4"}), "cluster").state;
        assert_eq!((d("available"), d("backing-up"), d("storage-full"), d("stopped")), (State::Good, State::Busy, State::Bad, State::Unknown));
        let s = read_service(&json!({"serviceName": "web", "clusterArn": "arn:aws:ecs:eu-west-2:1:cluster/shop", "desiredCount": 2, "runningCount": 1, "taskDefinition": "arn:aws:ecs:eu-west-2:1:task-definition/web:41"}));
        assert_eq!((s.state, s.said.as_str(), s.label.as_str(), s.id.as_str()), (State::Warn, "1 of 2 running", "web:41", "shop"));
        assert_eq!((Runs { ran: 1, failed: 1 }.state(), Runs { ran: 24, failed: 1 }.state(), Runs::default().state()), (State::Bad, State::Warn, State::Good));
    }

    #[test]
    fn times_come_in_several_ways() {
        let t = parse_time("2026-12-18T10:00:00").unwrap();
        for s in ["2026-12-18T10:00:00+00:00", "2026-12-18T10:00:00.000+0000", "2026-12-18T11:00:00+01:00", "2026-12-18T04:30:00.5-05:30", "2026-12-18T10:00:00Z"] {
            assert_eq!(time(&json!(s)), t, "{s}");
        }
        assert_eq!((time(&json!(t as f64)), stamp(&json!("2026-12-18 10:00:00.250")), stamp(&json!((t * 1000).to_string()))), (t, t * 1000 + 250, t * 1000));
    }

    #[test]
    fn reads_log_lines_however_they_are_written() {
        let e = |m: &str| read_entry(0, m);
        let dotnet = e("fail: Shop.Orders[0]\n      Couldn't take the payment\n      System.InvalidOperationException: no card\n         at Shop.Orders.Checkout.Pay() in /build/src/Orders/Checkout.cs:line 88\n");
        assert_eq!((dotnet.level, dotnet.text.as_str(), dotnet.more.len(), dotnet.more[2].as_str()), (Level::Error, "Couldn't take the payment", 3, "from Shop.Orders[0]"));
        let serilog = e(r#"{"@t":"2026-12-18T10:00:00Z","@l":"Warning","@m":"Memory is high","@x":"a\nb"}"#);
        assert_eq!((serilog.level, serilog.text.as_str(), serilog.more), (Level::Warn, "Memory is high", vec!["a".to_string(), "b".into()]));
        assert_eq!(e("2026-12-18 10:00:00.123 [INF] Started").level, Level::Info);
        assert_eq!((e("Unhandled NullReferenceException").level, e("hello").level, e("").text), (Level::Error, Level::Unknown, String::new()));
        assert_eq!(e("\u{1b}[31mred").text, "[31mred");
    }

    #[test]
    fn searches_cant_be_broken_out_of() {
        assert_eq!(log_query(&[], false, "a/b| x"), "fields @timestamp, @message | filter @message like /(?i)a\\/b\\|/ | filter @message like /(?i)x/ | sort @timestamp desc | limit 200");
        let mine = [("Account".to_string(), "Mill-\"Lane".to_string())];
        assert_eq!(log_query(&mine, false, ""), "fields @timestamp, @message | filter tolower(Account) = \"mill-lane\" | sort @timestamp desc | limit 200");
        assert!(count_query(&[], Some("Account"), "x").ends_with("by @log, Account"));
        assert!(log_query(&[], true, "").contains("exception"));
        assert_eq!(common("Order 48213 failed for \"Sam\": no stock in warehouse 7"), "no stock in warehouse");
        assert_eq!(common("Couldn't build report 7731 for sam@shop.example"), "Couldn't build report");
        assert_eq!(common("OutOfMemoryException in ReportBuilder.Render"), "OutOfMemoryException in ReportBuilder.Render");
    }

    #[test]
    fn finds_the_source_a_line_mentions() {
        let one = |l: &str| places(l).into_iter().next();
        assert_eq!(one("   at Shop.Pay() in /build/s/src/Orders/Checkout.cs:line 88"), Some(("/build/s/src/Orders/Checkout.cs".into(), 88)));
        assert_eq!(one(r"   at Shop.Pay() in D:\a\1\s\src\Checkout.cs:line 8"), Some(("/a/1/s/src/Checkout.cs".into(), 8)));
        assert_eq!(one(r#"  File "/var/task/shop/pay.py", line 12, in handler"#), Some(("/var/task/shop/pay.py".into(), 12)));
        assert_eq!(one("    at pay (/var/task/pay.js:10:5)"), Some(("/var/task/pay.js".into(), 10)));
        assert_eq!((one("see checkout.cs"), one("at 10:20 it stopped")), (None, None));
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        assert_eq!(here(root, "/build/s/1/src/app/pipes.rs"), Some(root.join("src/app/pipes.rs")));
        assert_eq!((here(root, "/etc/passwd"), here(root, "/x/../../Cargo.toml")), (None, None));
    }

    #[test]
    fn hides_who_people_are_and_ways_in() {
        let mut seen = vec![];
        let mut h = |t: &str| hide(t, &mut seen);
        assert_eq!(h("Refund for sam@shop.example, then priya@shop.example and sam@shop.example."), "Refund for <email 1>, then <email 2> and <email 1>.");
        assert_eq!(h("from 10.2.0.41:443, call +447700900123"), "from <address 1>:443, call +<number 1>");
        assert_eq!(h("user=sam@shop.example&password=hunter2&page=3"), "user=<email 1>&password=<secret 1>&page=3");
        assert_eq!(h(r#"{"token": "abc", "order": 7}"#), r#"{"token": "<secret 2>", "order": 7}"#);
        assert_eq!(h("Authorization: Bearer eyJhbGciOiJIUzI1NiJ9.e30.abc"), "Authorization: Bearer <secret 3>");
        assert_eq!(h("order 4f8a1b2c-1111-2222-3333-444455556666 has key AKIAIOSFODNN7EXAMPLE"), "order <id 1> has key <secret 4>");
        let plain = "   at Shop.Reports.ReportBuilder.Render(Report r) in /build/src/Reports/ReportBuilder.cs:line 88";
        assert_eq!(h(plain), plain);
        assert_eq!(h("Building report 7731, 48,210 rows, version 4.12.0"), "Building report 7731, 48,210 rows, version 4.12.0");
    }
}
