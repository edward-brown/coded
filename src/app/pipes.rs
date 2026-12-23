//! The pipelines side of the app: the runs, the one you're on, and answering its approvals.
use super::*;
use crate::pipes::{self, Build, Inside, Log, Mark, Pipeline, Run, Stage, State, Step};
use std::collections::HashSet;
use std::sync::{Arc, Mutex};

#[derive(PartialEq, Clone, Copy, Debug, Default)]
pub enum PipeTab {
    #[default]
    Stages,
    Log,
    Inside,
}

/// A stage you can approve or reject.
#[derive(Clone, Debug)]
pub struct Item {
    pub key: String,
    pub name: String,
    pub since: i64,
    pub ticked: bool,
    approvals: Vec<String>,
}

pub struct Approve {
    pub run: Run,
    pub items: Vec<Item>,
    pub at: usize,
    pub comment: String,
    pub typing: bool,
    /// Asking you to confirm: true to approve, false to reject.
    pub asking: Option<bool>,
    pub sending: bool,
}

pub enum PipeNews {
    Overview(Result<Overview, String>),
    Runs(u64, Result<Vec<Run>, String>),
    Stages(u64, Result<Vec<Stage>, String>),
    Build(u64, Result<Build, String>),
    Log(u64, u64, Result<Log, String>),
    /// What a run would change on one stage, or since the last good run. `None` if there's nothing to
    /// compare with.
    Inside(u64, Option<String>, Result<Option<Inside>, String>),
    Answered { run: u64, approve: bool, done: Vec<String>, problem: Option<String> },
}

pub struct Overview {
    pub pipelines: Vec<Pipeline>,
    pub recent: Vec<Run>,
    /// The stages of every run that hasn't finished.
    pub live: Vec<(u64, Vec<Stage>)>,
}

pub enum PipeJob {
    Overview,
    Runs(u64),
    Open(Run),
    Log(u64, u64),
    Inside { run: Run, key: Option<String>, earlier: Vec<Run> },
}

/// A row of the log.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LogRow {
    Job(usize),
    Step(usize),
    Line(usize, usize),
    /// Stands in for a log that isn't here.
    Missing(usize),
}

#[derive(Default)]
pub struct Pipes {
    pub on: bool,
    pub list: Option<Vec<Pipeline>>,
    pub problem: Option<String>,
    /// The latest runs of every pipeline.
    pub recent: Vec<Run>,
    /// Runs that hadn't finished when last asked.
    pub live: HashSet<u64>,
    pub selected: Option<u64>,
    pub runs: HashMap<u64, Vec<Run>>,
    pub run: Option<u64>,
    pub stages: HashMap<u64, Vec<Stage>>,
    pub builds: HashMap<u64, Build>,
    pub problems: HashMap<u64, String>,
    pub logs: HashMap<(u64, u64), Result<Log, String>>,
    pub inside: HashMap<(u64, Option<String>), Result<Option<Inside>, String>>,
    pub tab: PipeTab,
    /// Which stage you're on.
    pub stage: usize,
    /// You've picked it, so a refresh mustn't move you.
    picked: bool,
    /// Which row of the log you're on.
    pub row: usize,
    /// Steps whose logs are open.
    pub opened: HashSet<String>,
    pub scroll: usize,
    pub list_scroll: usize,
    pub run_scroll: usize,
    /// Bring the run into view at the next drawing.
    pub follow_run: bool,
    pub(super) jobs: Option<(Sender<PipeJob>, Sender<PipeJob>)>,
    pub(super) asked: Option<Instant>,
    opened_at: Option<Instant>,
    /// Approvals you've been told about.
    told: Option<HashSet<String>>,
}

/// How many earlier runs to look through for what's on an environment.
const LOOK_BACK: usize = 12;

impl Pipes {
    pub fn runs(&self) -> &[Run] {
        self.selected.and_then(|p| self.runs.get(&p)).map_or(&[], Vec::as_slice)
    }

    pub fn current(&self) -> Option<&Run> {
        self.runs().iter().find(|r| Some(r.id) == self.run)
    }

    pub fn stages(&self) -> &[Stage] {
        self.run.and_then(|r| self.stages.get(&r)).map_or(&[], Vec::as_slice)
    }

    pub fn current_stage(&self) -> Option<&Stage> {
        self.stages().get(self.stage)
    }

