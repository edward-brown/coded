//! Finds Claude Code sessions for a repository.
//!
//! Which sessions are running comes from `claude agents --json`, a supported interface. Titles and
//! worktrees come from the transcript files, whose format can change between Claude Code versions,
//! so every field read from them is optional.
use crate::question;
use crate::naming::{self, Kind};
use crate::repo::Worktree;
use serde_json::Value;
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Status {
    Working,
    /// It has asked something and can't carry on until you answer.
    Asking,
    /// Open, with nothing to do.
    Ready,
    Closed,
}

#[derive(Clone, Debug)]
pub struct Session {
    pub id: String,
    pub title: String,
    /// Ticket number, or empty.
    pub ticket: String,
    /// What the ticket is about, or empty.
    pub about: String,
    /// Which skill it ran, if it's one coded names sessions after.
    pub kind: Option<Kind>,
    pub archived: bool,
    /// Where the session started. Resuming runs from here.
    pub start_dir: PathBuf,
    pub worktree: PathBuf,
    /// Unix seconds of the last message.
    pub last_active: i64,
    /// The last thing you said to it, and when.
    pub said: Option<(i64, String)>,
    /// The question Claude's last message ended on, if it did.
    pub asked: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Live {
    pub pid: u32,
    pub status: Status,
    pub background: bool,
    pub cwd: PathBuf,
}

/// What has been read from one transcript so far.
#[derive(Default)]
struct Transcript {
    offset: u64,
    custom_title: Option<String>,
    ai_title: Option<String>,
    agent_name: Option<String>,
    branch: Option<String>,
    /// Commands you typed, latest last, with their arguments. Which ones name a session can change.
    typed: Vec<(String, String)>,
    /// Skills Claude started by itself.
    by_claude: Vec<(String, String)>,
    last_prompt_at: i64,
    said: String,
    asked: Option<String>,
    prompt: Option<String>,
    first_cwd: Option<String>,
    cwd: Option<String>,
    /// Text of the latest tool calls that name a file or run a command.
    tool_paths: Vec<String>,
    last_active: i64,
    has_messages: bool,
    scripted: bool,
}

#[derive(Default)]
pub struct Scanner {
    seen: HashMap<PathBuf, Transcript>,
}

/// The transcripts of sessions started somewhere in these worktrees.
pub fn transcripts(worktrees: &[Worktree]) -> Vec<PathBuf> {
    let names: Vec<String> = worktrees.iter().map(|w| project_dir_name(&w.path)).collect();
    let dirs = std::fs::read_dir(config_dir().join("projects")).into_iter().flatten().flatten();
    // Prefix, because a session may have started in a subfolder.
    dirs.filter(|d| names.iter().any(|n| d.file_name().to_string_lossy().starts_with(n.as_str())))
        .flat_map(|d| std::fs::read_dir(d.path()).into_iter().flatten().flatten())
        .map(|f| f.path())
        .filter(|p| p.extension().is_some_and(|e| e == "jsonl"))
        .collect()
}

impl Scanner {
    pub fn scan(&mut self, worktrees: &[Worktree]) -> Vec<Session> {
        let Some(root) = worktrees.first() else { return vec![] };
        let folders = naming::work_folders(worktrees);
        let mut found = Vec::new();
        // Folder names are only a hint. The real path is checked below.
        for path in transcripts(worktrees) {
            let Some(id) = path.file_stem().map(|s| s.to_string_lossy().into_owned()) else { continue };
            let t = self.seen.entry(path.clone()).or_default();
            let _ = t.read_new(&path);
            let Some(mut s) = t.session(id, worktrees, &root.path) else { continue };
            // Claude Code keeps some marks in a folder beside the transcript.
            let beside = |name: &str| -> Option<Value> {
                serde_json::from_slice(&std::fs::read(path.with_extension("").join(name)).ok()?).ok()
            };
            if let Some(v) = beside("archived.json") {
                s.archived |= t.is_archived_by(&v);
            }
            if let Some(title) = beside("custom-title.json").and_then(|v| Some(v["customTitle"].as_str()?.to_string())) {
                s.title = tidy(&title);
            }
            let skill = t.skill();
            s.kind = skill.map(|(kind, _)| kind);
            let args = skill.map_or("", |(_, args)| args);
            let worktree = s.worktree.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let branch = worktrees.iter().find(|w| w.path == s.worktree && w.path != root.path);
            let branch = branch.map(|w| w.branch.as_str()).or(t.branch.as_deref()).unwrap_or("");
            let clues = naming::Clues { kind: s.kind, args, branch, worktree: &worktree, title: &s.title };
            let name = naming::name(&clues, &folders);
            (s.title, s.ticket, s.about) = (name.title, name.ticket, name.about);
            found.push(s);
        }
        found.sort_by_key(|s| std::cmp::Reverse(s.last_active));
        let mut ids = std::collections::HashSet::new();
        found.retain(|s| ids.insert(s.id.clone()));
        found
    }
}

impl Transcript {
    fn read_new(&mut self, path: &Path) -> std::io::Result<()> {
        let len = std::fs::metadata(path)?.len();
        if len < self.offset {
            *self = Self::default();
        }
        if len == self.offset {
            return Ok(());
        }
        let mut r = BufReader::with_capacity(1 << 16, File::open(path)?);
        r.seek(SeekFrom::Start(self.offset))?;
        let mut buf = Vec::new();
        loop {
            buf.clear();
            let n = r.read_until(b'\n', &mut buf)?;
            // A line without its newline is still being written: leave it for next time.
            if n == 0 || buf.last() != Some(&b'\n') {
                return Ok(());
            }
            self.offset += n as u64;
            self.line(&String::from_utf8_lossy(&buf));
        }
    }

