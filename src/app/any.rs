//! The anything menu: one search over sessions, pull requests, pipelines, files, text, tabs and actions.
use super::*;
use crate::prs::Group;
use nucleo_matcher::pattern::{AtomKind, CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};
use ratatui::crossterm::event::ModifierKeyCode;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sort {
    Session,
    Ticket,
    Pr,
    Pipeline,
    Env,
    File,
    Text,
    /// A place in coded, such as the pipelines.
    Tab,
    Action,
    Setting,
}

impl Sort {
    pub fn name(self) -> &'static str {
        match self {
            Sort::Session => "Session",
            Sort::Ticket => "Ticket",
            Sort::Pr => "PR",
            Sort::Pipeline => "Pipeline",
            Sort::Env => "AWS",
            Sort::File => "File",
            Sort::Text => "Text",
            Sort::Tab => "Tab",
            Sort::Action => "Action",
            Sort::Setting => "Setting",
        }
    }
}

/// The tabs along the top. The first shows everything.
pub const FILTERS: [(&str, &[Sort]); 10] = [
    ("All", &[]),
    ("Sessions", &[Sort::Session]),
    ("Tickets", &[Sort::Ticket]),
    ("PRs", &[Sort::Pr]),
    ("Pipelines", &[Sort::Pipeline]),
    ("AWS", &[Sort::Env]),
    ("Files", &[Sort::File]),
    ("Text", &[Sort::Text]),
    ("Actions", &[Sort::Tab, Sort::Action]),
    ("Settings", &[Sort::Setting]),
];

#[derive(Clone, Debug, PartialEq)]
pub enum Go {
    Session(String),
    Item(u64),
    Pr(u64),
    Pipeline(u64),
    Env(String),
    File(String),
    Text(String, usize),
    Tab(Tab),
    /// A key that follows Ctrl-G.
    Command(char),
    Setting(SettingRow),
    /// A key for the pull request or pipeline on screen.
    Pane(char),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tab {
    Sessions,
    Tickets,
    Prs,
    Pipelines,
    Aws,
    Files,
    Changes,
    Chat,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub sort: Sort,
    pub name: String,
    /// Where it is, or what else there is to say about it.
    pub place: String,
    /// More words that find it.
    also: String,
    pub go: Go,
}

#[derive(Default)]
pub struct Any {
    pub query: String,
    /// Which of `FILTERS`.
    pub filter: usize,
    pub shown: Vec<Found>,
    pub at: usize,
    /// A text search is still running.
    pub busy: bool,
    /// `None` until they've been listed.
    files: Option<Vec<String>>,
    /// What the text search found, and what it was for.
    text: (String, Vec<(String, String)>),
}

/// How many of each sort to show when they're all together.
const EACH: usize = 6;
/// Shorter searches find too much text to be useful.
const TEXT_FROM: usize = 3;
const DOUBLE_TAP: Duration = Duration::from_millis(400);

impl App {
    pub fn open_any(&mut self) {
        self.dialog = Some(Dialog::Any(Any::default()));
        let (tx, w) = (self.tx.clone(), self.worktree());
        std::thread::spawn(move || {
            let files = repo::all_files(&w);
            let _ = tx.send(Msg::FileList(w, files));
        });
        // They can only be found once they've been fetched.
        if self.prs.remote.is_some() {
            if self.prs.list.is_none() {
                self.refresh_prs();
            }
            if self.pipes.list.is_none() {
                self.refresh_pipes();
            }
            if self.items.list.is_none() {
                self.refresh_items();
            }
        }
        self.find_anything();
    }

    /// Opens the menu when Shift is tapped twice with nothing in between.
    pub(super) fn shift_key(&mut self, k: KeyEvent) {
        let shift = matches!(k.code, KeyCode::Modifier(ModifierKeyCode::LeftShift | ModifierKeyCode::RightShift));
        if k.kind != KeyEventKind::Press {
            return;
        }
        let before = self.shift.take();
        if !shift {
            return;
        }
        if before.is_some_and(|t| t.elapsed() < DOUBLE_TAP) {
            if self.dialog.is_none() {
                self.prefix = false;
                self.open_any();
            }
        } else {
            self.shift = Some(Instant::now());
        }
    }

