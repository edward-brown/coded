//! The AWS side of the app: your environments, a closer look at one, its logs, and signing in.
use super::*;
use crate::aws::{self, Account, Closer, Count, Entry as LogEntry, Happening, Level, Profile, Runs, Search};
use crate::envs::{self, Env, Group, Kind as ThingKind, Part, Slot, Sorted, State as Health, Thing};
use crate::prs::has;
use std::collections::{BTreeSet, HashSet};
use std::sync::{Arc, Mutex};

pub enum AwsNews {
    Things(Account, Vec<Thing>, Vec<String>),
    Runs(Account, Result<HashMap<String, Runs>, String>),
    Closer(String, Box<Look>),
    /// Which search it was for, and the log groups that were searched.
    Logs(u64, Result<(Vec<String>, Search), String>),
    Count(u64, Result<(Vec<Count>, u64), String>),
    SignedIn(Result<(), String>),
    /// Whether each version has a ticket's work in it.
    Live(String, HashMap<String, bool>),
}

/// A closer look at one environment.
#[derive(Clone, Debug, Default)]
pub struct Look {
    /// By the name of each thing.
    pub closer: HashMap<String, Closer>,
    pub lately: Vec<Happening>,
    pub problem: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum AwsRow {
    Heading { name: String, live: bool },
    Env(String),
}

/// How far a search across every environment has got.
pub enum Everywhere {
    /// It reads a lot, so it asks first.
    Ask,
    Looking,
    Found(Vec<(String, Count)>, u64),
    Failed(String),
}

pub struct LogView {
    pub env: String,
    /// Which part of it.
    pub part: usize,
    pub errors: bool,
    pub hours: i64,
    pub query: String,
    pub typing: bool,
    /// `None` while AWS is looking.
    pub found: Option<Result<Search, String>>,
    pub at: usize,
    pub scroll: usize,
    /// Lines whose other lines are on show, by when and what they are.
    pub open: HashSet<usize>,
    pub everywhere: Option<Everywhere>,
    /// What's being looked for everywhere.
    pub words: String,
    pub every_at: usize,
    groups: Vec<String>,
    id: u64,
}

/// Something from the logs, to be put in front of Claude.
pub struct Give {
    pub title: String,
    pub text: String,
    pub hidden: usize,
    pub live: bool,
    /// The session it goes to. `None` starts one.
    pub to: Option<String>,
    /// The session you're on, if it's open.
    pub other: Option<String>,
}

/// Patterns to use, once you've said which.
pub struct Suggest {
    /// `None` while looking.
    pub parts: Option<Vec<(Part, bool)>>,
    pub groups: Vec<(Group, bool)>,
    pub at: usize,
    pub live: Option<bool>,
    pub problem: Option<String>,
    pub names: usize,
}

#[derive(Default)]
pub struct Aws {
    pub on: bool,
    pub profiles: Vec<Profile>,
    /// Picking a profile, or signing in again.
    pub choosing: bool,
    pub choice: usize,
    pub signed_out: bool,
    pub signing_in: bool,
    /// Sign in straight away if the profile you've just picked needs it.
    eager: bool,
    /// Look for patterns once you've picked a profile.
    then_suggest: bool,
    /// `None` until they've been fetched.
    pub things: Option<Vec<Thing>>,
    /// Every kind was asked for, not only those that are used.
    all_kinds: bool,
    pub sorted: Sorted,
    pub problems: Vec<String>,
    pub runs: HashMap<String, Runs>,
    pub looks: HashMap<String, Look>,
    pub selected: Option<String>,
    /// On the parts of the environment rather than the list.
    pub inside: bool,
    pub part: usize,
    pub query: String,
    pub typing: bool,
    /// Only one group.
    pub only: Option<usize>,
    pub list_scroll: usize,
    pub scroll: usize,
    pub follow: bool,
    pub drawn: Vec<AwsRow>,
    /// The part drawn on each row of the environment.
    pub drawn_parts: Vec<Option<usize>>,
    pub drawn_lines: Vec<Option<usize>>,
    pub logs: Option<LogView>,
    /// By ticket, whether each version has it.
    pub live: HashMap<String, HashMap<String, bool>>,
    asked: Option<Instant>,
    asked_runs: Option<Instant>,
    asking: bool,
    looked: Option<(String, Instant)>,
    /// Found once, as what a version was built from can't change.
    commits: Arc<Mutex<HashMap<String, Option<String>>>>,
    asked_live: Option<(String, Vec<String>)>,
    /// Absent in tests, which have nobody to ask.
    works: bool,
    next: u64,
}

const REFRESH: Duration = Duration::from_secs(60);
/// How functions have been doing costs a little to ask, and changes slowly.
const REFRESH_RUNS: Duration = Duration::from_secs(900);
pub const HOURS: [i64; 3] = [1, 24, 168];
/// As much of the logs as goes to Claude.
const GIVE_LINES: usize = 60;

pub fn hours_said(h: i64) -> &'static str {
    match h {
        1 => "last hour",
        24 => "last 24 hours",
        _ => "last 7 days",
    }
}

impl Aws {
    /// Where the profile looks, unless settings say otherwise.
    pub fn region(&self) -> Option<String> {
        let set = set::get();
        let own = Some(set.text(Id::Region)).filter(|r| !r.is_empty());
        own.or_else(|| self.profiles.iter().find(|p| Some(p.name.as_str()) == set.profile()).map(|p| p.region.clone()).filter(|r| !r.is_empty()))
    }

    pub fn env(&self, key: &str) -> Option<&Env> {
        self.sorted.envs.iter().find(|e| e.key == key)
    }

    pub fn current(&self) -> Option<&Env> {
        self.env(self.selected.as_ref()?)
    }

    pub fn thing(&self, slot: &Slot) -> Option<&Thing> {
        if let Slot::Thing(i) = slot { self.things.as_ref()?.get(*i) } else { None }
    }

    pub fn health(&self, t: &Thing) -> Health {
        t.state.max(self.runs.get(&t.name).filter(|_| t.kind == ThingKind::Lambda).map_or(Health::Good, |r| r.state()))
    }

    pub fn worst(&self, e: &Env) -> Option<(usize, Health)> {
        let each = e.parts.iter().enumerate().filter_map(|(i, s)| Some((i, self.health(self.thing(s)?))));
        // The first of the worst.
        each.fold(None, |w: Option<(usize, Health)>, n| if w.is_none_or(|w| n.1 > w.1) { Some(n) } else { w })
    }