    fn line(&mut self, line: &str) {
        // Skip bulky records (request logs) without parsing them.
        let wanted = ["\"cwd\":", "\"custom-title\"", "\"ai-title\"", "\"agent-name\"", "\"last-prompt\""];
        if !wanted.iter().any(|w| line.contains(w)) {
            return;
        }
        let Ok(v) = serde_json::from_str::<Value>(line) else { return };
        let text = |k: &str| v[k].as_str().map(str::to_string).filter(|s| !s.trim().is_empty());
        match v["type"].as_str().unwrap_or("") {
            "custom-title" => self.custom_title = text("customTitle"),
            "ai-title" => self.ai_title = text("aiTitle").or(self.ai_title.take()),
            "agent-name" => self.agent_name = text("agentName"),
            "last-prompt" => self.prompt = self.prompt.take().or(text("lastPrompt")),
            kind => {
                if v["isSidechain"] == true {
                    return;
                }
                if let Some(c) = text("cwd") {
                    self.first_cwd.get_or_insert_with(|| c.clone());
                    self.cwd = Some(c);
                }
                if let Some(b) = text("gitBranch") {
                    self.branch = Some(b);
                }
                if v["entrypoint"].as_str().is_some_and(|e| e.starts_with("sdk")) {
                    self.scripted = true;
                }
                if kind == "user" || kind == "assistant" {
                    self.has_messages = true;
                    if let Some(t) = v["timestamp"].as_str().and_then(parse_time) {
                        self.last_active = self.last_active.max(t);
                        if v["origin"]["kind"] == "human" {
                            self.last_prompt_at = t;
                            self.asked = None;
                            self.said = what_you_said(&v["message"]["content"], 60);
                        }
                    }
                }
                if kind == "user"
                    && let Some(skill) = v["message"]["content"].as_str().and_then(typed_command)
                {
                    ran(&mut self.typed, skill);
                }
                for c in v["message"]["content"].as_array().into_iter().flatten() {
                    if kind == "assistant" && c["type"] == "text" {
                        self.asked = c["text"].as_str().and_then(question::asked);
                    }
                    if c["type"] == "tool_use" {
                        // There's more to come.
                        self.asked = None;
                        let i = &c["input"];
                        if c["name"] == "Skill"
                            && let Some(k) = i["skill"].as_str()
                        {
                            ran(&mut self.by_claude, (k.into(), i["args"].as_str().unwrap_or("").into()));
                        }
                        let used = match c["name"].as_str().unwrap_or("") {
                            "Edit" | "Write" | "MultiEdit" => i["file_path"].as_str(),
                            "NotebookEdit" => i["notebook_path"].as_str(),
                            "Bash" => i["command"].as_str(),
                            _ => None,
                        };
                        if let Some(u) = used.filter(|u| u.contains('/')) {
                            self.tool_paths.push(u.into());
                            if self.tool_paths.len() > 40 {
                                self.tool_paths.remove(0);
                            }
                        }
                    }
                }
            }
        }
    }

