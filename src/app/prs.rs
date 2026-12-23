//! The pull request side of the app: the list, the one you're on, and what you do to it.
use super::*;
use crate::prs::{self, Details, Group, Pr, Remote, Vote};
use std::collections::HashSet;

#[derive(PartialEq, Clone, Copy, Debug, Default)]
pub enum PrTab {
    #[default]
    Overview,
    Changes,
    Claude,
}

/// What to do once a pull request has been checked out.
#[derive(Clone, Debug, PartialEq)]
pub enum Then {
    Files,
    Review,
    HandOver,
    Open(PathBuf, Option<usize>),
}

/// What came back from Azure DevOps or git.
pub enum News {
    List(Result<Vec<Pr>, String>),
    Details(u64, Result<Details, String>),
    Files { id: u64, head: String, scope: Scope, files: Result<Vec<FileDiff>, String> },
    Ready(u64, Then, Result<PathBuf, String>),
    Voted(u64, Vote, Result<(), String>),
}

pub enum Job {
    List,
    Open { pr: Pr, scope: Scope, since: Option<String>, details: bool },
}

#[derive(Default)]
pub struct Prs {
    /// Pull requests are on show in place of sessions.
    pub on: bool,
    /// `None` if the repository isn't in Azure DevOps.
    pub remote: Option<Remote>,
    /// `None` until they've been fetched.
    pub list: Option<Vec<Pr>>,
    /// Why the list, a pull request or its files couldn't be fetched.
    pub list_problem: Option<String>,
    pub problems: HashMap<u64, String>,
    pub files_problem: Option<(u64, String)>,
    pub selected: Option<u64>,
    pub tab: PrTab,
    pub details: HashMap<u64, Details>,
    pub scroll: usize,
    pub list_scroll: usize,
    /// Which pull request was drawn on each row of the list.
    pub drawn: Vec<Option<u64>>,
    /// Links drawn in the overview: row, columns, and where they go.
    pub links: Vec<(u16, std::ops::Range<u16>, String)>,
    /// The commit you last looked at, and the one before that.
    pub looked: HashMap<u64, (String, Option<String>)>,
    pub checking_out: Option<u64>,
    pub(super) jobs: Option<Sender<Job>>,
    pub(super) asked: Option<Instant>,
    /// The session and tab to go back to.
    back: Option<(Option<String>, Side)>,
}

const REFRESH: Duration = Duration::from_secs(120);

impl Prs {
    pub fn current(&self) -> Option<&Pr> {
        let id = self.selected.filter(|_| self.on)?;
        self.list.as_ref()?.iter().find(|p| p.id == id)
    }

    /// It has commits you haven't looked at, though you have looked at it.
    pub fn changed(&self, pr: &Pr) -> bool {
        !pr.source_commit.is_empty() && self.looked.get(&pr.id).is_some_and(|(at, _)| *at != pr.source_commit)
    }

    /// Where you'd got to before the latest commits.
    pub fn since(&self, pr: &Pr) -> Option<&str> {
        let (at, before) = self.looked.get(&pr.id)?;
        if self.changed(pr) { Some(at) } else { before.as_deref() }
    }

    pub fn to_do(&self) -> usize {
        self.list.iter().flatten().filter(|p| p.group == Group::Review && !p.draft).count()
    }
}

impl App {
    pub fn pr_folder(&self, id: u64) -> PathBuf {
        self.root.join(format!(".claude/worktrees/pr-{id}"))
    }

    pub fn on_overview(&self) -> bool {
        self.prs.on && !self.aws.on && self.prs.tab == PrTab::Overview && self.file.is_none()
    }

    /// Claude's session for a pull request, newest first.
    fn pr_session(&self, id: u64) -> Option<String> {
        let dir = self.pr_folder(id);
        let here = |s: &&Session| s.start_dir == dir || s.worktree == dir;
        self.sessions.iter().filter(here).max_by_key(|s| (!s.archived, s.last_active)).map(|s| s.id.clone())
    }