    /// How many of a run's stages are waiting for you.
    pub fn for_you(&self, run: u64) -> usize {
        let stages = self.stages.get(&run).filter(|_| self.live.contains(&run));
        stages.map_or(0, |all| all.iter().filter(|s| s.for_you() > 0).count())
    }

    pub fn all_for_you(&self) -> usize {
        self.live.iter().map(|r| self.for_you(*r)).sum()
    }

    pub fn last_run(&self, pipeline: u64) -> Option<&Run> {
        self.recent.iter().find(|r| r.pipeline == pipeline)
    }

    /// What to show for a run: waiting for you matters more than running.
    pub fn state(&self, run: &Run) -> State {
        if run.state == State::Running && self.for_you(run.id) > 0 { State::Waiting } else { run.state }
    }

    /// Any run of a pipeline that needs you, or else its latest.
    pub fn pipeline_state(&self, pipeline: u64) -> Option<State> {
        let waiting = self.recent.iter().any(|r| r.pipeline == pipeline && self.for_you(r.id) > 0);
        if waiting { Some(State::Waiting) } else { self.last_run(pipeline).map(|r| self.state(r)) }
    }

    pub fn log_rows(&self) -> Vec<LogRow> {
        let (Some(run), Some(stage)) = (self.run, self.current_stage()) else { return vec![] };
        let mut rows = Vec::new();
        let several = stage.steps.windows(2).any(|w| w[0].job != w[1].job);
        for (i, s) in stage.steps.iter().enumerate() {
            if several && (i == 0 || stage.steps[i - 1].job != s.job) {
                rows.push(LogRow::Job(i));
            }
            rows.push(LogRow::Step(i));
            if self.opened.contains(&s.id) {
                match s.log.and_then(|l| self.logs.get(&(run, l))) {
                    Some(Ok(lines)) if !lines.is_empty() => rows.extend((0..lines.len()).map(|n| LogRow::Line(i, n))),
                    _ => rows.push(LogRow::Missing(i)),
                }
            }
        }
        rows
    }

    pub fn line(&self, step: usize, line: usize) -> Option<&(Mark, String)> {
        let log = self.current_stage()?.steps.get(step)?.log?;
        self.logs.get(&(self.run?, log))?.as_ref().ok()?.get(line)
    }

    pub fn moving(&self) -> bool {
        self.recent.iter().chain(self.runs()).any(|r| r.state == State::Running)
    }
}

impl App {
    pub(super) fn show_pipes(&mut self) {
        if self.prs.remote.is_none() {
            return self.say("Pipelines need a repository whose origin is in Azure DevOps.");
        }
        self.leave_prs();
        (self.items.on, self.aws.on) = (false, false);
        self.pipes.on = true;
        self.focus = Focus::Main;
        if self.pipes.asked.is_none_or(|t| t.elapsed() > Duration::from_secs(30)) {
            self.refresh_pipes();
        }
        if self.pipes.selected.is_none() {
            self.first_pipeline();
        }
    }

    /// Leaves tickets too, as whatever comes next is on show in place of either.
    pub(super) fn leave_pipes(&mut self) {
        (self.pipes.on, self.items.on, self.aws.on) = (false, false, false);
    }

    fn ask_pipes(&self, job: PipeJob) {
        if let Some((quick, slow)) = &self.pipes.jobs {
            let to = if matches!(job, PipeJob::Inside { .. }) { slow } else { quick };
            let _ = to.send(job);
        }
    }

    pub(super) fn refresh_pipes(&mut self) {
        self.pipes.asked = Some(Instant::now());
        self.ask_pipes(PipeJob::Overview);
        if let Some(p) = self.pipes.selected.filter(|_| self.pipes.on) {
            self.ask_pipes(PipeJob::Runs(p));
        }
    }

    /// Starts on whichever needs you, or else the one that ran last.
    fn first_pipeline(&mut self) {
        let p = &self.pipes;
        let known = |id: &u64| p.list.iter().flatten().any(|l| l.id == *id);
        let waiting = p.recent.iter().find(|r| p.for_you(r.id) > 0).map(|r| r.pipeline);
        let latest = p.recent.iter().map(|r| r.pipeline).find(known);
        let first = waiting.filter(known).or(latest).or_else(|| Some(p.list.as_ref()?.first()?.id));
        if let Some(id) = first {
            self.select_pipeline(id);
        }
    }

