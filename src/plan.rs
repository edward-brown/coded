//! Reads how far a ticket has got from its folder, usually in `docs/work`.
use crate::naming;
use crate::repo::{self, Worktree, git};
use crate::sessions::Session;
use crate::settings::{self, Id};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    /// Such as "2026-12-18 by Ed (self review)", once it's signed off.
    pub approved: Option<String>,
    pub phases: Vec<Phase>,
    /// What changed from the plan along the way.
    pub changes: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Phase {
    /// Usually a number, but a late one can be "1b".
    pub id: String,
    pub name: String,
    pub line: usize,
    pub tasks: Vec<(bool, String)>,
    pub checks: Vec<Check>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Check {
    pub text: String,
    /// What was noted after the tick, such as "12 passed".
    pub result: String,
    /// Whether it passed, once it has been run.
    pub passed: Option<bool>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Work {
    /// The ticket's folder, in the worktree it's being worked on in.
    pub folder: PathBuf,
    pub research: bool,
    pub plan: Option<Plan>,
    /// The main branch has a plan for it, finished or not.
    pub on_main: bool,
    /// The finished plan is on the main branch.
    pub merged: bool,
}

/// Where a ticket is up to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stage {
    Researched,
    SignOff,
    Ready,
    /// Which phase is next, counted from 0, and how many there are.
    Building(usize, usize),
    Built,
    /// It has an open pull request.
    Pr(u64),
    Merged,
}

impl Phase {
    pub fn done(&self) -> bool {
        if self.tasks.is_empty() { !self.checks.is_empty() && self.checks.iter().all(|c| c.passed == Some(true)) } else { self.tasks.iter().all(|t| t.0) }
    }
}

impl Plan {
    /// The first phase that isn't finished.
    pub fn next(&self) -> Option<usize> {
        self.phases.iter().position(|p| !p.done())
    }

    fn finished(&self) -> bool {
        !self.phases.is_empty() && self.next().is_none()
    }

    pub fn read(text: &str) -> Plan {
        let mut plan = Plan::default();
        let s = settings::get();
        let (word, done) = (s.text(Id::PhaseWord), s.text(Id::DoneWord));
        let (mut section, mut fenced, mut checks) = (String::new(), false, false);
        // Lines that carry on from the one above belong to it.
        let mut in_phase = false;
        for (n, line) in text.lines().enumerate() {
            let t = line.trim();
            if t.starts_with("```") {
                fenced = !fenced;
                continue;
            }
            if fenced {
                continue;
            }
            if let Some(heading) = t.strip_prefix('#').map(|h| h.trim_start_matches('#').trim()) {
                let top = line.starts_with("## ");
                checks = false;
                if let Some((id, name)) = phase(heading, &word) {
                    plan.phases.push(Phase { id: id.into(), name: plain(name), line: n + 1, ..Phase::default() });
                    in_phase = true;
                } else if top {
                    in_phase = false;
                }
                if top {
                    section = heading.to_lowercase();
                }
                continue;
            }
            if plan.approved.is_none() && !in_phase {
                plan.approved = status(t, &done);
            }
            let item = t.strip_prefix("- ").or_else(|| t.strip_prefix("* "));
            if in_phase && let Some(p) = plan.phases.last_mut() {
                let boxed = item.and_then(|i| Some((i.strip_prefix("[ ] ").map(|x| (false, x)).or_else(|| i.strip_prefix("[x] ").or(i.strip_prefix("[X] ")).map(|x| (true, x))))?));
                if let Some((done, task)) = boxed {
                    p.tasks.push((done, plain(task)));
                    checks = false;
                } else if t.trim_matches(['*', ':']).eq_ignore_ascii_case("checks") {
                    checks = true;
                } else if checks && !t.is_empty() {
                    let passed = if t.contains('❌') { Some(false) } else if t.contains('✅') { Some(true) } else { None };
                    match (item, p.checks.last_mut()) {
                        (Some(i), _) if !line.starts_with(' ') => {
                            let (text, result) = i.split_once(['✅', '❌']).unwrap_or((i, ""));
                            p.checks.push(Check { text: plain(text), result: plain(result), passed });
                        }
                        (_, Some(c)) => c.passed = match (c.passed, passed) {
                            (Some(false), _) | (_, Some(false)) => Some(false),
                            (a, b) => a.or(b),
                        },
                        _ => {}
                    }
                }
            } else if section.starts_with("changes during")
                && let Some(i) = item.filter(|_| !line.starts_with(' '))
                && !i.trim_end_matches('.').eq_ignore_ascii_case("none")
            {
                plan.changes.push(plain(i));
            }
        }
        plan
    }
}

/// "Phase 1b: Redact tokens" is `("1b", "Redact tokens")`.
fn phase<'a>(heading: &'a str, word: &str) -> Option<(&'a str, &'a str)> {
    let rest = heading.strip_prefix(word)?.strip_prefix(' ')?;
    let (id, name) = rest.split_once([':', '—', '–'])?;
    (id.starts_with(|c: char| c.is_ascii_digit()) && id.trim().len() <= 4).then(|| (id.trim(), name.trim()))
}