    pub(super) fn session_to_show(&self) -> Option<String> {
        if self.prs.on { self.prs.selected.and_then(|id| self.pr_session(id)) } else { self.numbered().first().map(|at| &self.sessions[*at]).or(self.sessions.first()).map(|s| s.id.clone()) }
    }

    pub(super) fn show_prs(&mut self) {
        if self.prs.remote.is_none() {
            return self.say("Pull requests need a repository whose origin is in Azure DevOps.");
        }
        (self.items.on, self.aws.on) = (false, false);
        if self.prs.on {
            return;
        }
        self.prs.back = Some((self.selected.take(), self.side));
        self.prs.on = true;
        self.side = Side::Changes;
        if self.prs.asked.is_none_or(|t| t.elapsed() > Duration::from_secs(30)) {
            self.refresh_prs();
        }
        let id = self.prs.selected.or_else(|| Some(self.prs.list.as_ref()?.first()?.id));
        self.select_pr(id);
    }

    pub(super) fn leave_prs(&mut self) {
        if !std::mem::take(&mut self.prs.on) {
            return;
        }
        if let Some((selected, side)) = self.prs.back.take() {
            (self.selected, self.side) = (selected, side);
        }
        if self.current().is_none() {
            self.selected = self.session_to_show();
        }
        self.show_chat();
        self.watch_current();
    }

    pub(super) fn refresh_prs(&mut self) {
        self.prs.asked = Some(Instant::now());
        self.ask(Job::List);
    }

    fn ask(&self, job: Job) {
        if let Some(j) = &self.prs.jobs {
            let _ = j.send(job);
        }
    }

    pub fn select_pr(&mut self, id: Option<u64>) {
        self.prs.selected = id;
        self.selected = self.session_to_show();
        (self.prs.scroll, self.list_scroll) = (0, 0);
        self.show_pr_tab(PrTab::Overview);
        self.watch_current();
        self.fetch_pr(true);
    }

    fn step_pr(&mut self, by: isize) {
        let Some(list) = &self.prs.list else { return };
        let at = list.iter().position(|p| Some(p.id) == self.prs.selected).unwrap_or(0);
        let to = at.saturating_add_signed(by).min(list.len().saturating_sub(1));
        if to != at {
            let id = list[to].id;
            self.select_pr(Some(id));
        }
    }

    /// Fetches the changes, and everything else if asked.
    pub(super) fn fetch_pr(&mut self, details: bool) {
        let Some(pr) = self.prs.current().cloned() else { return };
        let scope = self.review().scope;
        let since = self.prs.since(&pr).filter(|_| scope == Scope::SinceLooked).map(String::from);
        self.ask(Job::Open { pr, scope, since, details });
    }

    pub(super) fn show_pr_tab(&mut self, tab: PrTab) {
        self.prs.tab = tab;
        self.reviewing = tab == PrTab::Changes;
        self.file = None;
        self.focus = Focus::Main;
        self.find.clear();
        self.history.clear();
        if tab == PrTab::Changes {
            self.side = Side::Changes;
            self.have_looked();
        }
    }

    /// Notes which commit you're looking at, so the next ones can be told apart.
    pub(super) fn have_looked(&mut self) {
        let Some(pr) = self.prs.current().filter(|p| !p.source_commit.is_empty()) else { return };
        let (id, head) = (pr.id, pr.source_commit.clone());
        match self.prs.looked.get_mut(&id) {
            Some((at, _)) if *at == head => return,
            Some((at, before)) => *before = Some(std::mem::replace(at, head)),
            None => drop(self.prs.looked.insert(id, (head, None))),
        }
        if let Some(f) = Self::layout_file().filter(|_| self.prs.jobs.is_some()) {
            let _ = f.parent().map(std::fs::create_dir_all);
            let _ = std::fs::write(f.with_file_name("prs.json"), serde_json::json!(self.looked_by_repo()).to_string());
        }
    }

    /// Pull request numbers are only unique within an organisation.
    fn looked_by_repo(&self) -> serde_json::Value {
        let file = Self::layout_file().map(|f| f.with_file_name("prs.json"));
        let mut all = file.and_then(|f| serde_json::from_slice(&std::fs::read(f).ok()?).ok()).unwrap_or(serde_json::json!({}));
        if let Some(r) = &self.prs.remote {
            all[&r.org] = serde_json::json!(self.prs.looked);
        }
        all
    }