    pub fn select_pipeline(&mut self, id: u64) {
        self.pipes.selected = Some(id);
        self.pipes.run_scroll = 0;
        // Until the full list arrives, the latest ones will do.
        let recent: Vec<Run> = self.pipes.recent.iter().filter(|r| r.pipeline == id).cloned().collect();
        self.pipes.runs.entry(id).or_insert(recent);
        self.ask_pipes(PipeJob::Runs(id));
        let p = &self.pipes;
        let run = p.runs().iter().find(|r| p.for_you(r.id) > 0).or(p.runs().first()).map(|r| r.id);
        self.select_run(run);
    }

    pub fn select_run(&mut self, id: Option<u64>) {
        let p = &mut self.pipes;
        (p.run, p.tab, p.scroll, p.picked) = (id, PipeTab::Stages, 0, false);
        p.follow_run = true;
        self.pick_stage();
        self.open_run();
    }

    /// Goes to the stage that matters most, unless you've picked one.
    fn pick_stage(&mut self) {
        let p = &mut self.pipes;
        if p.picked {
            p.stage = p.stage.min(p.stages().len().saturating_sub(1));
            return;
        }
        let first = |want: &dyn Fn(&Stage) -> bool| p.stages().iter().position(want);
        let at = first(&|s| s.for_you() > 0).or_else(|| first(&|s| s.state == State::Failed)).or_else(|| first(&|s| s.state == State::Running));
        p.stage = at.unwrap_or(0);
    }

    fn open_run(&mut self) {
        self.pipes.opened_at = Some(Instant::now());
        if let Some(run) = self.pipes.current().cloned() {
            self.ask_pipes(PipeJob::Open(run));
        }
    }

    pub(super) fn tick_pipes(&mut self) {
        let every = Duration::from_secs(if self.pipes.on && self.focused { 60 } else { 120 });
        // Nothing is asked for until you've been here once.
        if self.pipes.asked.is_some_and(|t| t.elapsed() > every) {
            self.refresh_pipes();
        }
        let going = self.pipes.current().is_some_and(|r| r.state == State::Running);
        if self.pipes.on && self.focused && going && self.pipes.opened_at.is_none_or(|t| t.elapsed() > Duration::from_secs(10)) {
            self.open_run();
        }
    }

    pub(super) fn pipe_news(&mut self, news: PipeNews) {
        match news {
            PipeNews::Overview(Err(e)) => {
                if self.pipes.list.is_some() && self.pipes.on {
                    self.say(format!("Couldn't refresh pipelines: {e}"));
                }
                self.pipes.problem = Some(e);
            }
            PipeNews::Overview(Ok(o)) => {
                self.pipes.problem = None;
                self.pipes.list = Some(o.pipelines);
                self.pipes.recent = o.recent;
                self.pipes.live = o.live.iter().map(|(id, _)| *id).collect();
                self.pipes.stages.extend(o.live);
                self.tell_of_approvals();
                if self.pipes.on && self.pipes.selected.is_none() {
                    self.first_pipeline();
                }
                self.pick_stage();
            }
            PipeNews::Runs(id, Ok(runs)) => {
                self.pipes.runs.insert(id, runs);
                if self.pipes.selected == Some(id) && self.pipes.current().is_none() {
                    let first = self.pipes.runs().first().map(|r| r.id);
                    self.select_run(first);
                }
            }
            PipeNews::Runs(_, Err(e)) => self.say(format!("Couldn't get the runs: {e}")),
            PipeNews::Stages(id, Ok(stages)) => {
                self.pipes.problems.remove(&id);
                let going = |s: &Stage| matches!(s.state, State::Running | State::Waiting | State::NotStarted);
                if stages.iter().any(going) && self.pipes.runs.values().flatten().any(|r| r.id == id && r.state == State::Running) {
                    self.pipes.live.insert(id);
                }
                self.pipes.stages.insert(id, stages);
                if self.pipes.run == Some(id) {
                    self.pick_stage();
                }
            }
            PipeNews::Stages(id, Err(e)) => drop(self.pipes.problems.insert(id, e)),
            PipeNews::Build(id, Ok(b)) => drop(self.pipes.builds.insert(id, b)),
            // The stages are the main thing, and comparing says what went wrong.
            PipeNews::Build(_, Err(_)) => {}
            PipeNews::Log(run, log, lines) => {
                self.pipes.logs.insert((run, log), lines);
                if self.pipes.run == Some(run) && self.pipes.tab == PipeTab::Log && self.pipes.row == 0 {
                    self.next_error(true, true);
                }
            }
            PipeNews::Inside(run, key, i) => drop(self.pipes.inside.insert((run, key), i)),
            PipeNews::Answered { run, approve, done, problem } => {
                if matches!(self.dialog, Some(Dialog::Approve(_))) {
                    self.dialog = None;
                }
                let did = if approve { "Approved" } else { "Rejected" };
                self.say(match (done.is_empty(), problem) {
                    (_, None) => format!("{did} {}.", done.join(" and ")),
                    (true, Some(e)) => format!("That didn't go through: {e}"),
                    (false, Some(e)) => format!("{did} {}, then stopped: {e}", done.join(" and ")),
                });
                if self.pipes.run == Some(run) {
                    self.open_run();
                }
                self.pipes.asked = Some(Instant::now());
                self.ask_pipes(PipeJob::Overview);
            }
        }
    }