/// Reads "| Status | **Approved** 2026-12-18 by Ed |" or "Status: Approved by Ed".
fn status(line: &str, word: &str) -> Option<String> {
    let said = match line.strip_prefix('|') {
        Some(row) => {
            let mut cells = row.splitn(2, '|');
            cells.next().filter(|c| plain(c).eq_ignore_ascii_case("status"))?;
            cells.next()?.trim_end().trim_end_matches('|').to_string()
        }
        None => plain(line).strip_prefix("Status:")?.to_string(),
    };
    let said = plain(&said);
    let start = said.get(..word.len()).filter(|s| s.eq_ignore_ascii_case(word))?.len();
    // The first sentence. The rest is history.
    let rest = said[start..].split(". ").next().unwrap_or("").trim().trim_end_matches('.');
    Some(rest.replacen("By ", "by ", 1))
}

/// Takes out bold, code marks, links and comments.
fn plain(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(open) = rest.find('[') {
        let link = rest[open..].split_once("](").and_then(|(label, to)| Some((&label[1..], to.split_once(')')?.1)));
        match link.filter(|(label, _)| !label.contains('[')) {
            Some((label, after)) => {
                out += &rest[..open];
                out += label;
                rest = after;
            }
            None => {
                out += &rest[..=open];
                rest = &rest[open + 1..];
            }
        }
    }
    out += rest;
    out.replace("**", "").replace('`', "").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Keeps what it has read, so only files that change are read again.
#[derive(Default)]
pub struct Tracker {
    read: HashMap<PathBuf, (SystemTime, Plan)>,
    /// The main branch's commit, and the plans there by folder name.
    main: (String, HashMap<String, Option<Plan>>),
    /// The settings that decided what was read, and how.
    under: [String; 4],
}

impl Tracker {
    /// How far each of these sessions' tickets has got.
    pub fn look(&mut self, worktrees: &[Worktree], sessions: &[Session]) -> HashMap<String, Work> {
        let mut found = HashMap::new();
        let Some(root) = worktrees.first() else { return found };
        let s = settings::get();
        let under = [Id::Folder, Id::PlanFile, Id::PhaseWord, Id::DoneWord].map(|id| s.text(id));
        if self.under != under {
            *self = Tracker { under, ..Tracker::default() };
        }
        let [base, plan_file, ..] = self.under.clone();
        let research_file = s.text(Id::ResearchFile);
        let folders = |dir: &Path| -> Vec<String> {
            let entries = std::fs::read_dir(dir.join(&base)).into_iter().flatten().flatten();
            entries.map(|e| e.file_name().to_string_lossy().into_owned()).collect()
        };
        let all: Vec<(&Path, Vec<String>)> = worktrees.iter().map(|w| (w.path.as_path(), folders(&w.path))).collect();
        let head = repo::main_commit(&root.path).unwrap_or_default();
        if self.main.0 != head {
            let names = git(&root.path, &["ls-tree", "--name-only", &format!("{head}:{base}")]).unwrap_or_default();
            let names = String::from_utf8_lossy(&names).lines().map(|n| (n.to_string(), None)).collect();
            self.main = (head, names);
        }
        for s in sessions.iter().filter(|s| !s.ticket.is_empty()) {
            if found.contains_key(&s.ticket) {
                continue;
            }
            // Other worktrees have copies from when they branched, so the one with the most ticked is the latest.
            // Its own worktree wins a tie, then wherever its sessions work.
            let own = naming::worktree_for(&s.ticket, worktrees).map(|w| w.path.as_path());
            let theirs = sessions.iter().filter(|o| o.ticket == s.ticket).map(|o| o.worktree.as_path());
            let named = |n: &&String| naming::leading_ticket(n).as_deref() == Some(s.ticket.as_str());
            let copies = own.into_iter().chain(theirs).chain(worktrees.iter().map(|w| w.path.as_path())).filter_map(|p| {
                let (_, names) = all.iter().find(|(w, _)| *w == p)?;
                Some(p.join(&base).join(names.iter().find(named)?))
            });
            let mut place: Option<(usize, PathBuf)> = None;
            for folder in copies {
                let ticks = self.read(&folder.join(&plan_file)).map_or(0, |p| p.phases.iter().flat_map(|p| &p.tasks).filter(|t| t.0).count());
                if place.as_ref().is_none_or(|(most, _)| ticks > *most) {
                    place = Some((ticks, folder));
                }
            }
            let place = place.map(|(_, folder)| folder);
            let there = self.main_plan(&root.path, &s.ticket);
            let Some(folder) = place.or_else(|| there.as_ref().map(|(name, _)| root.path.join(&base).join(name))) else { continue };
            let here = self.read(&folder.join(&plan_file));
            let on_main = there.as_ref().is_some_and(|(_, p)| *p != Plan::default());
            // A worktree left behind by an earlier phase is out of date, but one with more phases is new work.
            let merged = there.filter(|(_, p)| p.finished() && here.as_ref().is_none_or(|h| h.phases.len() <= p.phases.len())).map(|(_, p)| p);
            let work = Work { research: folder.join(&research_file).is_file(), folder, on_main, merged: merged.is_some(), plan: merged.or(here) };
            if work.research || work.plan.is_some() {
                found.insert(s.ticket.clone(), work);
            }
        }
        found
    }

    fn read(&mut self, file: &Path) -> Option<Plan> {
        let at = std::fs::metadata(file).ok()?.modified().ok()?;
        if let Some((_, plan)) = self.read.get(file).filter(|(t, _)| *t == at) {
            return Some(plan.clone());
        }
        let plan = Plan::read(&String::from_utf8_lossy(&std::fs::read(file).ok()?));
        self.read.insert(file.into(), (at, plan.clone()));
        Some(plan)
    }

    /// The plan on the main branch, as last fetched, with its folder's name.
    fn main_plan(&mut self, root: &Path, ticket: &str) -> Option<(String, Plan)> {
        let head = &self.main.0;
        let [base, plan_file, ..] = &self.under;
        let (name, plan) = self.main.1.iter_mut().find(|(n, _)| naming::leading_ticket(n).as_deref() == Some(ticket))?;
        if plan.is_none() {
            let text = git(root, &["show", &format!("{head}:{base}/{name}/{plan_file}")]).unwrap_or_default();
            *plan = Some(Plan::read(&String::from_utf8_lossy(&text)));
        }
        Some((name.clone(), plan.clone()?))
    }
}

impl Work {
    pub fn stage(&self, pr: Option<u64>) -> Stage {
        let Some(plan) = &self.plan else { return Stage::Researched };
        match (plan.next(), pr) {
            _ if self.merged => Stage::Merged,
            (_, Some(pr)) => Stage::Pr(pr),
            (Some(0), _) if plan.approved.is_some() && plan.phases[0].tasks.iter().all(|t| !t.0) => Stage::Ready,
            // Work that's under way was signed off, whatever the plan says.
            (Some(at), _) if plan.approved.is_some() || plan.phases.iter().flat_map(|p| &p.tasks).any(|t| t.0) => Stage::Building(at, plan.phases.len()),
            (None, _) if !plan.phases.is_empty() => Stage::Built,
            _ if plan.approved.is_some() => Stage::Ready,
            _ => Stage::SignOff,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "\
# 219: Refund emails — Plan

| | |
| --- | --- |
| Research | [research.md](research.md) |
| Status | **Approved** 2026-12-18 by Ed (self review). Amended since |

## Decisions

| Status and shape | 403 | no |

## Phases

### Phase 1: Send an `email` — *soon*

- [x] Write the **email**
  - [x] In both languages

**Checks**
- Automated: `dotnet test`: passes ✅ 4 passed
- Automated: a script:
  ```bash
  # - [ ] not a task
  ```
  Passing: 200. ✅ 200
- Manual: read it

#### Notes
- nothing

### Phase 1b: Links

- [x] Add them
- [ ] Test [them](x.md)

**Checks**
- one ❌ broken

## Changes during implementation

- 2026-12-19: Sent later. **Agreed with Ed**
  - why
";

    #[test]
    fn reads_plans() {
        let p = Plan::read(TEXT);
        assert_eq!(p.approved.as_deref(), Some("2026-12-18 by Ed (self review)"));
        assert_eq!(p.phases.iter().map(|p| (p.id.as_str(), p.name.as_str(), p.done())).collect::<Vec<_>>(), [("1", "Send an email — *soon*", true), ("1b", "Links", false)]);
        assert_eq!(p.phases[0].checks.iter().map(|c| c.passed).collect::<Vec<_>>(), [Some(true), Some(true), None]);
        assert_eq!((p.phases[0].checks[0].text.as_str(), p.phases[0].checks[0].result.as_str()), ("Automated: dotnet test: passes", "4 passed"));
        assert_eq!(p.phases[1].tasks[1], (false, "Test them".into()));
        assert_eq!(p.phases[1].checks[0].passed, Some(false));
        assert_eq!(p.changes, ["2026-12-19: Sent later. Agreed with Ed"]);
        assert_eq!(p.next(), Some(1));
        assert_eq!(Plan::read("").next(), None);
    }

    #[test]
    fn takes_the_latest_copy() {
        let dir = std::env::temp_dir().join(format!("coded-plans-{}", std::process::id()));
        let tree = |name: &str| Worktree { path: dir.join(name), branch: name.into() };
        // The ticket's own worktree is behind the main folder, and another is older still.
        let trees = [tree("main"), tree("219-emails"), tree("7-other")];
        for (w, text) in trees.iter().zip([TEXT.to_string(), TEXT.replacen("[x]", "[ ]", 1), TEXT.replace("[x]", "[ ]")]) {
            let folder = w.path.join("docs/work/219-refund-emails");
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join("plan.md"), text).unwrap();
        }
        let session = |ticket: &str| Session {
            id: "a".into(), title: "t".into(), ticket: ticket.into(), about: String::new(), kind: None, archived: false,
            start_dir: dir.clone(), worktree: trees[1].path.clone(), last_active: 0, said: None, asked: None,
        };
        let sessions = [session("219"), session("220"), session("")];
        let found = Tracker::default().look(&trees, &sessions);
        assert_eq!(found.len(), 1);
        assert!(found["219"].folder.starts_with(&trees[0].path) && !found["219"].merged);
        // On a tie, its own.
        std::fs::write(trees[1].path.join("docs/work/219-refund-emails/plan.md"), TEXT).unwrap();
        assert!(Tracker::default().look(&trees, &sessions)["219"].folder.starts_with(&trees[1].path));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn knows_the_stage() {
        let work = |text: &str| Work { folder: "a".into(), research: true, plan: Some(Plan::read(text)), on_main: false, merged: false };
        assert_eq!(work(TEXT).stage(None), Stage::Building(1, 2));
        assert_eq!(work(&TEXT.replace("[x]", "[ ]")).stage(None), Stage::Ready);
        assert_eq!(work(&TEXT.replace("[ ]", "[x]")).stage(None), Stage::Built);
        assert_eq!(work(&TEXT.replace("[ ]", "[x]")).stage(Some(4)), Stage::Pr(4));
        let draft = TEXT.replace("[x]", "[ ]").replace("**Approved** 2", "**Draft**. When signed off: **Approved** 2");
        assert_eq!(work(&draft).stage(None), Stage::SignOff);
        assert_eq!(status("| Status | Approved By Ed 08-12-26|", "Approved"), Some("by Ed 08-12-26".into()));
        assert_eq!(Work { plan: None, ..work("") }.stage(None), Stage::Researched);
    }
}