    pub(super) fn any_files(&mut self, files: Vec<String>) {
        if let Some(Dialog::Any(a)) = &mut self.dialog {
            a.files = Some(files);
            self.find_anything();
        }
    }

    pub(super) fn any_text(&mut self, query: String, found: Vec<(String, String)>) {
        if let Some(Dialog::Any(a)) = &mut self.dialog
            && a.query == query
        {
            a.busy = false;
            a.text = (query, found);
            self.find_anything();
        }
    }

    /// Looks again, keeping you on the same result if it's still there.
    pub(super) fn find_anything(&mut self) {
        let Some(Dialog::Any(a)) = &self.dialog else { return };
        let was = a.shown.get(a.at).map(|f| f.go.clone()).filter(|_| a.at > 0);
        let shown = self.look_for(a);
        let Some(Dialog::Any(a)) = &mut self.dialog else { return };
        a.at = was.and_then(|w| shown.iter().position(|f| f.go == w)).unwrap_or(0);
        a.shown = shown;
    }

    fn look_for(&self, a: &Any) -> Vec<Found> {
        let (_, only) = FILTERS[a.filter];
        let query = a.query.trim();
        if query.is_empty() && only.is_empty() {
            return self.to_start_with();
        }
        let wanted = |s: Sort| only.is_empty() || only.contains(&s);
        let mut groups: Vec<(i64, Vec<Found>)> = Vec::new();
        for (sort, all) in [
            (Sort::Tab, self.any_tabs()),
            (Sort::Session, self.any_sessions()),
            (Sort::Ticket, self.any_items()),
            (Sort::Pr, self.any_prs()),
            (Sort::Pipeline, self.any_pipelines()),
            (Sort::Env, self.any_envs()),
            (Sort::Action, self.any_actions()),
            (Sort::Setting, any_settings()),
        ] {
            if wanted(sort) {
                groups.push(best(all, query, sort));
            }
        }
        if wanted(Sort::File) {
            groups.push(best(self.any_files_found(a), query, Sort::File));
        }
        // The best match comes first, and brings the rest of its sort with it.
        groups.retain(|(_, g)| !g.is_empty());
        groups.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
        let most = if only.is_empty() { EACH } else { 500 };
        let mut shown: Vec<Found> = groups.into_iter().flat_map(|(_, g)| g.into_iter().take(most)).collect();
        if wanted(Sort::Text) && a.text.0 == a.query {
            let hit = |(place, text): &(String, String)| {
                let (path, line) = place.rsplit_once(':')?;
                let go = Go::Text(path.into(), line.parse().ok()?);
                Some(Found { sort: Sort::Text, name: text.trim().into(), place: place.clone(), also: String::new(), go })
            };
            shown.extend(a.text.1.iter().filter_map(hit).take(most));
        }
        shown
    }

    /// What's waiting for you, then what you're likely to want next.
    fn to_start_with(&self) -> Vec<Found> {
        let asking = |f: &Found| matches!(&f.go, Go::Session(id) if self.status(id) == Status::Asking || self.sessions.iter().any(|s| s.id == *id && self.wants_reply(s)));
        let (mut all, rest): (Vec<Found>, Vec<Found>) = self.any_sessions().into_iter().partition(asking);
        let waiting = |f: &Found| matches!(f.go, Go::Pipeline(id) if self.pipes.pipeline_state(id) == Some(crate::pipes::State::Waiting));
        all.extend(self.any_pipelines().into_iter().filter(waiting));
        let review = |f: &Found| matches!(f.go, Go::Pr(id) if self.prs.list.iter().flatten().any(|p| p.id == id && p.group == Group::Review && !p.draft));
        all.extend(self.any_prs().into_iter().filter(review).take(EACH));
        all.extend(rest.into_iter().filter(|f| !matches!(&f.go, Go::Session(id) if Some(id) == self.selected.as_ref())).take(4));
        all.extend(self.any_tabs());
        all.extend(self.any_actions().into_iter().take(1));
        all
    }