    /// Notifies you of approvals that weren't there last time.
    fn tell_of_approvals(&mut self) {
        let p = &self.pipes;
        let mut now = HashSet::new();
        let mut new = Vec::new();
        for (run, s) in p.live.iter().filter_map(|r| Some((r, p.stages.get(r)?))).flat_map(|(r, all)| all.iter().map(move |s| (r, s))) {
            for a in s.approvals.iter().filter(|a| a.yours == Some(true)) {
                now.insert(a.id.clone());
                if p.told.as_ref().is_some_and(|t| !t.contains(&a.id)) {
                    new.push((*run, s.name.clone()));
                }
            }
        }
        let looking = self.focused && p.on;
        if set::get().on(Id::Alerts) && set::get().on(Id::Approvals) && !looking && let Some((run, stage)) = new.first() {
            let number = p.recent.iter().find(|r| r.id == *run).map_or(String::new(), |r| r.number.clone());
            let more = if new.len() > 1 { format!(" and {} more", new.len() - 1) } else { String::new() };
            alerts::notify(&format!("{stage}{more}"), &format!("Run {number} needs your approval"));
        }
        self.pipes.told = Some(now);
    }

    pub fn show_pipe_tab(&mut self, tab: PipeTab) {
        self.pipes.tab = tab;
        self.pipes.scroll = 0;
        match tab {
            PipeTab::Stages => {}
            PipeTab::Log => self.open_log(),
            PipeTab::Inside => self.compare(None),
        }
    }

    /// Opens the stage's log at the step that failed, or the one that's running.
    fn open_log(&mut self) {
        (self.pipes.row, self.pipes.picked) = (0, true);
        self.pipes.opened.clear();
        let Some(stage) = self.pipes.current_stage() else { return };
        let step = |want| stage.steps.iter().find(|s| s.state == want);
        if let Some(s) = step(State::Failed).or_else(|| step(State::Running)).cloned() {
            self.open_step(&s);
            self.next_error(true, true);
        }
    }

    fn open_step(&mut self, s: &Step) {
        self.pipes.opened.insert(s.id.clone());
        if let (Some(run), Some(log)) = (self.pipes.run, s.log)
            && !matches!(self.pipes.logs.get(&(run, log)), Some(Ok(_)))
        {
            self.ask_pipes(PipeJob::Log(run, log));
        }
    }

    fn toggle_step(&mut self) {
        let rows = self.pipes.log_rows();
        let Some(LogRow::Job(i) | LogRow::Step(i) | LogRow::Line(i, _) | LogRow::Missing(i)) = rows.get(self.pipes.row).copied() else { return };
        let Some(s) = self.pipes.current_stage().and_then(|s| s.steps.get(i)).cloned() else { return };
        if self.pipes.opened.remove(&s.id) {
            self.pipes.row = rows.iter().position(|r| *r == LogRow::Step(i)).unwrap_or(0);
        } else {
            self.open_step(&s);
        }
    }

    fn next_error(&mut self, forward: bool, quiet: bool) {
        let rows = self.pipes.log_rows();
        let at = self.pipes.row;
        let is = |i: &usize| matches!(rows[*i], LogRow::Line(s, n) if self.pipes.line(s, n).is_some_and(|l| l.0 == Mark::Error));
        let found = if forward { (at + 1..rows.len()).find(is) } else { (0..at.min(rows.len())).rev().find(is) };
        match found {
            Some(i) => self.pipes.row = i,
            None if !quiet => self.say("There are no more errors in the steps you have open."),
            None => {}
        }
    }