    pub fn load_looked(&mut self) {
        let Some(r) = &self.prs.remote else { return };
        let saved = Self::layout_file().and_then(|f| std::fs::read(f.with_file_name("prs.json")).ok());
        let all = saved.and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()).unwrap_or_default();
        self.prs.looked = serde_json::from_value(all[&r.org].clone()).unwrap_or_default();
    }

    pub(super) fn tick_prs(&mut self) {
        if self.prs.on && self.focused && self.prs.asked.is_some_and(|t| t.elapsed() > REFRESH) {
            self.refresh_prs();
            self.fetch_pr(true);
        }
    }

    pub(super) fn news(&mut self, news: News) {
        match news {
            News::List(Ok(list)) => {
                self.prs.list_problem = None;
                let was = self.prs.current().map(|p| (p.id, p.source_commit.clone()));
                self.prs.list = Some(list);
                self.renew_next();
                if !self.prs.on {
                    return;
                }
                match (was, self.prs.current()) {
                    (Some((id, head)), Some(now)) if now.id == id => {
                        if now.source_commit != head {
                            self.say(format!("{id} has new commits."));
                            if self.reviewing {
                                self.have_looked();
                            }
                            self.fetch_pr(false);
                        }
                    }
                    (was, _) => {
                        if let Some((id, _)) = was {
                            self.say(format!("{id} is no longer open, or no longer yours to review."));
                        }
                        let id = self.prs.list.iter().flatten().next().map(|p| p.id);
                        self.select_pr(id);
                    }
                }
            }
            News::List(Err(e)) => {
                if self.prs.list.is_some() {
                    self.say(format!("Couldn't refresh pull requests: {e}"));
                }
                self.prs.list_problem = Some(e);
            }
            News::Details(id, Ok(d)) => {
                let key = self.pr_folder(id);
                self.reviews.entry(key).or_insert_with(Review::new).set_threads(d.threads.clone(), &self.seen);
                self.prs.problems.remove(&id);
                self.prs.details.insert(id, d);
            }
            News::Details(id, Err(e)) => drop(self.prs.problems.insert(id, e)),
            News::Files { id, head, scope, files } => {
                let latest = self.prs.list.iter().flatten().any(|p| p.id == id && p.source_commit == head);
                let r = self.reviews.entry(self.root.join(format!(".claude/worktrees/pr-{id}"))).or_insert_with(Review::new);
                if r.scope != scope || !latest {
                    return;
                }
                match files {
                    Ok(files) => {
                        let first = !r.loaded;
                        r.set_files(files, &self.seen);
                        if first {
                            r.show_file(0);
                        }
                        self.prs.files_problem = None;
                    }
                    Err(e) => self.prs.files_problem = Some((id, e)),
                }
            }
            News::Ready(id, then, result) => {
                self.prs.checking_out = None;
                match result {
                    Err(e) => self.say(format!("Couldn't check out {id}: {e}")),
                    // You've moved on since asking.
                    Ok(_) if !self.prs.on || self.prs.selected != Some(id) => {}
                    Ok(dir) => {
                        self.trees.remove(&dir);
                        self.watch_current();
                        self.carry_on(then);
                    }
                }
            }
            News::Voted(id, vote, result) => {
                self.dialog = None;
                match result {
                    Ok(()) => self.say(format!("Your vote on {id}: {}.", vote.label())),
                    Err(e) => self.say(format!("Your vote didn't go through: {e}")),
                }
                // Azure DevOps says what the vote is now, whichever way it went.
                self.refresh_prs();
            }
        }
    }

    /// Checks the pull request out if it needs to be, then carries on.
    pub(super) fn with_checkout(&mut self, then: Then) {
        let Some(pr) = self.prs.current().cloned() else { return };
        let dir = self.pr_folder(pr.id);
        // Don't swap files under Claude while it's reading them.
        if dir.is_dir() && self.pr_session(pr.id).is_some_and(|s| self.terms.contains_key(&s)) {
            if then == Then::Files && !prs::is_at(&dir, &pr.source_commit) {
                self.say("These files are from before the latest commits. They update once Claude's session here is closed.");
            }
            return self.carry_on(then);
        }
        if self.prs.checking_out.is_some() {
            return self.say("Still checking out.");
        }
        self.prs.checking_out = Some(pr.id);
        let (tx, root) = (self.tx.clone(), self.root.clone());
        std::thread::spawn(move || {
            let ready = prs::check_out(&root, &pr).map_err(|e| format!("{e:#}"));
            let _ = tx.send(Msg::News(News::Ready(pr.id, then, ready)));
        });
    }

    fn carry_on(&mut self, then: Then) {
        match then {
            Then::Files => self.side = Side::Files,
            Then::Open(path, line) => {
                let path = self.worktree().join(path);
                self.visit(path, line);
            }
            Then::Review => {
                self.show_pr_tab(PrTab::Claude);
                self.start_pr_session(true);
            }
            Then::HandOver => {
                if self.pr_session_here().is_none() {
                    self.start_pr_session(false);
                }
                self.hand_over_to_post();
            }
        }
    }

    fn pr_session_here(&mut self) -> Option<String> {
        if self.current().is_none() {
            self.selected = self.session_to_show();
        }
        self.selected.clone()
    }

    fn start_pr_session(&mut self, review: bool) {
        let Some(pr) = self.prs.current() else { return };
        let (id, dir) = (uuid(), self.pr_folder(pr.id));
        let title = format!("PR {} - {} - Review", pr.id, pr.title);
        let mut args = vec!["--session-id".to_string(), id.clone(), "--name".into(), title.clone()];
        let command = review_command(pr.id);
        if review && !command.is_empty() {
            args.extend(["--".into(), command]);
        }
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
        self.selected = Some(id.clone());
        self.launch(id, args, &dir);
    }

    /// Goes to Claude's session, or offers to start one.
    fn claude_tab_key(&mut self, k: KeyEvent) {
        match self.pr_session_here() {
            Some(id) => match self.terms.get(&id) {
                Some(t) => t.key(k),
                None if k.code == KeyCode::Enter => self.open_session(),
                None => drop(self.pr_key(k)),
            },
            None if k.code == KeyCode::Enter => self.with_checkout(Then::Review),
            None => drop(self.pr_key(k)),
        }
    }

    /// Puts your comments in Claude's prompt, for it to post once you press Enter.
    fn hand_over_to_post(&mut self) {
        let (Some(id), Some(pr)) = (self.pr_session_here(), self.prs.current().map(|p| p.id)) else { return };
        let w = self.worktree();
        self.show_pr_tab(PrTab::Claude);
        if !self.terms.contains_key(&id) {
            self.open_session();
        }
        // If Claude couldn't start, the comments stay where they are.
        if !self.terms.contains_key(&id) {
            return;
        }
        let Some(r) = self.reviews.get_mut(&w).filter(|r| !r.notes.is_empty()) else { return };
        let notes = r.take_notes(&self.seen);
        self.leave_in_prompt(id, posting_request(pr, &notes));
        self.say("Your comments go in Claude's prompt. Press Enter there to have it post them.");
    }

    pub(super) fn hand_over_pr_notes(&mut self) {
        if self.review().notes.is_empty() {
            return self.say("There are no comments yet. Enter adds one.");
        }
        if self.pr_session_here().is_some_and(|id| self.is_elsewhere(&id)) {
            return self.say("Claude's session for this pull request is open in another terminal. Close it there first.");
        }
        self.with_checkout(Then::HandOver);
    }

    /// Goes to a file in the changes if it's one of them. True if it was.
    fn show_in_changes(&mut self, path: &str, line: Option<usize>) -> bool {
        let r = self.review();
        let Some(i) = r.files.iter().position(|f| f.path.ends_with(path)) else { return false };
        self.show_pr_tab(PrTab::Changes);
        let height = self.areas.main.height as usize;
        let seen = self.seen.clone();
        self.review().show_line(i, line, height, &seen);
        true
    }

    /// Follows a link in the overview.
    pub(super) fn follow_in_overview(&mut self, x: u16, y: u16) -> bool {
        let link = self.prs.links.iter().find(|(row, cols, _)| *row == y && cols.contains(&x)).map(|l| l.2.clone());
        let path = || {
            let t = paths::at(self.main_text.get(y as usize)?, x as usize)?;
            Some(t.line.map_or(t.text.clone(), |l| format!("{}:{l}", t.text)))
        };
        let Some(text) = link.or_else(path) else { return false };
        if paths::is_web(&text) {
            alerts::open_web(&text);
            return true;
        }
        paths::parse(&text).is_some_and(|t| self.show_in_changes(&t.text, t.line))
    }

    /// Keys that do the same thing on every tab. True if it was one of them.
    pub(super) fn pr_key(&mut self, k: KeyEvent) -> bool {
        if self.prs.current().is_none() {
            match k.code {
                KeyCode::Char('R') => self.refresh_prs(),
                KeyCode::Esc => self.leave_prs(),
                _ => return false,
            }
            return true;
        }
        use PrTab::*;
        match (k.code, self.prs.tab) {
            (KeyCode::Tab, Overview) => self.show_pr_tab(Changes),
            (KeyCode::Tab, Changes) => self.show_pr_tab(Claude),
            (KeyCode::Tab, Claude) => self.show_pr_tab(Overview),
            (KeyCode::BackTab, Changes) => self.show_pr_tab(Overview),
            (KeyCode::BackTab, Claude) => self.show_pr_tab(Changes),
            (KeyCode::BackTab, Overview) => self.show_pr_tab(Claude),
            (KeyCode::Char('V'), _) => self.start_vote(),
            (KeyCode::Char('w'), _) => {
                if let (Some(r), Some(p)) = (&self.prs.remote, self.prs.current()) {
                    alerts::open_web(&r.address(p.id));
                }
            }
            (KeyCode::Char('R'), _) => {
                self.refresh_prs();
                self.fetch_pr(true);
                self.say("Refreshing");
            }
            (KeyCode::Char('r'), _) => match self.pr_session_here() {
                Some(_) => {
                    self.show_pr_tab(Claude);
                    self.open_session();
                }
                None => self.with_checkout(Then::Review),
            },
            (KeyCode::Char('S'), _) => self.hand_over_pr_notes(),
            (KeyCode::Esc, Claude) => self.show_pr_tab(Overview),
            _ => return false,
        }
        true
    }

    /// Keys for the overview and Claude's tab.
    pub(super) fn pr_pane_key(&mut self, k: KeyEvent) {
        if self.prs.tab == PrTab::Claude && self.prs.current().is_some() {
            return self.claude_tab_key(k);
        }
        if self.pr_key(k) {
            return;
        }
        let page = self.areas.main.height.max(2) as isize - 1;
        let mut by = |n: isize| self.prs.scroll = self.prs.scroll.saturating_add_signed(n);
        match k.code {
            KeyCode::Up | KeyCode::Char('k') => by(-1),
            KeyCode::Down | KeyCode::Char('j') => by(1),
            KeyCode::PageUp | KeyCode::Char('b') => by(-page),
            KeyCode::PageDown | KeyCode::Char(' ') => by(page),
            KeyCode::Home | KeyCode::Char('g') => self.prs.scroll = 0,
            // Drawing stops it at the end.
            KeyCode::End | KeyCode::Char('G') => self.prs.scroll = usize::MAX,
            KeyCode::Char(']') => self.step_pr(1),
            KeyCode::Char('[') => self.step_pr(-1),
            KeyCode::Esc => self.leave_prs(),
            _ => {}
        }
    }

    fn start_vote(&mut self) {
        let Some(pr) = self.prs.current() else { return };
        if pr.group == Group::Yours {
            return self.say("This one is yours, so there's nothing for you to vote on.");
        }
        let at = Vote::ALL.iter().position(|v| v.number() == pr.my_vote).unwrap_or(0);
        self.dialog = Some(Dialog::Vote { at, confirming: false, sending: false });
    }

    pub(super) fn vote_key(&mut self, k: KeyEvent) {
        let (Some(pr), Some(remote)) = (self.prs.current().map(|p| p.id), self.prs.remote.clone()) else { return };
        let Some(Dialog::Vote { at, confirming, sending }) = &mut self.dialog else { return };
        match k.code {
            _ if *sending => {}
            KeyCode::Char('y') if *confirming => {
                *sending = true;
                let (tx, vote) = (self.tx.clone(), Vote::ALL[*at]);
                std::thread::spawn(move || {
                    let done = prs::vote(&remote, pr, vote).map_err(|e| format!("{e:#}"));
                    let _ = tx.send(Msg::News(News::Voted(pr, vote, done)));
                });
            }
            KeyCode::Char('n') if *confirming => *confirming = false,
            _ if *confirming => {}
            KeyCode::Up | KeyCode::Char('k') => *at = at.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => *at = (*at + 1).min(Vote::ALL.len() - 1),
            KeyCode::Enter => *confirming = true,
            _ => {}
        }
    }
}