    /// What you typed wins, because planning can run the research skill along the way.
    fn skill(&self) -> Option<(Kind, &str)> {
        let latest = |all: &'_ [(String, String)]| all.iter().rposition(|(c, _)| Kind::from_command(c).is_some());
        let (c, args) = match latest(&self.typed) {
            Some(i) => &self.typed[i],
            None => &self.by_claude[latest(&self.by_claude)?],
        };
        Some((Kind::from_command(c)?, args))
    }

    /// Claude Code's own archive mark. A prompt sent since then brings the session back.
    fn is_archived_by(&self, mark: &Value) -> bool {
        let at = mark["at"].as_str().and_then(parse_time).unwrap_or(i64::MAX);
        mark["archived"] == true && self.last_prompt_at <= at
    }

    fn session(&self, id: String, worktrees: &[Worktree], root: &Path) -> Option<Session> {
        if !self.has_messages || self.scripted {
            return None;
        }
        let start_dir = PathBuf::from(self.first_cwd.as_ref()?);
        let started_in = worktree_of(&start_dir, worktrees);
        // A deleted worktree still sits under the root folder, so its sessions stay listed.
        let mut worktree = worktree_of(Path::new(self.cwd.as_ref()?), worktrees).or(started_in)?.to_path_buf();
        // Claude can work on a worktree while its own folder stays the main one.
        if worktree == root
            && let Some(w) = self.tool_paths.iter().rev().find_map(|t| mentioned(t, &worktrees[1..]))
        {
            worktree = w.to_path_buf();
        }
        let title = self
            .custom_title
            .clone()
            .or_else(|| self.ai_title.clone())
            .or_else(|| self.prompt.clone())
            .unwrap_or_else(|| "Untitled session".into());
        // Rider marks an archived session by its name.
        let archived = self.agent_name.as_ref().or(self.custom_title.as_ref()).is_some_and(|n| n.starts_with(ARCHIVED));
        Some(Session { id, title: tidy(&title), ticket: String::new(), about: String::new(), kind: None, archived, start_dir, worktree, last_active: self.last_active, asked: self.asked.clone(), said: (self.last_prompt_at > 0).then(|| (self.last_prompt_at, self.said.clone())) })
    }
}

const ARCHIVED: &str = "[archived] ";

fn tidy(title: &str) -> String {
    title.strip_prefix(ARCHIVED).unwrap_or(title).split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Your message on one line, with a command as you typed it.
pub fn what_you_said(content: &Value, words: usize) -> String {
    let parts = content.as_array().into_iter().flatten().filter_map(|c| c["text"].as_str());
    let text = content.as_str().map_or_else(|| parts.collect::<Vec<_>>().join(" "), String::from);
    let tag = |name: &str| Some(text.split_once(&format!("<{name}>"))?.1.split_once(&format!("</{name}>"))?.0.trim().to_string());
    let text = tag("command-name").map(|c| format!("{c} {}", tag("command-args").unwrap_or_default())).unwrap_or(text);
    text.split_whitespace().take(words).collect::<Vec<_>>().join(" ")
}

/// Remembers each command once, by its latest use.
fn ran(all: &mut Vec<(String, String)>, one: (String, String)) {
    all.retain(|(c, _)| *c != one.0);
    all.push(one);
}

/// Reads the command out of "<command-name>/cs-plan</command-name> <command-args>214</command-args>".
fn typed_command(message: &str) -> Option<(String, String)> {
    let tag = |name: &str| {
        let (_, rest) = message.split_once(&format!("<{name}>"))?;
        Some(rest.split_once(&format!("</{name}>"))?.0.trim())
    };
    Some((tag("command-name")?.into(), tag("command-args").unwrap_or("").into()))
}

/// The innermost worktree that contains `path`.
pub fn worktree_of<'a>(path: &Path, worktrees: &'a [Worktree]) -> Option<&'a Path> {
    worktrees
        .iter()
        .map(|w| w.path.as_path())
        .filter(|w| path.starts_with(w))
        .max_by_key(|w| w.components().count())
}

fn mentioned<'a>(text: &str, worktrees: &'a [Worktree]) -> Option<&'a Path> {
    worktrees.iter().map(|w| w.path.as_path()).find(|w| {
        let w = w.to_string_lossy();
        text.match_indices(w.as_ref()).any(|(i, _)| {
            // "/x/198" must not match "/x/198-emails"
            !text[i + w.len()..].starts_with(|c: char| c.is_alphanumeric() || "-_.".contains(c))
        })
    })
}