    /// Works out what the run changes, on one stage or since the last good run.
    fn compare(&mut self, key: Option<String>) {
        let Some(run) = self.pipes.current().cloned() else { return };
        if matches!(self.pipes.inside.get(&(run.id, key.clone())), Some(Ok(_))) {
            return;
        }
        let earlier = self.pipes.runs().iter().filter(|r| r.id < run.id).take(LOOK_BACK).cloned().collect();
        self.pipes.inside.remove(&(run.id, key.clone()));
        self.ask_pipes(PipeJob::Inside { run, key, earlier });
    }

    /// Clicking the row you're on opens its log.
    pub(super) fn pipe_mouse(&mut self, at: ratatui::layout::Position, click: bool, wheel: isize) {
        let Areas { sessions, files, main, .. } = self.areas;
        if sessions.contains(at) {
            self.pipes.list_scroll = self.pipes.list_scroll.saturating_add_signed(wheel);
            let row = self.pipes.list_scroll + (at.y - sessions.y) as usize;
            if click && let Some(id) = self.pipes.list.as_ref().and_then(|l| l.get(row)).map(|p| p.id) {
                self.select_pipeline(id);
            }
        } else if files.contains(at) {
            self.pipes.run_scroll = self.pipes.run_scroll.saturating_add_signed(wheel);
            let row = self.pipes.run_scroll + (at.y - files.y) as usize;
            if click && let Some(id) = self.pipes.runs().get(row).map(|r| r.id) {
                self.select_run(Some(id));
            }
        } else if main.contains(at) {
            let row = self.pipes.scroll + (at.y - main.y) as usize;
            match self.pipes.tab {
                PipeTab::Stages if click => {
                    let Some(i) = row.checked_sub(crate::ui::STAGES_FROM).filter(|i| *i < self.pipes.stages().len()) else { return };
                    if self.pipes.stage == i && self.pipes.picked {
                        return self.show_pipe_tab(PipeTab::Log);
                    }
                    (self.pipes.stage, self.pipes.picked) = (i, true);
                }
                PipeTab::Log if click => {
                    let rows = self.pipes.log_rows();
                    if row < rows.len() {
                        self.pipes.row = row;
                        if matches!(rows[row], LogRow::Step(_)) {
                            self.toggle_step();
                        }
                    }
                }
                PipeTab::Log => self.move_row(wheel),
                _ => self.pipes.scroll = self.pipes.scroll.saturating_add_signed(wheel),
            }
        }
    }

    fn move_row(&mut self, by: isize) {
        let last = self.pipes.log_rows().len().saturating_sub(1);
        self.pipes.row = self.pipes.row.saturating_add_signed(by).min(last);
    }

    fn move_by(&mut self, by: isize) {
        match self.pipes.tab {
            PipeTab::Stages => {
                let last = self.pipes.stages().len().saturating_sub(1);
                (self.pipes.stage, self.pipes.picked) = (self.pipes.stage.saturating_add_signed(by).min(last), true);
            }
            PipeTab::Log => self.move_row(by),
            PipeTab::Inside => self.pipes.scroll = self.pipes.scroll.saturating_add_signed(by),
        }
    }

    fn step_run(&mut self, by: isize) {
        let runs = self.pipes.runs();
        let at = runs.iter().position(|r| Some(r.id) == self.pipes.run).unwrap_or(0);
        let to = at.saturating_add_signed(by).min(runs.len().saturating_sub(1));
        if to != at {
            let id = runs[to].id;
            self.select_run(Some(id));
        }
    }

    fn step_pipeline(&mut self, by: isize) {
        let Some(list) = &self.pipes.list else { return };
        let at = list.iter().position(|p| Some(p.id) == self.pipes.selected).unwrap_or(0);
        let to = at.saturating_add_signed(by).min(list.len().saturating_sub(1));
        if to != at {
            let id = list[to].id;
            self.select_pipeline(id);
        }
    }