    fn any_sessions(&self) -> Vec<Found> {
        let mut all: Vec<&Session> = self.sessions.iter().collect();
        all.sort_by_key(|s| std::cmp::Reverse(s.last_active));
        let place = |s: &Session| match self.status(&s.id) {
            Status::Asking => format!("asking, {}", crate::ui::age(now() - s.last_active)),
            Status::Working => "working".into(),
            _ => crate::ui::age(now() - s.last_active),
        };
        let found = |s: &Session| Found {
            sort: Sort::Session,
            name: s.title.clone(),
            place: place(s),
            also: format!("{} {} {}", s.ticket, s.about, s.worktree.file_name().unwrap_or_default().to_string_lossy()),
            go: Go::Session(s.id.clone()),
        };
        all.into_iter().map(found).collect()
    }

    fn any_items(&self) -> Vec<Found> {
        let found = |i: &crate::items::Item| {
            let who = match &i.who {
                _ if i.yours => "yours",
                Some(p) => p.name.split_whitespace().next().unwrap_or(""),
                None => "nobody",
            };
            Found {
                sort: Sort::Ticket,
                name: format!("{} {}", i.id, i.title),
                place: format!("{}, {who}", i.status.name),
                also: format!("{} {}", i.kind, i.who.as_ref().map_or("", |p| &p.name)),
                go: Go::Item(i.id),
            }
        };
        self.items.list.iter().flatten().map(found).collect()
    }

    fn any_prs(&self) -> Vec<Found> {
        let found = |p: &crate::prs::Pr| {
            let first = p.author.split_whitespace().next().unwrap_or("");
            let who = if p.group == Group::Yours { "yours" } else { first };
            Found {
                sort: Sort::Pr,
                name: format!("{} {}", p.id, p.title),
                place: format!("{who}, {}", crate::ui::age(now() - p.created)),
                also: format!("{} {}", p.author, p.source),
                go: Go::Pr(p.id),
            }
        };
        self.prs.list.iter().flatten().map(found).collect()
    }

    fn any_pipelines(&self) -> Vec<Found> {
        let place = |id| {
            let yours: usize = self.pipes.recent.iter().filter(|r| r.pipeline == id).map(|r| self.pipes.for_you(r.id)).sum();
            match self.pipes.last_run(id) {
                _ if yours > 0 => format!("{yours} for you"),
                Some(r) => crate::ui::age(now() - r.started),
                None => String::new(),
            }
        };
        let found = |p: &crate::pipes::Pipeline| Found { sort: Sort::Pipeline, name: p.name.clone(), place: place(p.id), also: String::new(), go: Go::Pipeline(p.id) };
        self.pipes.list.iter().flatten().map(found).collect()
    }

    fn any_envs(&self) -> Vec<Found> {
        let s = set::get();
        let groups = &s.aws().groups;
        let found = |e: &crate::envs::Env| Found {
            sort: Sort::Env,
            name: e.name.clone(),
            place: self.aws.version(e),
            also: format!("{} {} environment aws", e.key, e.group.map_or("", |g| &groups[g].name)),
            go: Go::Env(e.key.clone()),
        };
        self.aws.sorted.envs.iter().map(found).collect()
    }

    fn any_files_found(&self, a: &Any) -> Vec<Found> {
        let found = |f: &String| {
            let (folder, name) = f.rsplit_once('/').unwrap_or(("", f));
            Found { sort: Sort::File, name: name.into(), place: folder.into(), also: String::new(), go: Go::File(f.clone()) }
        };
        a.files.iter().flatten().map(found).collect()
    }