/// What Claude is asked to do with your comments.
fn posting_request(pr: u64, notes: &[Note]) -> String {
    let mut text = format!(
        "Post these comments of mine on pull request {pr}, using the Azure DevOps MCP server. I've written and approved them, so post \
         each one word for word on the lines given, as my own comment and without a \"Claude review\" heading. Change nothing else, \
         and don't vote. Tell me about any that didn't post.\n"
    );
    for (i, n) in notes.iter().enumerate() {
        text += &format!("\n{}. {} {} (\"{}\"): {}\n", i + 1, n.path.display(), n.lines(), n.quote, n.text);
    }
    text
}

/// What Claude is told to review a pull request with. Empty if you've taken it out of the settings.
pub fn review_command(id: u64) -> String {
    set::fill_in(&set::get().text(Id::Review), &[("pr", &id.to_string())])
}

/// Talks to Azure DevOps and git in the background, one pull request at a time.
pub(super) fn spawn_worker(root: PathBuf, remote: Remote, tx: Sender<Msg>) -> Sender<Job> {
    let (ask, rx) = channel::<Job>();
    std::thread::spawn(move || {
        let said = |e: anyhow::Error| format!("{e:#}");
        while let Ok(job) = rx.recv() {
            // Going quickly down the list only needs the last one.
            let (mut list, mut open, mut seen) = (false, None, HashSet::new());
            for job in std::iter::once(job).chain(rx.try_iter()) {
                match job {
                    Job::List => list = true,
                    Job::Open { pr, scope, since, details } => {
                        if details {
                            seen.insert(pr.id);
                        }
                        open = Some((pr, scope, since));
                    }
                }
            }
            std::thread::scope(|s| {
                if list {
                    s.spawn(|| tx.send(Msg::News(News::List(prs::mine(&remote).map_err(said)))));
                }
                let Some((pr, scope, since)) = &open else { return };
                if seen.contains(&pr.id) {
                    s.spawn(|| tx.send(Msg::News(News::Details(pr.id, prs::details(&remote, pr.id).map_err(said)))));
                }
                let show = |files| {
                    let _ = tx.send(Msg::News(News::Files { id: pr.id, head: pr.source_commit.clone(), scope: *scope, files }));
                };
                if let Err(e) = prs::files(&root, pr, since.as_deref(), |f| show(Ok(f))) {
                    show(Err(said(e)));
                }
            });
        }
    });
    ask
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_claude_to_post_your_words() {
        let n = Note { path: "src/a.cs".into(), removed: false, from: 3, to: 5, quote: "var x".into(), text: "Why?".into(), ..Note::default() };
        let t = posting_request(412, &[n]);
        assert!(t.contains("pull request 412") && t.contains("don't vote"));
        assert!(t.ends_with("\n1. src/a.cs lines 3-5 (\"var x\"): Why?\n"), "{t}");
    }
}