    pub(super) fn pipe_key(&mut self, k: KeyEvent) {
        let page = self.areas.main.height.max(2) as isize - 1;
        let on_log = self.pipes.tab == PipeTab::Log;
        match k.code {
            KeyCode::Up | KeyCode::Char('k') => self.move_by(-1),
            KeyCode::Down | KeyCode::Char('j') => self.move_by(1),
            KeyCode::PageUp | KeyCode::Char('b') => self.move_by(-page),
            KeyCode::PageDown | KeyCode::Char(' ') => self.move_by(page),
            KeyCode::Home | KeyCode::Char('g') => self.move_by(isize::MIN / 2),
            KeyCode::End | KeyCode::Char('G') => self.move_by(isize::MAX / 2),
            KeyCode::Char(']') => self.step_run(1),
            KeyCode::Char('[') => self.step_run(-1),
            KeyCode::Char('}') => self.step_pipeline(1),
            KeyCode::Char('{') => self.step_pipeline(-1),
            KeyCode::Tab => self.show_pipe_tab(match self.pipes.tab {
                PipeTab::Stages => PipeTab::Log,
                PipeTab::Log => PipeTab::Inside,
                PipeTab::Inside => PipeTab::Stages,
            }),
            KeyCode::BackTab => self.show_pipe_tab(match self.pipes.tab {
                PipeTab::Stages => PipeTab::Inside,
                PipeTab::Log => PipeTab::Stages,
                PipeTab::Inside => PipeTab::Log,
            }),
            KeyCode::Enter if on_log => self.toggle_step(),
            KeyCode::Enter if self.pipes.tab == PipeTab::Stages => self.show_pipe_tab(PipeTab::Log),
            KeyCode::Char('n') if on_log => self.next_error(true, false),
            KeyCode::Char('N') if on_log => self.next_error(false, false),
            KeyCode::Char('A') => self.start_approving(),
            KeyCode::Char('c') => self.ask_why(),
            KeyCode::Char('R') => {
                self.refresh_pipes();
                self.open_run();
                self.say("Refreshing");
            }
            KeyCode::Char('w') => {
                if let (Some(r), Some(run)) = (&self.prs.remote, self.pipes.run) {
                    alerts::open_web(&r.run_address(run));
                }
            }
            KeyCode::Esc if self.pipes.tab != PipeTab::Stages => self.show_pipe_tab(PipeTab::Stages),
            KeyCode::Esc => self.leave_pipes(),
            _ => {}
        }
    }

    pub(super) fn start_approving(&mut self) {
        let Some(run) = self.pipes.current().cloned() else { return };
        let on = self.pipes.current_stage().map(|s| s.key.clone());
        let mine = self.pipes.stages().iter().filter(|s| s.for_you() > 0);
        let item = |s: &Stage| Item {
            key: s.key.clone(),
            name: s.name.clone(),
            since: s.approvals.iter().map(|a| a.since).max().unwrap_or(0),
            ticked: Some(&s.key) == on.as_ref(),
            approvals: s.approvals.iter().filter(|a| a.yours != Some(false)).map(|a| a.id.clone()).collect(),
        };
        let items: Vec<Item> = mine.map(item).collect();
        if items.is_empty() {
            return self.say("Nothing in this run is waiting for you.");
        }
        for i in &items {
            self.compare(Some(i.key.clone()));
        }
        let at = items.iter().position(|i| i.ticked).unwrap_or(0);
        self.dialog = Some(Dialog::Approve(Approve { run, items, at, comment: String::new(), typing: false, asking: None, sending: false }));
    }

    /// Keys for the approval window. True if it's dealt with, so Esc doesn't close the window.
    pub(super) fn approve_key(&mut self, k: KeyEvent) -> bool {
        let Some(Dialog::Approve(a)) = &mut self.dialog else { return false };
        if a.typing {
            match k.code {
                KeyCode::Enter | KeyCode::Esc => a.typing = false,
                KeyCode::Backspace => drop(a.comment.pop()),
                KeyCode::Char(c) => a.comment.push(c),
                _ => {}
            }
            return true;
        }
        match (k.code, a.asking) {
            _ if a.sending => return k.code != KeyCode::Esc,
            (KeyCode::Char('y'), Some(approve)) => {
                a.sending = true;
                let ticked: Vec<Item> = a.items.iter().filter(|i| i.ticked).cloned().collect();
                let (run, comment) = (a.run.id, a.comment.trim().to_string());
                self.send_answers(run, ticked, approve, comment);
            }
            (KeyCode::Char('n') | KeyCode::Esc, Some(_)) => a.asking = None,
            (_, Some(_)) => {}
            (KeyCode::Up | KeyCode::Char('k'), _) => a.at = a.at.saturating_sub(1),
            (KeyCode::Down | KeyCode::Char('j'), _) => a.at = (a.at + 1).min(a.items.len() - 1),
            (KeyCode::Char(' '), _) => a.items[a.at].ticked ^= true,
            (KeyCode::Char('c'), _) => a.typing = true,
            (KeyCode::Enter | KeyCode::Char('X'), _) if !a.items.iter().any(|i| i.ticked) => self.say("Tick at least one first, with Space."),
            (KeyCode::Enter, _) => a.asking = Some(true),
            (KeyCode::Char('X'), _) => a.asking = Some(false),
            (KeyCode::Esc, _) => return false,
            _ => {}
        }
        true
    }