    fn any_tabs(&self) -> Vec<Found> {
        let azure = self.prs.remote.is_some();
        let on = match (self.pipes.on, self.prs.on) {
            _ if self.items.on => Tab::Tickets,
            _ if self.aws.on => Tab::Aws,
            (true, _) => Tab::Pipelines,
            (_, true) => Tab::Prs,
            _ => Tab::Sessions,
        };
        let all = [
            (Tab::Sessions, "Sessions", "claude"),
            (Tab::Tickets, "Tickets", "work items backlog board stories bugs azure"),
            (Tab::Prs, "PRs", "pull requests reviews"),
            (Tab::Pipelines, "Pipelines", "runs builds deploys approvals azure"),
            (Tab::Aws, "AWS", "amazon environments servers logs errors health versions live"),
            (Tab::Changes, "Changes", "diff review"),
            (Tab::Files, "Files", "explorer folders tree"),
            (Tab::Chat, "Chat", "claude terminal conversation"),
        ];
        let there = |t: Tab| match t {
            Tab::Tickets | Tab::Prs | Tab::Pipelines => azure,
            Tab::Aws => self.aws_here(),
            _ => true,
        };
        let found = |(t, name, also): (Tab, &str, &str)| Found {
            sort: Sort::Tab,
            name: name.into(),
            place: if t == on { "you're here".into() } else { String::new() },
            also: also.into(),
            go: Go::Tab(t),
        };
        all.into_iter().filter(|(t, ..)| there(*t)).map(found).collect()
    }

    fn any_actions(&self) -> Vec<Found> {
        let mut all = vec![
            ("New session".to_string(), "start claude ticket worktree", Go::Command('n')),
            ("How far this ticket has got".into(), "ticket plan phases progress status", Go::Command('i')),
            ("This ticket's next step".into(), "plan build implement phase pull request", Go::Command('N')),
            (if self.on_shell() { "Back to the chat" } else { "This chat's terminal" }.into(), "shell console command run zsh", Go::Command('`')),
            ("Search old chats".into(), "sessions history said conversation", Go::Command('s')),
            ("Find text in files".into(), "search grep", Go::Command('f')),
            ("Show files from another worktree".into(), "switch branch", Go::Command('w')),
            ("Tidy worktrees".into(), "remove clean delete", Go::Command('t')),
            ("Open or close every ticket".into(), "expand collapse", Go::Command('x')),
            (if self.show_archived { "Hide archived sessions" } else { "Show archived sessions" }.into(), "", Go::Command('a')),
            (if self.hide_side { "Show the side" } else { "Hide the side" }.into(), "sidebar panel wide", Go::Command('b')),
            (if self.mouse { "Select text with the mouse" } else { "Turn the mouse back on" }.into(), "copy", Go::Command('m')),
            ("Settings".into(), "preferences options configure", Go::Command(',')),
            ("All keys".into(), "help shortcuts", Go::Command('?')),
            ("Quit".into(), "exit close", Go::Command('q')),
        ];
        if self.pipes.on {
            if self.pipes.run.is_some_and(|r| self.pipes.for_you(r) > 0) {
                all.push(("Approve or reject this run's stages".into(), "deploy", Go::Pane('A')));
            }
            all.push(("Open this run on the web".into(), "browser azure", Go::Pane('w')));
        } else if let Some(p) = self.prs.current() {
            if p.group != Group::Yours {
                all.push((format!("Vote on {}", p.id), "approve reject", Go::Pane('V')));
            }
            all.push((format!("Have Claude review {}", p.id), "", Go::Pane('r')));
            all.push((format!("Open {} on the web", p.id), "browser azure", Go::Pane('w')));
        }
        let key = |g: &Go| match g {
            Go::Command(c) => format!("{} {c}", set::prefix()),
            Go::Pane(c) => c.to_string(),
            _ => String::new(),
        };
        all.into_iter().map(|(name, also, go)| Found { sort: Sort::Action, name, place: key(&go), also: also.into(), go }).collect()
    }