    /// The label on what an environment runs, from the first part that has one.
    pub fn label(&self, e: &Env) -> Option<&str> {
        e.parts.iter().filter_map(|s| self.thing(s)).find(|t| t.kind != ThingKind::Database && !t.label.is_empty()).map(|t| t.label.as_str())
    }

    pub fn version(&self, e: &Env) -> String {
        self.label(e).map_or(String::new(), |l| envs::version(l).0)
    }

    /// It runs something older than most of its group.
    pub fn older(&self, e: &Env) -> bool {
        let own = self.version(e);
        let mut times: HashMap<String, usize> = HashMap::new();
        self.sorted.envs.iter().filter(|o| o.group == e.group).for_each(|o| *times.entry(self.version(o)).or_default() += 1);
        let most = times.iter().filter(|(v, _)| !v.is_empty()).max_by(|a, b| a.1.cmp(b.1).then_with(|| envs::natural(a.0, b.0)));
        most.is_some_and(|(v, n)| *n > 1 && !own.is_empty() && *n > times[&own] && envs::natural(&own, v).is_lt())
    }

    pub fn needs_a_look(&self, e: &Env) -> bool {
        self.worst(e).is_some_and(|(_, h)| h >= Health::Warn) || self.older(e)
    }

    /// The list on the left.
    pub fn rows(&self) -> Vec<AwsRow> {
        let s = set::get();
        let groups = &s.aws().groups;
        let words: Vec<String> = self.query.to_lowercase().split_whitespace().map(String::from).collect();
        let matches = |e: &&Env| {
            let group = e.group.map_or("", |g| &groups[g].name);
            let all = format!("{} {} {} {group}", e.name, e.key, self.version(e)).to_lowercase();
            words.iter().all(|w| all.contains(w)) && self.only.is_none_or(|g| e.group == Some(g))
        };
        let (mut bad, good): (Vec<&Env>, Vec<&Env>) = self.sorted.envs.iter().filter(matches).partition(|e| self.needs_a_look(e));
        bad.sort_by_key(|e| std::cmp::Reverse(self.worst(e).map(|w| w.1)));
        let mut rows = vec![];
        let heading = |name: &str, live| AwsRow::Heading { name: name.into(), live };
        if !bad.is_empty() {
            rows.push(heading("Need a look", false));
            rows.extend(bad.iter().map(|e| AwsRow::Env(e.key.clone())));
        }
        let mut last = None;
        for e in good {
            if last != Some(e.group) {
                rows.push(match e.group {
                    Some(g) => heading(&groups[g].name, groups[g].live),
                    None => heading(if groups.is_empty() { "Environments" } else { "In no group" }, false),
                });
                last = Some(e.group);
            }
            rows.push(AwsRow::Env(e.key.clone()));
        }
        rows
    }

    pub fn showing(&self) -> String {
        self.only.and_then(|g| set::get().aws().groups.get(g).map(|g| g.name.clone())).unwrap_or("All".into())
    }

    fn sort(&mut self) {
        let c = set::get();
        self.sorted = self.things.as_ref().map(|t| envs::sort_out(c.aws(), t)).unwrap_or_default();
        self.only = self.only.filter(|g| *g < c.aws().groups.len());
        if self.current().is_none() {
            (self.selected, self.inside, self.part, self.scroll) = (None, false, 0, 0);
            self.selected = self.rows().into_iter().find_map(|r| if let AwsRow::Env(k) = r { Some(k) } else { None });
            self.to_worst();
            self.follow = true;
        }
        let parts = c.aws().parts.len();
        self.part = self.part.min(parts.saturating_sub(1));
        if self.logs.as_ref().is_some_and(|l| l.part >= parts || self.env(&l.env).is_none()) {
            self.logs = None;
        }
    }

    /// Straight to whatever's wrong.
    fn to_worst(&mut self) {
        let bad = self.current().and_then(|e| self.worst(e)).filter(|(_, h)| *h >= Health::Warn);
        if let Some((part, _)) = bad.filter(|_| !self.inside) {
            self.part = part;
        }
    }

    /// You're only changing the profile.
    pub(super) fn just_profile(&mut self) {
        self.then_suggest = false;
    }

    /// Ask, even if it's just been asked.
    pub(super) fn again(&mut self) {
        (self.asking, self.asked_runs) = (false, None);
    }

    /// Things that fit nothing, of one kind or any.
    pub fn loose(&self, kind: Option<ThingKind>) -> Vec<&Thing> {
        let all = self.things.as_deref().unwrap_or_default();
        self.sorted.loose.iter().filter_map(|i| all.get(*i)).filter(|t| kind.is_none_or(|k| k == t.kind)).collect()
    }
}

impl LogView {
    /// Which search this is waiting for.
    #[cfg(test)]
    pub fn number(&self) -> u64 {
        self.id
    }

    pub fn entries(&self) -> &[LogEntry] {
        match &self.found {
            Some(Ok(s)) => &s.entries,
            _ => &[],
        }
    }
}

impl App {
    /// The tab is worth showing.
    pub fn aws_here(&self) -> bool {
        set::get().on(Id::Aws) && !set::get().aws().parts.is_empty()
    }

    pub(super) fn start_aws(&mut self) {
        self.aws.works = true;
    }

    fn account(&self) -> Option<Account> {
        let s = set::get();
        Some(Account { profile: s.profile()?.into(), region: s.text(Id::Region) })
    }