    /// One at a time, stopping at the first that fails. Nothing is tried twice.
    fn send_answers(&self, run: u64, items: Vec<Item>, approve: bool, comment: String) {
        // Tests have nobody to send to.
        let (Some(remote), Some(_)) = (self.prs.remote.clone(), &self.pipes.jobs) else { return };
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let (mut done, mut problem) = (Vec::new(), None);
            for i in items {
                let sent = i.approvals.iter().try_for_each(|a| pipes::answer(&remote, a, approve, &comment));
                if let Err(e) = sent {
                    problem = Some(format!("{}: {e:#}", i.name));
                    break;
                }
                done.push(i.name);
            }
            let _ = tx.send(Msg::Pipes(PipeNews::Answered { run, approve, done, problem }));
        });
    }

    /// Starts a session with the end of the log in its prompt, for you to send.
    fn ask_why(&mut self) {
        let (Some(run), Some(stage)) = (self.pipes.current().cloned(), self.pipes.current_stage().cloned()) else { return };
        let failed = stage.steps.iter().find(|s| s.state == State::Failed);
        let Some(step) = failed.cloned() else { return self.say("Pick a stage that failed first.") };
        let lines = step.log.and_then(|l| self.pipes.logs.get(&(run.id, l))).and_then(|l| l.as_ref().ok());
        let Some(lines) = lines else {
            self.show_pipe_tab(PipeTab::Log);
            return self.say("Getting the log. Press c again once it's here.");
        };
        let pipeline = self.pipes.list.iter().flatten().find(|p| p.id == run.pipeline).map_or(String::new(), |p| p.name.clone());
        let text = why_request(&pipeline, &run, &stage, &step, lines);
        self.start_with(format!("Run {} - {} - Why it failed", run.number, stage.name), text, "The log goes in Claude's prompt. Press Enter there to send it.");
    }

    /// Starts a session in the main folder with this in its prompt, for you to send.
    pub(super) fn start_with(&mut self, title: String, text: String, say: &str) {
        let (id, dir) = (uuid(), self.root.clone());
        let args = vec!["--session-id".to_string(), id.clone(), "--name".into(), title.clone()];
        let s = Session {
            id: id.clone(),
            title,
            ticket: String::new(),
            about: String::new(),
            kind: None,
            archived: false,
            start_dir: dir.clone(),
            worktree: dir.clone(),
            last_active: now(),
            said: None,
            asked: None,
        };
        self.fresh.push(s.clone());
        self.sessions.insert(0, s);
        self.leave_pipes();
        self.launch(id.clone(), args, &dir);
        if self.terms.contains_key(&id) {
            self.leave_in_prompt(id.clone(), text);
            self.say(say);
        }
        self.select(id, false);
    }
}

fn why_request(pipeline: &str, run: &Run, stage: &Stage, step: &Step, lines: &Log) -> String {
    const LINES: usize = 150;
    let from = lines.len().saturating_sub(LINES);
    let log: Vec<&str> = lines[from..].iter().map(|(_, l)| l.as_str()).collect();
    format!(
        "Work out why this pipeline failed, and tell me before changing anything. Don't run, retry or approve any pipeline.\n\n\
         Pipeline: {pipeline}\nRun: {}, from {} at {}\nStage: {}\nStep: {}\n\nThe end of its log:\n\n```\n{}\n```\n",
        run.number, run.branch, run.commit, stage.name, step.name, log.join("\n")
    )
}

/// What's been worked out about runs that have finished, as that can't change.
#[derive(Default)]
struct Known {
    /// By when the run finished too, as re-running a stage starts it again.
    stages: HashMap<(u64, i64), Vec<Stage>>,
    builds: HashMap<u64, Build>,
}

type Shared = Arc<Mutex<Known>>;

fn known_stages(remote: &Remote, run: &Run, known: &Shared) -> anyhow::Result<Vec<Stage>> {
    if let Some(s) = known.lock().unwrap().stages.get(&(run.id, run.finished)) {
        return Ok(s.clone());
    }
    let s = pipes::stages(remote, run.id)?;
    if run.finished > 0 {
        known.lock().unwrap().stages.insert((run.id, run.finished), s.clone());
    }
    Ok(s)
}