    pub(super) fn any_key(&mut self, k: KeyEvent) {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let Some(Dialog::Any(a)) = &mut self.dialog else { return };
        let last = a.shown.len().saturating_sub(1);
        match k.code {
            KeyCode::Up => a.at = a.at.saturating_sub(1),
            KeyCode::Down => a.at = (a.at + 1).min(last),
            KeyCode::PageUp => a.at = a.at.saturating_sub(10),
            KeyCode::PageDown => a.at = (a.at + 10).min(last),
            KeyCode::Tab => self.any_filter(1),
            KeyCode::BackTab => self.any_filter(FILTERS.len() - 1),
            KeyCode::Backspace => {
                a.query.pop();
                self.any_typed();
            }
            KeyCode::Char(c) if !ctrl => {
                a.query.push(c);
                self.any_typed();
            }
            KeyCode::Enter => {
                if let Some(f) = a.shown.get(a.at).cloned() {
                    let query = std::mem::take(&mut a.query);
                    self.dialog = None;
                    self.go(f.go, query);
                }
            }
            _ => {}
        }
    }

    fn any_filter(&mut self, by: usize) {
        if let Some(Dialog::Any(a)) = &mut self.dialog {
            (a.filter, a.at) = ((a.filter + by) % FILTERS.len(), 0);
        }
        self.any_typed();
    }

    /// The search or its filter has changed.
    pub(super) fn any_typed(&mut self) {
        let worktree = self.worktree();
        let Some(Dialog::Any(a)) = &mut self.dialog else { return };
        a.at = 0;
        let (_, only) = FILTERS[a.filter];
        let wanted = only.is_empty() || only.contains(&Sort::Text);
        a.busy = wanted && a.query.trim().chars().count() >= TEXT_FROM && a.text.0 != a.query;
        if a.busy {
            let (tx, query) = (self.tx.clone(), a.query.clone());
            std::thread::spawn(move || {
                let found = repo::search(&worktree, &query, 200);
                let _ = tx.send(Msg::Found(query, found));
            });
        }
        self.find_anything();
    }

    fn go(&mut self, to: Go, query: String) {
        if !matches!(to, Go::Setting(_) | Go::Command(_)) {
            self.settings = None;
        }
        match to {
            Go::Session(id) => self.select(id, true),
            Go::Pr(id) => {
                self.leave_pipes();
                self.show_prs();
                self.select_pr(Some(id));
            }
            Go::Item(id) => {
                self.hide_side = false;
                self.show_item(id);
            }
            Go::Pipeline(id) => {
                self.show_pipes();
                self.select_pipeline(id);
            }
            Go::Env(key) => {
                self.hide_side = false;
                self.show_aws();
                self.select_env(key);
            }
            Go::File(f) => {
                let path = self.worktree().join(f);
                self.leave_pipes();
                self.visit(path, None);
            }
            Go::Text(f, line) => {
                let path = self.worktree().join(f);
                self.leave_pipes();
                self.find = query;
                self.visit(path, Some(line));
            }
            Go::Tab(Tab::Sessions) => {
                self.hide_side = false;
                self.leave_pipes();
                self.leave_prs();
            }
            Go::Tab(Tab::Tickets) => self.show_items(),
            Go::Tab(Tab::Aws) => {
                self.hide_side = false;
                self.show_aws();
            }
            Go::Tab(Tab::Prs) => {
                self.hide_side = false;
                self.leave_pipes();
                self.show_prs();
            }
            Go::Tab(Tab::Pipelines) => {
                self.hide_side = false;
                self.show_pipes();
            }
            Go::Tab(Tab::Changes) => {
                self.leave_pipes();
                self.show_changes_tab();
            }
            Go::Tab(Tab::Files) => {
                self.leave_pipes();
                (self.focus, self.hide_side) = (Focus::Files, false);
                self.press(Button::Side(Side::Files));
            }
            Go::Tab(Tab::Chat) => {
                self.leave_pipes();
                self.show_chat();
            }
            Go::Setting(row) => self.show_settings(Some(row)),
            Go::Command(c) => self.command(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)),
            Go::Pane(c) => {
                let k = KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE);
                if self.pipes.on {
                    self.pipe_key(k);
                } else {
                    self.pr_key(k);
                }
            }
        }
    }
}