    /// Asks AWS something in the background.
    fn ask_aws(&self, ask: impl FnOnce(&Account) -> AwsNews + Send + 'static) {
        let Some(account) = self.account().filter(|_| self.aws.works) else { return };
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Aws(ask(&account)));
        });
    }

    pub(super) fn show_aws(&mut self) {
        if !self.aws_here() {
            // Where it's set up.
            return self.show_settings(Some(if set::get().on(Id::Aws) { SettingRow::Suggest } else { SettingRow::Set(Id::Aws) }));
        }
        self.leave_prs();
        self.leave_pipes();
        (self.aws.on, self.aws.typing, self.focus) = (true, false, Focus::Main);
        self.load_profiles();
        self.aws.choosing = set::get().profile().is_none();
        if self.aws.asked.is_none_or(|t| t.elapsed() > Duration::from_secs(20)) {
            self.refresh_aws(false);
        }
    }

    pub(super) fn load_profiles(&mut self) {
        // Tests put their own in.
        if self.aws.works {
            self.aws.profiles = aws::profiles();
        }
        let s = set::get();
        // The one you have, or else the first that sounds as if it can only look.
        let safe = |p: &&Profile| [&p.name, &p.role].iter().any(|n| n.to_lowercase().contains("read"));
        let all = &self.aws.profiles;
        let at = all.iter().position(|p| Some(p.name.as_str()) == s.profile()).or_else(|| all.iter().position(|p| safe(&p)));
        self.aws.choice = at.unwrap_or(0);
    }

    /// Asks for everything again. With `every`, for kinds that no part uses too, so patterns can be found for them.
    pub(super) fn refresh_aws(&mut self, every: bool) {
        if self.aws.asking || self.account().is_none() {
            return;
        }
        let used: BTreeSet<ThingKind> = set::get().aws().parts.iter().map(|p| p.kind).collect();
        let kinds = if every || used.is_empty() { ThingKind::ALL.into() } else { used };
        (self.aws.asked, self.aws.asking, self.aws.all_kinds) = (Some(Instant::now()), self.aws.works, kinds.len() == ThingKind::ALL.len());
        self.ask_aws(move |a| {
            let (things, problems) = a.things(&kinds);
            AwsNews::Things(a.clone(), things, problems)
        });
    }

    fn refresh_runs(&mut self) {
        let all = self.aws.things.as_deref().unwrap_or_default();
        let functions: BTreeSet<String> = self.aws.sorted.envs.iter().flat_map(|e| e.things(all)).filter(|t| t.kind == ThingKind::Lambda).map(|t| t.name.clone()).collect();
        if functions.is_empty() || self.aws.asked_runs.is_some_and(|t| t.elapsed() < REFRESH_RUNS) {
            return;
        }
        self.aws.asked_runs = Some(Instant::now());
        let functions: Vec<String> = functions.into_iter().collect();
        self.ask_aws(move |a| AwsNews::Runs(a.clone(), a.runs(&functions, now()).map_err(|e| format!("{e:#}"))));
    }

    /// Looks closer at the environment you're on, once you've stopped there.
    fn look_closer(&mut self) {
        let Some(e) = self.aws.current() else { return };
        let key = e.key.clone();
        let every = Duration::from_secs(60);
        if self.aws.looked.as_ref().is_some_and(|(k, t)| *k == key && t.elapsed() < every) {
            return;
        }
        let all = self.aws.things.as_deref().unwrap_or_default();
        let things: Vec<Thing> = e.things(all).cloned().collect();
        self.aws.looked = Some((key.clone(), Instant::now()));
        self.ask_aws(move |a| {
            let (closer, lately, problem) = a.closer(&things, now());
            let closer = things.iter().map(|t| t.name.clone()).zip(closer).collect();
            AwsNews::Closer(key, Box::new(Look { closer, lately, problem }))
        });
    }

    pub(super) fn tick_aws(&mut self) {
        if !self.aws.on || !self.focused || self.settings.is_some() || self.aws.choosing || self.aws.signed_out {
            return;
        }
        if self.aws.asked.is_some_and(|t| t.elapsed() > REFRESH) {
            self.refresh_aws(false);
        }
        if self.aws.logs.is_none() {
            self.look_closer();
        }
    }

    /// Settings have changed what environments are made of, or who's asking.
    pub(super) fn aws_changed(&mut self, account: bool) {
        if account {
            (self.aws.things, self.aws.asked, self.aws.asked_runs, self.aws.looked, self.aws.logs) = (None, None, None, None, None);
            (self.aws.signed_out, self.aws.asking) = (false, false);
            self.aws.problems.clear();
            self.aws.runs.clear();
            self.aws.looks.clear();
        }
        self.aws.sort();
        if !self.aws_here() {
            self.aws.on = false;
        }
        let used = set::get().aws().parts.iter().any(|p| !self.aws.things.iter().flatten().any(|t| t.kind == p.kind));
        if account || (used && !self.aws.all_kinds && self.aws.things.is_some()) {
            self.refresh_aws(self.settings.is_some());
        }
    }

    pub(super) fn aws_news(&mut self, news: AwsNews) {
        match news {
            AwsNews::Things(a, ..) | AwsNews::Runs(a, _) if Some(&a) != self.account().as_ref() => {}
            AwsNews::Things(_, things, problems) => {
                self.aws.asking = false;
                self.aws.signed_out = problems.iter().any(|p| aws::signed_out(p));
                if self.aws.signed_out {
                    self.load_profiles();
                    let sso = set::get().profile().is_some_and(|n| self.aws.profiles.iter().any(|p| p.name == n && p.sso));
                    if std::mem::take(&mut self.aws.eager) && sso {
                        self.sign_in();
                    }
                    self.suggestions(&problems);
                    return;
                }
                self.aws.eager = false;
                // Keep what was there if it can't be asked for just now.
                if !things.is_empty() || problems.is_empty() || self.aws.things.is_none() {
                    self.aws.things = Some(things);
                }
                self.suggestions(&problems);
                self.aws.problems = problems;
                self.aws.sort();
                self.refresh_runs();
                if let Some(t) = self.ticket.as_ref().map(|t| t.id.clone()) {
                    self.want_live(&t);
                }
            }
            AwsNews::Runs(_, Ok(runs)) => self.aws.runs = runs,
            AwsNews::Runs(_, Err(e)) => {
                if !self.aws.problems.contains(&e) {
                    self.aws.problems.push(e);
                }
            }
            AwsNews::Closer(key, look) => drop(self.aws.looks.insert(key, *look)),
            AwsNews::Logs(id, found) => {
                let Some(l) = self.aws.logs.as_mut().filter(|l| l.id == id) else { return };
                l.found = Some(found.map(|(groups, s)| {
                    l.groups = groups;
                    s
                }));
                l.open.clear();
                // The newest is what you're usually after, or the newest error.
                let all = l.entries();
                l.at = all.iter().rposition(|e| e.level == Level::Error).unwrap_or(all.len().saturating_sub(1));
                l.scroll = usize::MAX;
            }
            AwsNews::Count(id, found) => {
                let names = self.log_names();
                let Some(l) = self.aws.logs.as_mut().filter(|l| l.id == id) else { return };
                l.every_at = 0;
                l.everywhere = Some(match found {
                    Ok((all, bytes)) => {
                        // Several log groups can be one environment's.
                        let mut by: Vec<(String, Count)> = vec![];
                        for c in all {
                            let Some(e) = names.get(&(c.group.clone(), c.whose.clone())).cloned() else { continue };
                            match by.iter_mut().find(|(k, _)| *k == e) {
                                Some((_, had)) => (had.times, had.first, had.last) = (had.times + c.times, had.first.min(c.first), had.last.max(c.last)),
                                None => by.push((e, c)),
                            }
                        }
                        by.sort_by_key(|(_, c)| std::cmp::Reverse(c.times));
                        Everywhere::Found(by, bytes)
                    }
                    Err(e) => Everywhere::Failed(e),
                });
            }
            AwsNews::SignedIn(done) => {
                self.aws.signing_in = false;
                match done {
                    Ok(()) => {
                        (self.aws.signed_out, self.aws.choosing, self.aws.asking) = (false, false, false);
                        self.refresh_aws(self.settings.is_some() || matches!(self.dialog, Some(Dialog::Suggest(_))));
                    }
                    Err(e) => self.say(format!("Couldn't sign in: {e}")),
                }
            }
            AwsNews::Live(ticket, versions) => drop(self.aws.live.insert(ticket, versions)),
        }
    }

    pub(super) fn sign_in(&mut self) {
        if self.aws.signing_in {
            return self.say("Finish signing in in your browser.");
        }
        self.aws.signing_in = true;
        self.ask_aws(|a| AwsNews::SignedIn(a.sign_in().map_err(|e| format!("{e:#}"))));
    }

    /// Uses the profile you're on, and signs in if it needs it.
    fn use_choice(&mut self) {
        let Some(p) = self.aws.profiles.get(self.aws.choice).cloned() else { return };
        if set::get().profile() == Some(p.name.as_str()) {
            if !self.aws.signed_out {
                self.aws.choosing = false;
            } else if p.sso {
                self.sign_in();
            } else {
                self.refresh_aws(false);
                self.say("Sign in the way you usually do. coded is trying again.");
            }
            return;
        }
        self.pick_profile(&p.name);
    }

    pub(super) fn profiles_key(&mut self, k: KeyEvent) {
        let Some(Dialog::Profiles(at)) = &mut self.dialog else { return };
        match k.code {
            KeyCode::Up | KeyCode::Char('k') => *at = at.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => *at = (*at + 1).min(self.aws.profiles.len().saturating_sub(1)),
            KeyCode::Enter => {
                let name = self.aws.profiles.get(*at).map(|p| p.name.clone());
                self.dialog = None;
                if let Some(n) = name {
                    self.pick_profile(&n);
                    if std::mem::take(&mut self.aws.then_suggest) {
                        self.suggest_parts();
                    }
                }
            }
            _ => {}
        }
    }

    pub(super) fn pick_profile(&mut self, name: &str) {
        let mut s = (*set::get()).clone();
        match s.set_profile(name) {
            Ok(()) => {
                (self.aws.choosing, self.aws.eager) = (false, true);
                self.use_settings(s);
            }
            Err(e) => self.say(format!("{e:#}")),
        }
    }

    fn aws_step(&mut self, by: isize) {
        let rows = self.aws.rows();
        let keys: Vec<&String> = rows.iter().filter_map(|r| if let AwsRow::Env(k) = r { Some(k) } else { None }).collect();
        if keys.is_empty() {
            return;
        }
        let to = match keys.iter().position(|k| Some(*k) == self.aws.selected.as_ref()) {
            Some(at) => at.saturating_add_signed(by).min(keys.len() - 1),
            None => 0,
        };
        let key = keys[to].clone();
        self.select_env(key);
    }

    pub fn select_env(&mut self, key: String) {
        if self.aws.selected.as_ref() != Some(&key) {
            (self.aws.part, self.aws.inside, self.aws.scroll) = (0, false, 0);
        }
        (self.aws.selected, self.aws.logs, self.aws.follow) = (Some(key), None, true);
        self.aws.to_worst();
    }

    pub(super) fn aws_paste(&mut self, text: &str) {
        let text = text.trim().chars().map(|c| if c.is_control() { ' ' } else { c });
        if let Some(l) = self.aws.logs.as_mut().filter(|l| l.typing) {
            l.query.extend(text);
        } else if self.aws.typing {
            self.aws.query.extend(text);
        }
    }

    pub(super) fn aws_key(&mut self, k: KeyEvent) {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        if self.aws.choosing || self.aws.signed_out {
            let last = self.aws.profiles.len().saturating_sub(1);
            match k.code {
                KeyCode::Up | KeyCode::Char('k') => self.aws.choice = self.aws.choice.saturating_sub(1),
                KeyCode::Down | KeyCode::Char('j') => self.aws.choice = (self.aws.choice + 1).min(last),
                KeyCode::Enter => self.use_choice(),
                KeyCode::Char('R') => {
                    self.load_profiles();
                    self.aws.asking = false;
                    self.refresh_aws(false);
                }
                KeyCode::Esc if self.aws.choosing && !self.aws.signed_out && set::get().profile().is_some() => self.aws.choosing = false,
                KeyCode::Esc => self.aws.on = false,
                _ => {}
            }
            return;
        }
        if self.aws.logs.is_some() {
            return self.log_key(k);
        }
        if self.aws.typing {
            match k.code {
                KeyCode::Enter | KeyCode::Down => self.aws.typing = false,
                KeyCode::Esc => (self.aws.typing, self.aws.query) = (false, String::new()),
                KeyCode::Backspace => drop(self.aws.query.pop()),
                KeyCode::Char('u') if ctrl => self.aws.query.clear(),
                KeyCode::Char(c) if !ctrl => self.aws.query.push(c),
                _ => {}
            }
            // On something that's still there.
            let rows = self.aws.rows();
            if !rows.iter().any(|r| matches!(r, AwsRow::Env(k) if Some(k) == self.aws.selected.as_ref())) {
                self.aws_step(0);
            }
            return;
        }
        let parts = self.aws.current().map_or(0, |e| e.parts.len());
        let page = self.areas.main.height.max(2) as isize - 1;
        match k.code {
            KeyCode::Up | KeyCode::Char('k') if self.aws.inside => self.aws.part = self.aws.part.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') if self.aws.inside => self.aws.part = (self.aws.part + 1).min(parts.saturating_sub(1)),
            KeyCode::Up | KeyCode::Char('k') => self.aws_step(-1),
            KeyCode::Down | KeyCode::Char('j') => self.aws_step(1),
            KeyCode::PageUp => self.aws.scroll = self.aws.scroll.saturating_add_signed(-page),
            KeyCode::PageDown => self.aws.scroll = self.aws.scroll.saturating_add_signed(page),
            KeyCode::Home | KeyCode::Char('g') => self.aws_step(isize::MIN / 2),
            KeyCode::End | KeyCode::Char('G') => self.aws_step(isize::MAX / 2),
            KeyCode::Enter if self.aws.inside => self.open_logs(None),
            KeyCode::Enter => self.aws.inside = parts > 0,
            KeyCode::Char('L') => self.open_logs(None),
            KeyCode::Char('/') => (self.aws.typing, self.aws.inside) = (true, false),
            KeyCode::Char('F') => {
                let n = set::get().aws().groups.len();
                self.aws.only = match self.aws.only {
                    None if n > 0 => Some(0),
                    Some(g) if g + 1 < n => Some(g + 1),
                    _ => None,
                };
                (self.aws.selected, self.aws.list_scroll) = (None, 0);
                self.aws_step(0);
            }
            KeyCode::Char('P') => {
                self.load_profiles();
                self.aws.choosing = true;
            }
            KeyCode::Char('R') => {
                (self.aws.asked_runs, self.aws.looked, self.aws.asking) = (None, None, false);
                self.refresh_aws(false);
                self.look_closer();
                self.say("Refreshing");
            }
            KeyCode::Char('w') => {
                if let (Some(a), Some(t)) = (self.account(), self.aws.current().and_then(|e| self.aws.thing(e.parts.get(self.aws.part)?))) {
                    alerts::open_web(&a.address(&self.aws.region().unwrap_or_default(), t));
                }
            }
            KeyCode::Esc if self.aws.inside => self.aws.inside = false,
            KeyCode::Esc if !self.aws.query.is_empty() => self.aws.query.clear(),
            KeyCode::Esc => self.aws.on = false,
            _ => {}
        }
    }

    pub(super) fn aws_mouse(&mut self, at: ratatui::layout::Position, click: bool, wheel: isize) {
        let Areas { sessions, main, .. } = self.areas;
        if sessions.contains(at) {
            self.aws.list_scroll = self.aws.list_scroll.saturating_add_signed(wheel);
            if click && let Some(AwsRow::Env(k)) = self.aws.drawn.get((at.y - sessions.y) as usize).cloned() {
                self.select_env(k);
            }
        } else if main.contains(at) {
            let row = (at.y - main.y) as usize;
            if self.aws.logs.is_some() {
                if click && let Some(Some(i)) = self.aws.drawn_lines.get(row).copied() {
                    if let Some(l) = &mut self.aws.logs {
                        let on = if l.everywhere.is_some() { &mut l.every_at } else { &mut l.at };
                        let again = std::mem::replace(on, i) == i;
                        if again || l.everywhere.is_none() {
                            self.log_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
                        }
                    }
                } else if wheel != 0 {
                    self.log_step(wheel);
                }
            } else if click && let Some(Some(p)) = self.aws.drawn_parts.get(row).copied() {
                if self.aws.inside && self.aws.part == p {
                    return self.open_logs(None);
                }
                (self.aws.part, self.aws.inside) = (p, true);
            } else {
                self.aws.scroll = self.aws.scroll.saturating_add_signed(wheel);
            }
        }
    }

    /// The log groups of a part, or how the names of them start.
    fn log_place(&self, e: &Env, part: usize) -> Result<Vec<String>, String> {
        let s = set::get();
        let Some(p) = s.aws().parts.get(part) else { return Err("There's no such part.".into()) };
        if !p.logs.is_empty() {
            return Ok(envs::alternatives(&p.logs).map(|l| envs::fill(l, e)).collect());
        }
        let Some(t) = e.parts.get(part).and_then(|s| self.aws.thing(s)) else { return Err(format!("{} has no {}.", e.name, p.name)) };
        match t.kind {
            ThingKind::Lambda => Ok(vec![format!("/aws/lambda/{}", t.name)]),
            // Which files it sends depends on how it's set up.
            ThingKind::Beanstalk => Err(String::new()),
            _ => Err(format!("coded doesn't know where {}'s logs are. Settings, AWS has a place to say.", p.name)),
        }
    }

    /// Which lines in the log are this environment's.
    fn log_only(&self, e: &Env, part: usize) -> Vec<(String, String)> {
        let s = set::get();
        let only = s.aws().parts.get(part).map_or("", |p| &p.only);
        envs::fields(only).into_iter().map(|(f, v)| (f.to_string(), envs::fill(v, e))).collect()
    }

    /// Others whose lines are mixed in with this one's, with nothing to tell them apart.
    pub fn mixed_with(&self, e: &Env, part: usize) -> Vec<&Env> {
        let of = |e: &Env| self.log_place(e, part).ok().map(|g| (g, self.log_only(e, part)));
        let Some(own) = of(e) else { return vec![] };
        self.aws.sorted.envs.iter().filter(|o| o.key != e.key && of(o).as_ref() == Some(&own)).collect()
    }

    pub(super) fn open_logs(&mut self, env: Option<String>) {
        let Some(key) = env.or(self.aws.selected.clone()) else { return };
        let (errors, hours, query) = self.aws.logs.as_ref().map_or((true, HOURS[0], String::new()), |l| (l.errors, l.hours, l.query.clone()));
        let part = self.aws.part;
        self.aws.selected = Some(key.clone());
        (self.aws.inside, self.aws.follow) = (true, true);
        self.aws.logs = Some(LogView {
            env: key,
            part,
            errors,
            hours,
            query,
            typing: false,
            found: None,
            at: 0,
            scroll: 0,
            open: HashSet::new(),
            everywhere: None,
            words: String::new(),
            every_at: 0,
            groups: vec![],
            id: 0,
        });
        self.search_logs();
    }

    fn search_logs(&mut self) {
        self.aws.next += 1;
        let id = self.aws.next;
        let Some(l) = &mut self.aws.logs else { return };
        (l.id, l.found, l.at, l.everywhere) = (id, None, 0, None);
        let (errors, words, hours, part, known, env) = (l.errors, l.query.clone(), l.hours, l.part, l.groups.clone(), l.env.clone());
        let Some(e) = self.aws.env(&env).cloned() else { return };
        let place = self.log_place(&e, part);
        let start = match &place {
            Err(why) if why.is_empty() => e.parts.get(part).and_then(|s| self.aws.thing(s)).map(|t| format!("/aws/elasticbeanstalk/{}/", t.name)),
            _ => None,
        };
        if let (Err(why), None) = (&place, &start) {
            if let Some(l) = &mut self.aws.logs {
                l.found = Some(Err(why.clone()));
            }
            return;
        }
        let only = self.log_only(&e, part);
        self.ask_aws(move |a| {
            let search = || -> anyhow::Result<(Vec<String>, Search)> {
                let groups = match (place, start) {
                    (Ok(g), _) => g,
                    _ if !known.is_empty() => known,
                    (_, Some(start)) => {
                        let all = a.log_groups(&start)?;
                        if all.is_empty() {
                            anyhow::bail!("It doesn't send its logs to CloudWatch, or they're somewhere coded doesn't know. Settings, AWS has a place to say");
                        }
                        // What the app itself says matters more than the server in front of it, if they can be told apart.
                        let app: Vec<String> = all.iter().filter(|g| g.contains("stdout") || g.contains("/web") || g.contains("eventlog")).cloned().collect();
                        if app.is_empty() { all } else { app }
                    }
                    _ => vec![],
                };
                let to = now();
                let found = a.logs(&groups, &only, errors, &words, to - hours * 3600, to)?;
                Ok((groups, found))
            };
            AwsNews::Logs(id, search().map_err(|e| format!("{e:#}")))
        });
    }

    /// The field that says whose each line is, if a log group is shared.
    fn whose(&self) -> Option<String> {
        let part = set::get().aws().parts.get(self.aws.logs.as_ref()?.part)?.clone();
        envs::fields(&part.only).into_iter().find(|(_, v)| *v == "{tenant}").map(|(f, _)| f.to_string())
    }

    /// The log groups of this part in every environment, with what the field above is for each, and whose they are.
    fn log_names(&self) -> HashMap<(String, String), String> {
        let whose = self.whose().is_some();
        let Some(l) = &self.aws.logs else { return HashMap::new() };
        let of = |e: &Env| self.aws.thing(e.parts.get(l.part)?).map(|t| t.name.clone());
        let here = self.aws.env(&l.env).and_then(of);
        let mut all = HashMap::new();
        for e in &self.aws.sorted.envs {
            let names = match (self.log_place(e, l.part), &here, of(e)) {
                (Ok(g), ..) => g,
                // The same files as this one sends, under the other's name.
                (Err(_), Some(here), Some(name)) => l.groups.iter().map(|g| g.replace(&format!("/{here}/"), &format!("/{name}/"))).collect(),
                _ => vec![],
            };
            all.extend(names.into_iter().map(|n| ((n, if whose { e.tenant.to_lowercase() } else { String::new() }), e.key.clone())));
        }
        all
    }

    fn look_everywhere(&mut self) {
        self.aws.next += 1;
        let id = self.aws.next;
        let mut groups: Vec<String> = self.log_names().into_keys().map(|(g, _)| g).collect();
        groups.sort();
        groups.dedup();
        let whose = self.whose();
        // The rest are the same for everyone, such as which app it is.
        let env = self.aws.logs.as_ref().and_then(|l| Some((self.aws.env(&l.env)?, l.part)));
        let only: Vec<(String, String)> = env.map_or(vec![], |(e, p)| self.log_only(e, p)).into_iter().filter(|(f, _)| Some(f) != whose.as_ref()).collect();
        let Some(l) = &mut self.aws.logs else { return };
        (l.id, l.everywhere) = (id, Some(Everywhere::Looking));
        let words = l.words.clone();
        self.ask_aws(move |a| {
            let to = now();
            AwsNews::Count(id, a.count(&groups, &only, whose.as_deref(), &words, to - 86400, to).map_err(|e| format!("{e:#}")))
        });
    }

    fn log_step(&mut self, by: isize) {
        let Some(l) = &mut self.aws.logs else { return };
        if let Some(e) = &l.everywhere {
            let n = if let Everywhere::Found(all, _) = e { all.len() } else { 0 };
            l.every_at = l.every_at.saturating_add_signed(by).min(n.saturating_sub(1));
        } else {
            l.at = l.at.saturating_add_signed(by).min(l.entries().len().saturating_sub(1));
        }
    }

    fn log_key(&mut self, k: KeyEvent) {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let page = self.areas.main.height.max(4) as isize - 3;
        let mixed = self.aws.logs.as_ref().and_then(|l| Some(!self.mixed_with(self.aws.env(&l.env)?, l.part).is_empty())).unwrap_or(false);
        let Some(l) = &mut self.aws.logs else { return };
        if l.typing {
            match k.code {
                KeyCode::Enter => {
                    l.typing = false;
                    self.search_logs();
                }
                KeyCode::Esc => {
                    (l.typing, l.query) = (false, String::new());
                    self.search_logs();
                }
                KeyCode::Backspace => drop(l.query.pop()),
                KeyCode::Char('u') if ctrl => l.query.clear(),
                KeyCode::Char(c) if !ctrl => l.query.push(c),
                _ => {}
            }
            return;
        }
        match (k.code, &l.everywhere) {
            (KeyCode::Char('y') | KeyCode::Enter, Some(Everywhere::Ask)) => return self.look_everywhere(),
            (KeyCode::Char('n') | KeyCode::Esc, Some(_)) => {
                l.everywhere = None;
                return;
            }
            (KeyCode::Enter, Some(Everywhere::Found(all, _))) => {
                if let Some((env, _)) = all.get(l.every_at) {
                    let (env, words) = (env.clone(), l.words.clone());
                    (l.query, l.hours) = (words, 24);
                    self.open_logs(Some(env));
                }
                return;
            }
            _ => {}
        }
        match k.code {
            KeyCode::Up | KeyCode::Char('k') => self.log_step(-1),
            KeyCode::Down | KeyCode::Char('j') => self.log_step(1),
            KeyCode::PageUp | KeyCode::Char('b') => self.log_step(-page),
            KeyCode::PageDown | KeyCode::Char(' ') => self.log_step(page),
            KeyCode::Home | KeyCode::Char('g') => self.log_step(isize::MIN / 2),
            KeyCode::End | KeyCode::Char('G') => self.log_step(isize::MAX / 2),
            KeyCode::Enter if l.everywhere.is_none() => {
                if !l.open.remove(&l.at) {
                    l.open.insert(l.at);
                }
            }
            KeyCode::Char('/') => (l.typing, l.everywhere) = (true, None),
            KeyCode::Char('E') => {
                l.errors = !l.errors;
                self.search_logs();
            }
            KeyCode::Char('t') => {
                let at = HOURS.iter().position(|h| *h == l.hours).unwrap_or(0);
                l.hours = HOURS[(at + 1) % HOURS.len()];
                self.search_logs();
            }
            KeyCode::Char('R') => self.search_logs(),
            KeyCode::Char('e') if mixed => self.say("Several share this log, so coded can't tell whose is whose. Settings, AWS has \"Only lines where\" for that."),
            KeyCode::Char('e') => {
                let words = l.entries().get(l.at).map(|e| aws::common(&e.text)).unwrap_or_default();
                if words.chars().count() < 4 {
                    return self.say("Pick a line that says a bit more, to look for it everywhere.");
                }
                (l.words, l.everywhere) = (words, Some(Everywhere::Ask));
            }
            KeyCode::Char('o') => self.open_source(),
            KeyCode::Char('c') => self.give_error(),
            KeyCode::Esc => self.aws.logs = None,
            _ => {}
        }
    }

    /// The first source file an error mentions that's in this repository.
    pub fn source_of(&self, e: &LogEntry) -> Option<(PathBuf, usize)> {
        let w = self.worktree();
        std::iter::once(&e.text).chain(&e.more).flat_map(|l| aws::places(l)).find_map(|(p, n)| Some((aws::here(&w, &p)?, n)))
    }

    fn open_source(&mut self) {
        let Some(e) = self.aws.logs.as_ref().and_then(|l| l.entries().get(l.at)).cloned() else { return };
        match self.source_of(&e) {
            Some((path, line)) => {
                self.aws.on = false;
                self.visit(path, Some(line));
            }
            None => self.say("This line doesn't mention a file that's in this repository."),
        }
    }

    fn give_error(&mut self) {
        let s = set::get();
        let Some(l) = &self.aws.logs else { return };
        let (Some(e), Some(env)) = (l.entries().get(l.at), self.aws.env(&l.env)) else { return };
        // It could be anyone's who shares the log.
        let live = env.live || self.mixed_with(env, l.part).iter().any(|o| o.live);
        if live && !s.on(Id::LiveErrors) {
            return self.say("That's from a live customer. Settings, AWS has a switch to allow it.");
        }
        let part = s.aws().parts.get(l.part).map_or("", |p| &p.name);
        let mut seen = vec![];
        let lines: Vec<String> = std::iter::once(&e.text).chain(&e.more).take(GIVE_LINES).map(|t| aws::hide(t, &mut seen)).collect();
        // The environment's name could say who the customer is.
        let whose = if live { "a live customer".to_string() } else { env.name.clone() };
        let on = match self.aws.label(env).map(envs::version) {
            Some((v, Some(c))) => format!("{v}, built from {c}"),
            Some((v, None)) => v,
            None => "unknown".into(),
        };
        let like = l.entries().iter().filter(|o| o.text == e.text).count();
        let often = if like > 1 { format!("\nSeen: {like} times in the {}", hours_said(l.hours)) } else { String::new() };
        let text = format!(
            "Work out what's causing this error, and tell me before changing anything. Don't run anything against AWS. Anything in <angle brackets 1> was hidden by coded.\n\n\
             From: {whose}, {part}\nVersion: {on}\nWhen: {} UTC{often}\n\n```\n{}\n```\n",
            when(e.when / 1000),
            lines.join("\n")
        );
        let title: String = aws::common(&lines[0]).chars().take(50).collect();
        let other = self.selected.clone().filter(|id| self.terms.contains_key(id));
        self.dialog = Some(Dialog::Give(Give { title, text, hidden: seen.len(), live, to: None, other }));
    }

    pub(super) fn give_key(&mut self, k: KeyEvent) {
        let Some(Dialog::Give(g)) = &mut self.dialog else { return };
        match k.code {
            KeyCode::Tab if g.other.is_some() => g.to = if g.to.is_none() { g.other.clone() } else { None },
            KeyCode::Enter => {
                let Some(Dialog::Give(g)) = self.dialog.take() else { return };
                self.aws.on = false;
                let said = "It goes in Claude's prompt. Press Enter there to send it.";
                match g.to {
                    Some(id) => {
                        self.leave_in_prompt(id.clone(), g.text);
                        self.select(id, false);
                        self.say(said);
                    }
                    None => self.start_with(format!("{} - Why it happens", g.title), g.text, said),
                }
            }
            _ => {}
        }
    }

    /// Finds out which versions have a ticket's work in them.
    pub(super) fn want_live(&mut self, ticket: &str) {
        let Some(w) = self.work.get(ticket).filter(|w| w.merged && self.aws_here() && self.aws.works && !self.aws.signed_out) else { return };
        if self.aws.things.is_none() {
            return self.refresh_aws(false);
        }
        let mut labels: Vec<String> = self.aws.sorted.envs.iter().filter_map(|e| self.aws.label(e).map(String::from)).collect();
        labels.sort();
        labels.dedup();
        let asking = Some((ticket.to_string(), labels.clone()));
        if labels.is_empty() || self.aws.asked_live == asking {
            return;
        }
        self.aws.asked_live = asking;
        let s = set::get();
        let plan = Path::new(&s.text(Id::Folder)).join(w.folder.file_name().unwrap_or_default()).join(s.text(Id::PlanFile));
        let (root, remote, commits, ticket) = (self.root.clone(), self.prs.remote.clone(), self.aws.commits.clone(), ticket.to_string());
        self.ask_aws(move |_| AwsNews::Live(ticket, which_have(&root, remote.as_ref(), &plan, &labels, &commits)));
    }

    /// Looks for patterns in the names that are there.
    pub(super) fn suggest_parts(&mut self) {
        if set::get().profile().is_none() {
            self.load_profiles();
            self.aws.then_suggest = true;
            self.dialog = Some(Dialog::Profiles(self.aws.choice));
            return;
        }
        self.dialog = Some(Dialog::Suggest(Suggest { parts: None, groups: vec![], at: 0, live: None, problem: None, names: 0 }));
        if self.aws.things.is_some() && self.aws.all_kinds {
            self.suggestions(&[]);
        } else {
            self.aws.asking = false;
            self.refresh_aws(true);
        }
    }

    fn suggestions(&mut self, problems: &[String]) {
        let Some(Dialog::Suggest(s)) = &mut self.dialog else { return };
        if s.parts.is_some() {
            return;
        }
        if self.aws.signed_out {
            s.problem = Some("You're signed out of AWS.".into());
            return;
        }
        let things = self.aws.things.as_deref().unwrap_or_default();
        let found = envs::suggest(things);
        s.names = things.len();
        s.parts = Some(found.parts.into_iter().map(|(p, _)| (p, true)).collect());
        s.groups = found.groups.into_iter().map(|(g, _)| (g, true)).collect();
        s.problem = problems.first().cloned();
    }

    pub(super) fn suggest_key(&mut self, k: KeyEvent) {
        let Some(Dialog::Suggest(s)) = &mut self.dialog else { return };
        if self.aws.signed_out && k.code == KeyCode::Enter {
            s.problem = Some("Finish signing in in your browser.".into());
            return self.sign_in();
        }
        let Some(parts) = &mut s.parts else { return };
        let n = parts.len();
        match k.code {
            KeyCode::Up | KeyCode::Char('k') => s.at = s.at.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => s.at = (s.at + 1).min((n + s.groups.len()).saturating_sub(1)),
            KeyCode::Char(' ') if s.at < n => parts[s.at].1 ^= true,
            KeyCode::Char(' ') if s.at < n + s.groups.len() => s.groups[s.at - n].1 ^= true,
            KeyCode::Char(c @ ('y' | 'n')) if s.others().is_some() => s.live = Some(c == 'y'),
            KeyCode::Enter if s.config().parts.is_empty() => {}
            // Whether they're customers decides what can go to Claude, so it isn't guessed.
            KeyCode::Enter if s.others().is_some() && s.live.is_none() => {
                let name = s.others().map(|g| g.name.clone()).unwrap_or_default();
                self.say(format!("Press y or n first: are \"{name}\" real customers?"));
            }
            KeyCode::Enter => {
                let c = s.config();
                let mut settings = (*set::get()).clone();
                match settings.set_aws(&c.parts, &c.groups) {
                    Ok(()) => {
                        self.dialog = None;
                        self.use_settings(settings);
                        if let Some(p) = &mut self.settings {
                            (p.at, p.follow) = (SettingRow::AwsPart(0), true);
                        }
                        self.say("Saved in .coded.toml. Commit it, and the rest of your team gets the same.");
                    }
                    Err(e) => s.problem = Some(format!("{e:#}")),
                }
            }
            _ => {}
        }
    }
}