fn config_dir() -> PathBuf {
    std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from).unwrap_or_else(|| {
        PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".claude")
    })
}

/// Claude Code names a project folder after its path, with every other character replaced by '-'.
fn project_dir_name(path: &Path) -> String {
    let s: String =
        path.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    s.chars().take(200).collect()
}

/// Sessions with a running process, by session id. `None` if Claude Code couldn't say.
pub fn live() -> Option<HashMap<String, Live>> {
    let out = Command::new("claude").args(["agents", "--json"]).stdin(std::process::Stdio::null()).output().ok()?;
    if !out.status.success() {
        return None;
    }
    parse_live(&out.stdout)
}

fn parse_live(json: &[u8]) -> Option<HashMap<String, Live>> {
    let v: Value = serde_json::from_slice(json).ok()?;
    let entries = v.as_array()?.iter().filter_map(|e| {
        Some((
            e["sessionId"].as_str()?.to_string(),
            Live {
                pid: e["pid"].as_u64()? as u32,
                status: match e["status"].as_str() {
                    Some("busy") => Status::Working,
                    Some("waiting") => Status::Asking,
                    _ => Status::Ready,
                },
                background: e["kind"] == "background",
                cwd: e["cwd"].as_str().unwrap_or("").into(),
            },
        ))
    });
    Some(entries.collect())
}