/// Every setting, with what it's set to.
fn any_settings() -> Vec<Found> {
    let s = set::get();
    let of = |section: set::Section| settings::rows(section, None, 0).into_iter().map(move |r| (section, r));
    let found = |(section, row): (set::Section, SettingRow)| {
        let (name, also) = match row {
            SettingRow::Set(id) => (id.spec().label.to_string(), format!("{} {}", id.spec().words, id.spec().group)),
            SettingRow::Type(t) => (format!("{} sessions", s.types()[t].name), "type colour command skill name".into()),
            SettingRow::Profile => ("AWS profile".into(), "amazon account sign in sso role".into()),
            SettingRow::Suggest => ("Work out your AWS environments from their names".into(), "patterns parts set up".into()),
            SettingRow::AwsPart(i) => (format!("{} in AWS", s.aws().parts[i].name), "part environment pattern logs".into()),
            SettingRow::AwsGroup(i) => (format!("{} environments", s.aws().groups[i].name), "aws group live".into()),
            SettingRow::AddPart => ("Add a part of your AWS environments".into(), "pattern beanstalk lambda ecs database".into()),
            SettingRow::AddGroup => ("Add a group of AWS environments".into(), "test live customers".into()),
            _ => ("Add a session type".into(), "colour command skill new".into()),
        };
        // "new, or researched" says nothing away from its heading.
        let name = if section == set::Section::Next { format!("Next step when {name}") } else { name };
        let value = match row {
            SettingRow::Set(id) => match s.text(id) {
                v if v.is_empty() => "nothing".into(),
                v => v,
            },
            SettingRow::Type(t) => s.types()[t].commands.iter().map(|c| format!("/{c}")).collect::<Vec<_>>().join(" "),
            SettingRow::Profile => s.profile().unwrap_or("none").into(),
            SettingRow::AwsPart(i) => s.aws().parts[i].names.clone(),
            SettingRow::AwsGroup(i) => s.aws().groups[i].envs.clone(),
            _ => String::new(),
        };
        Found { sort: Sort::Setting, name, place: value, also: format!("{also} {} settings", section.name()), go: Go::Setting(row) }
    };
    set::Section::ALL.into_iter().flat_map(of).map(found).collect()
}

/// The ones that match, best first, and how good the best is.
fn best(all: Vec<Found>, query: &str, sort: Sort) -> (i64, Vec<Found>) {
    if query.is_empty() {
        return (0, all);
    }
    let files = sort == Sort::File;
    // Files can be found by a few letters of their names, as "gcs" finds GiftCardStore. With the rest,
    // that finds too much that has nothing to do with it.
    let kind = if files { AtomKind::Fuzzy } else { AtomKind::Substring };
    let config = if files { Config::DEFAULT.match_paths() } else { Config::DEFAULT };
    let pattern = Pattern::new(query, CaseMatching::Smart, Normalization::Smart, kind);
    let (mut matcher, mut buf) = (Matcher::new(config), Vec::new());
    let lower = query.to_lowercase();
    let mut scored: Vec<(i64, Found)> = Vec::new();
    for f in all {
        let words = if files { format!("{}/{}", f.place, f.name) } else { format!("{} {}", f.name, f.also) };
        let Some(score) = pattern.score(Utf32Str::new(&words, &mut buf), &mut matcher) else { continue };
        let name = f.name.to_lowercase();
        // What you typed is how it starts, or all of it.
        let start = if name == lower { 2000 } else if name.starts_with(&lower) { 1000 } else if name.contains(&lower) { 300 } else { 0 };
        // Typing a tab's name should always take you to it.
        let tab = if sort == Sort::Tab && start >= 1000 { 1500 } else { 0 };
        // With files, a match in the name beats one in its folder. They still come after sessions and
        // the like, unless you've typed the whole name.
        let sort = match files {
            true if start == 2000 => 0,
            true => {
                let in_name = pattern.score(Utf32Str::new(&f.name, &mut buf), &mut matcher).is_some();
                if in_name { 150 - start } else { -start }
            }
            // There are a lot of these, and they're rarely what you're after.
            false if sort == Sort::Setting => 40,
            false => 100,
        };
        scored.push((score as i64 + start + tab + sort, f));
    }
    scored.sort_by_key(|(s, _)| std::cmp::Reverse(*s));
    (scored.first().map_or(0, |s| s.0), scored.into_iter().map(|s| s.1).collect())
}