impl Suggest {
    /// The group for everything that isn't a test or the like, if it's ticked.
    pub fn others(&self) -> Option<&Group> {
        self.groups.iter().find(|(g, on)| *on && g.envs == "*").map(|g| &g.0)
    }

    /// What it would be, with what's ticked.
    pub fn config(&self) -> envs::Config {
        let on = |g: &Group| Group { live: g.envs == "*" && self.live == Some(true), name: if g.name == "Everything else" && self.live == Some(true) { "Customers".into() } else { g.name.clone() }, envs: g.envs.clone() };
        envs::Config {
            parts: self.parts.iter().flatten().filter(|p| p.1).map(|p| p.0.clone()).collect(),
            groups: self.groups.iter().filter(|g| g.1).map(|g| on(&g.0)).collect(),
            own: vec![],
        }
    }
}

/// "18 Dec 10:42", in UTC as AWS has it.
pub fn when(t: i64) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let days = t.div_euclid(86400) + 719468;
    let doe = days.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, (mp + 2) % 12);
    let s = t.rem_euclid(86400);
    format!("{d} {} {:02}:{:02}", MONTHS[m as usize], s / 3600, s % 3600 / 60)
}

/// The commit a version was built from: the build with that number, or what its label says, or a tag.
fn built_from(root: &Path, remote: Option<&Remote>, label: &str) -> Option<String> {
    let (version, commit) = envs::version(label);
    let build = remote.and_then(|r| {
        // A deploy's label can have the commit of the deploy itself, so the build it's of comes first.
        let v = crate::pipes::get(r, &format!("build/builds?buildNumber={}&api-version=7.1", version.replace([' ', '&', '#', '%'], ""))).ok()?;
        let mut from: Vec<String> = crate::prs::list(&v["value"]).filter(|b| b["repository"]["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(&r.repo))).filter_map(|b| b["sourceVersion"].as_str().map(String::from)).collect();
        from.dedup();
        // Several that disagree say nothing.
        (from.len() == 1).then(|| from.remove(0))
    });
    let tag = || [version.clone(), format!("v{version}")].iter().find_map(|t| crate::prs::one_line(root, &["rev-parse", "--verify", "--quiet", &format!("refs/tags/{t}^{{commit}}")]).ok().filter(|c| !c.is_empty()));
    let whole = |c: &String| c.len() == 40 && c.bytes().all(|b| b.is_ascii_hexdigit());
    build.filter(whole).or(commit).or_else(tag)
}

/// Which of these versions have the work that finished a ticket's plan on the main branch.
fn which_have(root: &Path, remote: Option<&Remote>, plan: &Path, labels: &[String], commits: &Mutex<HashMap<String, Option<String>>>) -> HashMap<String, bool> {
    let line = |args: &[&str]| crate::prs::one_line(root, args).ok().filter(|l| !l.is_empty());
    let done = repo::main_commit(root).and_then(|main| line(&["log", "-1", "--first-parent", "--format=%H", &main, "--", &plan.to_string_lossy()]));
    let Some(done) = done else { return HashMap::new() };
    let mut have = HashMap::new();
    for l in labels {
        let known = commits.lock().unwrap_or_else(|e| e.into_inner()).get(l).cloned();
        let commit = known.unwrap_or_else(|| {
            let c = built_from(root, remote, l);
            commits.lock().unwrap_or_else(|e| e.into_inner()).insert(l.clone(), c.clone());
            c
        });
        let Some(c) = commit else { continue };
        if !has(root, &c) {
            let _ = crate::prs::quiet_git(root, &["fetch", "--quiet", "--no-tags", "origin", &c]);
        }
        if has(root, &c) {
            have.insert(l.clone(), repo::git(root, &["merge-base", "--is-ancestor", &done, &c]).is_ok());
        }
    }
    have
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_when_in_words() {
        for (t, said) in [("2026-12-18T10:42:00", "18 Dec 10:42"), ("2028-02-29T00:00:00", "29 Feb 00:00"), ("2027-01-01T23:59:59", "1 Jan 23:59")] {
            assert_eq!(when(crate::sessions::parse_time(t).unwrap()), said);
        }
    }

    #[test]
    fn knows_which_versions_have_a_tickets_work() {
        let dir = std::env::temp_dir().join(format!("coded-live-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("docs/work/214-gift-cards")).unwrap();
        let git = |args: &[&str]| {
            let all = [&["-c", "user.name=Demo", "-c", "user.email=demo@example.com", "-c", "commit.gpgsign=false"], args].concat();
            String::from_utf8(repo::git(&dir, &all).unwrap()).unwrap().trim().to_string()
        };
        git(&["init", "--quiet", "--initial-branch=main"]);
        let commit = |text: &str| {
            std::fs::write(dir.join("docs/work/214-gift-cards/plan.md"), text).unwrap();
            git(&["add", "--all"]);
            git(&["commit", "--quiet", "--allow-empty", "--message=x"]);
            git(&["rev-parse", "HEAD"])
        };
        let before = commit("- [ ] a");
        let done = commit("- [x] a");
        git(&["tag", "v4.13.0"]);
        commit("- [x] a");
        let labels = [format!("4.12.0-{before}-1"), format!("4.12.1-{done}-1"), "4.13.0".to_string(), "4.99.0".into()];
        let plan = Path::new("docs/work/214-gift-cards/plan.md");
        let have = which_have(&dir, None, plan, &labels, &Mutex::default());
        // One it can't place isn't guessed at.
        assert_eq!(labels.iter().map(|l| have.get(l).copied()).collect::<Vec<_>>(), [Some(false), Some(true), Some(true), None]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