fn known_build(remote: &Remote, run: &Run, known: &Shared) -> anyhow::Result<Build> {
    if let Some(b) = known.lock().unwrap().builds.get(&run.id) {
        return Ok(b.clone());
    }
    let b = pipes::build(remote, run)?;
    known.lock().unwrap().builds.insert(run.id, b.clone());
    Ok(b)
}

fn overview(remote: &Remote, known: &Shared) -> anyhow::Result<Overview> {
    let (pipelines, recent) = std::thread::scope(|s| {
        let p = s.spawn(|| pipes::pipelines(remote));
        (p.join().unwrap(), pipes::runs(remote, None))
    });
    let recent = recent?;
    // Each needs asking about, so not too many.
    let going = recent.iter().filter(|r| r.state == State::Running).take(8);
    // One that can't be read shouldn't hide the rest.
    let live = going.filter_map(|r| Some((r.id, known_stages(remote, r, known).ok()?))).collect();
    Ok(Overview { pipelines: pipelines?, recent, live })
}

fn compare(root: &Path, remote: &Remote, run: &Run, key: Option<&str>, earlier: &[Run], known: &Shared) -> anyhow::Result<Option<Inside>> {
    let before = match key {
        None => earlier.iter().find(|r| matches!(r.state, State::Passed | State::Partly)),
        Some(key) => {
            let mut stages = HashMap::new();
            for r in earlier {
                stages.insert(r.id, known_stages(remote, r, known)?);
                if pipes::last_on(key, std::slice::from_ref(r), &stages).is_some() {
                    break;
                }
            }
            pipes::last_on(key, earlier, &stages)
        }
    };
    let Some(before) = before else { return Ok(None) };
    let (was, now) = (known_build(remote, before, known)?, known_build(remote, run, known)?);
    pipes::inside(root, &was, &now).map(Some)
}

/// Two workers, as comparing builds can take a while and mustn't hold up the rest.
pub(super) fn spawn_pipes(root: PathBuf, remote: Remote, tx: Sender<Msg>) -> (Sender<PipeJob>, Sender<PipeJob>) {
    let known = Shared::default();
    let worker = || {
        let (ask, rx) = channel::<PipeJob>();
        let (root, remote, tx, known) = (root.clone(), remote.clone(), tx.clone(), known.clone());
        std::thread::spawn(move || {
            let said = |e: anyhow::Error| format!("{e:#}");
            let send = |n| drop(tx.send(Msg::Pipes(n)));
            while let Ok(job) = rx.recv() {
                let mut jobs: Vec<PipeJob> = std::iter::once(job).chain(rx.try_iter()).collect();
                // Going quickly down a list only needs the last one.
                let last = |want: fn(&PipeJob) -> bool| jobs.iter().rposition(want);
                let latest = [last(|j| matches!(j, PipeJob::Overview)), last(|j| matches!(j, PipeJob::Runs(_))), last(|j| matches!(j, PipeJob::Open(_)))];
                let mut i = 0;
                jobs.retain(|j| {
                    i += 1;
                    matches!(j, PipeJob::Log(..) | PipeJob::Inside { .. }) || latest.contains(&Some(i - 1))
                });
                // What you're looking at comes before the lists.
                jobs.sort_by_key(|j| matches!(j, PipeJob::Overview));
                for job in jobs {
                    match job {
                        PipeJob::Overview => send(PipeNews::Overview(overview(&remote, &known).map_err(said))),
                        PipeJob::Runs(id) => send(PipeNews::Runs(id, pipes::runs(&remote, Some(id)).map_err(said))),
                        PipeJob::Open(run) => {
                            send(PipeNews::Stages(run.id, known_stages(&remote, &run, &known).map_err(said)));
                            send(PipeNews::Build(run.id, known_build(&remote, &run, &known).map_err(said)));
                        }
                        PipeJob::Log(run, log) => send(PipeNews::Log(run, log, pipes::log(&remote, run, log).map_err(said))),
                        PipeJob::Inside { run, key, earlier } => {
                            let i = compare(&root, &remote, &run, key.as_deref(), &earlier, &known).map_err(said);
                            send(PipeNews::Inside(run.id, key, i));
                        }
                    }
                }
            }
        });
        ask
    };
    (worker(), worker())
}