/// Unix seconds from "2026-12-22T11:58:50.144Z".
pub fn parse_time(s: &str) -> Option<i64> {
    let n = |r: std::ops::Range<usize>| s.get(r)?.parse::<i64>().ok();
    let (y, m, d) = (n(0..4)?, n(5..7)?, n(8..10)?);
    let (h, min, sec) = (n(11..13)?, n(14..16)?, n(17..19)?);
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let days = era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468;
    Some(days * 86400 + h * 3600 + min * 60 + sec)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trees() -> Vec<Worktree> {
        ["/r/App", "/r/App/.claude/worktrees/198", "/r/App/.claude/worktrees/198-zones"]
            .map(|p| Worktree { path: p.into(), branch: "b".into() })
            .to_vec()
    }

    fn session(lines: &[&str]) -> Option<Session> {
        let mut t = Transcript::default();
        lines.iter().for_each(|l| t.line(l));
        t.session("id".into(), &trees(), Path::new("/r/App"))
    }

    const MSG: &str = r#"{"type":"user","cwd":"/r/App","timestamp":"2026-12-22T11:58:50.144Z","message":{"content":"hi"}}"#;

    #[test]
    fn follows_a_session_into_its_worktree() {
        let moved = r#"{"type":"user","cwd":"/r/App/.claude/worktrees/198-zones/docs","message":{"content":"x"}}"#;
        let s = session(&[MSG, moved]).unwrap();
        assert_eq!(s.worktree, Path::new("/r/App/.claude/worktrees/198-zones"));
        assert_eq!(s.start_dir, Path::new("/r/App"));
    }

    #[test]
    fn finds_the_worktree_from_edits_when_the_folder_stays_put() {
        let edit = r#"{"type":"assistant","cwd":"/r/App","message":{"content":[{"type":"tool_use","name":"Edit","input":{"file_path":"/r/App/.claude/worktrees/198-zones/a.md"}}]}}"#;
        assert_eq!(session(&[MSG, edit]).unwrap().worktree, Path::new("/r/App/.claude/worktrees/198-zones"));
    }

    #[test]
    fn your_name_beats_the_generated_title() {
        let ai = r#"{"type":"ai-title","aiTitle":"Generated"}"#;
        let own = r#"{"type":"custom-title","customTitle":"198 - Mine"}"#;
        assert_eq!(session(&[MSG, ai]).unwrap().title, "Generated");
        assert_eq!(session(&[MSG, own, ai]).unwrap().title, "198 - Mine");
    }

    #[test]
    fn ignores_other_repositories_scripted_and_empty_sessions() {
        assert!(session(&[&MSG.replace("/r/App", "/r/App-2")]).is_none());
        assert!(session(&[&MSG.replace("\"cwd\"", "\"entrypoint\":\"sdk-cli\",\"cwd\"")]).is_none());
        assert!(session(&[r#"{"type":"custom-title","customTitle":"x"}"#]).is_none());
    }

    #[test]
    fn a_typed_skill_beats_one_claude_ran() {
        let mut t = Transcript::default();
        let typed = |s: &str| MSG.replace("\"hi\"", &format!("\"<command-message>{s}</command-message>\\n<command-name>/{s}</command-name>\\n<command-args>214 x</command-args>\""));
        let ran = r#"{"type":"assistant","cwd":"/r/App","message":{"content":[{"type":"tool_use","name":"Skill","input":{"skill":"cs-research","args":"214"}}]}}"#;
        t.line(ran);
        assert_eq!(t.skill().unwrap().0, Kind::Research);
        t.line(&typed("cs-plan"));
        t.line(ran);
        assert_eq!(t.skill(), Some((Kind::Plan, "214 x")));
        t.line(&typed("cs-pr"));
        assert_eq!(t.skill().unwrap().0, Kind::Plan);
        t.line(&typed("cs-implement"));
        assert_eq!(t.skill().unwrap().0, Kind::Implement);
    }

    #[test]
    fn spots_sessions_archived_in_rider_or_claude_code() {
        let named = |n: &str| format!(r#"{{"type":"agent-name","agentName":"{n}"}}"#);
        let titled = r#"{"type":"custom-title","customTitle":"[archived] 198 - Mine"}"#;
        let s = session(&[MSG, titled, &named("[archived] 198 - Mine")]).unwrap();
        assert!(s.archived);
        assert_eq!(s.title, "198 - Mine");
        assert!(!session(&[MSG, titled, &named("198 - Mine")]).unwrap().archived);

        let mut t = Transcript::default();
        t.line(&MSG.replace("\"type\":\"user\"", "\"type\":\"user\",\"origin\":{\"kind\":\"human\"}"));
        let mark = |at: &str| serde_json::json!({"archived": true, "at": at});
        assert!(t.is_archived_by(&mark("2026-12-22T12:00:00.000Z")));
        assert!(!t.is_archived_by(&mark("2026-12-22T11:00:00.000Z")));
    }

    #[test]
    fn reads_live_sessions() {
        let l = parse_live(br#"[{"pid":6,"cwd":"/r","kind":"interactive","sessionId":"a","status":"busy"},{"pid":7,"cwd":"/r","kind":"interactive","sessionId":"b","status":"idle"},{"pid":8,"cwd":"/r","kind":"interactive","sessionId":"c","status":"waiting"}]"#).unwrap();
        assert_eq!(l["a"].status, Status::Working);
        assert_eq!(l["b"].status, Status::Ready);
        assert_eq!(l["c"].status, Status::Asking);
        assert!(parse_live(b"nope").is_none());
    }

    #[test]
    fn knows_when_claude_ended_on_a_question() {
        let line = |kind: &str, content: Value| serde_json::json!({"type": kind, "cwd": "/r", "timestamp": "2026-12-22T10:00:00.000Z", "origin": {"kind": "human"}, "message": {"content": content}}).to_string();
        let text = |t: &str| line("assistant", serde_json::json!([{"type": "text", "text": t}]));
        let asked = |lines: &[String]| {
            let mut t = Transcript::default();
            lines.iter().for_each(|l| t.line(l));
            t.asked
        };
        assert_eq!(asked(&[text("Done. Shall I go on?")]).as_deref(), Some("Shall I go on?"));
        assert_eq!(asked(&[text("Shall I?"), text("I'll go on.")]), None);
        assert_eq!(asked(&[text("Shall I?"), line("assistant", serde_json::json!([{"type": "tool_use", "name": "Bash", "input": {}}]))]), None);
        assert_eq!(asked(&[text("Shall I?"), line("user", "Yes".into())]), None);
    }

    #[test]
    fn remembers_what_you_said() {
        let said = |v: Value| what_you_said(&v, 60);
        assert_eq!(said(serde_json::json!("Phase 2\n looks good")), "Phase 2 looks good");
        assert_eq!(said(serde_json::json!([{"type": "image"}, {"type": "text", "text": "like this"}])), "like this");
        assert_eq!(said(serde_json::json!("<command-message>cs-plan</command-message>\n<command-name>/cs-plan</command-name>\n<command-args>214</command-args>")), "/cs-plan 214");
        assert_eq!(said(serde_json::json!("<command-name>/cs-pr</command-name>")).trim(), "/cs-pr");
    }

    #[test]
    fn reads_times() {
        assert_eq!(parse_time("1970-01-02T00:00:01.000Z"), Some(86401));
        assert_eq!(parse_time("2026-12-22T11:58:50.144Z"), Some(1797940730));
    }
}
