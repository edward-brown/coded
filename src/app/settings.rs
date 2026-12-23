//! The settings page: moving round it, changing things, and putting them into effect.
use super::*;
use crate::envs::{self, Group as EnvGroup, Kind as ThingKind, Own, Part as EnvPart, Slot, Sorted};
use crate::settings::{COLOURS, From, How, Part, STAGES, Section, Settings, Who, get, put_in_use};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Row {
    Set(Id),
    /// A session type, counted from 0, or part of the one that's open.
    Type(usize),
    Part(usize, Part),
    AddType,
    /// Your AWS profile for this repository.
    Profile,
    /// Finds patterns in the names that are in AWS.
    Suggest,
    /// Part of an environment, counted from 0, and what can be changed about it.
    AwsPart(usize),
    AwsPartBit(usize, Bit),
    AddPart,
    AwsGroup(usize),
    AwsGroupBit(usize, Bit),
    AddGroup,
    /// An environment, counted along `App::env_keys`.
    AwsEnv(usize),
    AwsEnvBit(usize, Bit),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Bit {
    Name,
    Kind,
    Names,
    Logs,
    /// Which lines in the log are its own.
    Only,
    Envs,
    Live,
    /// What this environment has for a part.
    Has(usize),
    LeaveOut,
}

pub struct Page {
    pub at: Row,
    /// What you're typing, for the row you're on.
    pub typing: Option<String>,
    /// Which one is open: a session type, or part of what's in AWS.
    pub open: Option<Row>,
    /// Changes go in the repository's file rather than yours.
    pub in_repo: bool,
    pub scroll: usize,
    /// Bring the row you're on back into view.
    pub follow: bool,
    /// What's wrong with the last change.
    pub problem: Option<String>,
    /// Where rows and sections were last drawn, for the mouse.
    pub drawn: Vec<(Rect, Row)>,
    pub sections: Vec<(Rect, Section)>,
}

impl Row {
    pub fn section(self) -> Section {
        match self {
            Row::Set(id) => id.spec().section,
            Row::Type(_) | Row::Part(..) | Row::AddType => Section::Types,
            _ => Section::Aws,
        }
    }

    /// Where it's always kept, whichever you're saving to. `Some(true)` is the repository.
    pub fn kept(self) -> Option<bool> {
        match self {
            Row::Set(_) | Row::Type(_) | Row::Part(..) | Row::AddType => None,
            Row::Profile => Some(false),
            _ => Some(true),
        }
    }

    /// The row it's shown under, or itself.
    fn whole(self) -> Row {
        match self {
            Row::Part(t, _) => Row::Type(t),
            Row::AwsPartBit(i, _) => Row::AwsPart(i),
            Row::AwsGroupBit(i, _) => Row::AwsGroup(i),
            Row::AwsEnvBit(i, _) => Row::AwsEnv(i),
            r => r,
        }
    }
}

/// The rows of a section, with what's in the open one under it. `envs` is how many environments there are.
pub fn rows(section: Section, open: Option<Row>, envs: usize) -> Vec<Row> {
    if section != Section::Types {
        let mut all: Vec<Row> = set::ALL.iter().filter(|s| s.section == section).map(|s| Row::Set(s.id)).collect();
        if section == Section::Aws {
            all.insert(1, Row::Profile);
            aws_rows(&mut all, open, envs);
        }
        return all;
    }
    let mut all = Vec::new();
    for t in 0..get().types().len() {
        all.push(Row::Type(t));
        if open == Some(Row::Type(t)) {
            all.extend([Part::Name, Part::Colour, Part::Commands].map(|p| Row::Part(t, p)));
        }
    }
    all.push(Row::AddType);
    all
}

fn aws_rows(all: &mut Vec<Row>, open: Option<Row>, envs: usize) {
    let s = get();
    let c = s.aws();
    if c.parts.is_empty() {
        all.push(Row::Suggest);
    }
    let mut add = |row: Row, bits: Vec<Row>| {
        all.push(row);
        if open == Some(row) {
            all.extend(bits);
        }
    };
    for i in 0..c.parts.len() {
        add(Row::AwsPart(i), [Bit::Name, Bit::Kind, Bit::Names, Bit::Logs, Bit::Only].map(|b| Row::AwsPartBit(i, b)).into());
    }
    add(Row::AddPart, vec![]);
    if c.parts.is_empty() {
        return;
    }
    for i in 0..c.groups.len() {
        add(Row::AwsGroup(i), [Bit::Name, Bit::Envs, Bit::Live].map(|b| Row::AwsGroupBit(i, b)).into());
    }
    add(Row::AddGroup, vec![]);
    for i in 0..envs {
        let bits = std::iter::once(Bit::Name).chain((0..c.parts.len()).map(Bit::Has)).chain([Bit::LeaveOut]);
        add(Row::AwsEnv(i), bits.map(|b| Row::AwsEnvBit(i, b)).collect());
    }
}

/// How a part that isn't there is written.
pub const NOT_HAD: &str = "none";

/// What a row is set to, as you'd type it.
fn value(app: &App, s: &Settings, row: Row) -> String {
    let c = s.aws();
    let on = |b: bool| if b { "on" } else { "off" }.to_string();
    match row {
        Row::AwsPartBit(i, b) => c.parts.get(i).map_or(String::new(), |p| match b {
            Bit::Name => p.name.clone(),
            Bit::Kind => p.kind.name().into(),
            Bit::Logs => p.logs.clone(),
            Bit::Only => p.only.clone(),
            _ => p.names.clone(),
        }),
        Row::AwsGroupBit(i, b) => c.groups.get(i).map_or(String::new(), |g| match b {
            Bit::Name => g.name.clone(),
            Bit::Live => on(g.live),
            _ => g.envs.clone(),
        }),
        Row::AwsEnvBit(i, b) => {
            let Some(key) = app.env_keys().get(i).cloned() else { return String::new() };
            let own = app.own(&key);
            match b {
                Bit::Name => own.name.unwrap_or_else(|| envs::title(&key)),
                Bit::LeaveOut => on(own.skip),
                Bit::Has(p) => {
                    let Some(slot) = app.aws.env(&key).and_then(|e| e.parts.get(p)) else { return String::new() };
                    match slot {
                        Slot::NotHad => NOT_HAD.into(),
                        slot => app.aws.thing(slot).map_or(String::new(), |t| t.name.clone()),
                    }
                }
                _ => String::new(),
            }
        }
        Row::Set(id) => s.text(id),
        Row::Part(t, p) => {
            let t = &s.types()[t];
            match p {
                Part::Name => t.name.clone(),
                Part::Colour => t.colour.clone(),
                Part::Commands => t.commands.iter().map(|c| format!("/{c}")).collect::<Vec<_>>().join(" "),
            }
        }
        _ => String::new(),
    }
}

/// What a row can be, if it's one of a few things.
fn choices(app: &App, row: Row) -> Option<Vec<String>> {
    let all = |c: &[&str]| Some(c.iter().map(|c| c.to_string()).collect());
    match row {
        Row::AwsPartBit(_, Bit::Kind) => all(&ThingKind::ALL.map(ThingKind::name)),
        Row::AwsGroupBit(_, Bit::Live) | Row::AwsEnvBit(_, Bit::LeaveOut) => all(&["off", "on"]),
        // Whatever hasn't been placed, or has been by hand for another one, as they can share.
        Row::AwsEnvBit(i, Bit::Has(p)) => {
            let s = get();
            let part = s.aws().parts.get(p)?;
            let now = value(app, &s, Row::AwsEnvBit(i, Bit::Has(p)));
            let mut all: Vec<String> = app.aws.loose(Some(part.kind)).into_iter().map(|t| t.name.clone()).collect();
            all.extend(s.aws().own.iter().flat_map(|o| &o.parts).filter(|(n, _)| n.eq_ignore_ascii_case(&part.name)).filter_map(|(_, t)| t.clone()));
            all.extend([now, NOT_HAD.into()].into_iter().filter(|n| !n.is_empty()));
            all.sort_by(|a, b| (a == NOT_HAD).cmp(&(b == NOT_HAD)).then_with(|| envs::natural(a, b)));
            all.dedup();
            Some(all)
        }
        Row::Set(id) => match id.spec().how {
            How::Switch => all(&["on", "off"]),
            How::Choice(c) => all(c),
            How::Text(_) => None,
        },
        Row::Part(_, Part::Colour) => all(&COLOURS.map(|c| c.0)),
        _ => None,
    }
}

impl App {
    /// Every environment, and those that are left out, in an order that naming them doesn't change.
    pub fn env_keys(&self) -> Vec<String> {
        let s = get();
        let mut all: Vec<String> = self.aws.sorted.envs.iter().map(|e| e.key.clone()).chain(s.aws().own.iter().map(|o| o.key.to_lowercase())).collect();
        all.sort_by(|a, b| envs::natural(a, b));
        all.dedup();
        all
    }

    /// What's been said about an environment by hand.
    fn own(&self, key: &str) -> Own {
        let blank = || Own { key: key.into(), ..Own::default() };
        get().aws().own.iter().find(|o| o.key.eq_ignore_ascii_case(key)).cloned().unwrap_or_else(blank)
    }

    /// How things would sort with what you're typing.
    pub fn tried_aws(&self, p: &Page) -> Sorted {
        let mut c = get().aws().clone();
        if let Some(t) = &p.typing {
            match p.at {
                Row::AwsPartBit(i, Bit::Names) if envs::pattern_ok(t).is_ok() => c.parts[i].names = t.clone(),
                Row::AwsGroupBit(i, Bit::Envs) if envs::groups_ok(t).is_ok() => c.groups[i].envs = t.clone(),
                _ => return self.aws.sorted.clone(),
            }
            return envs::sort_out(&c, self.aws.things.as_deref().unwrap_or_default());
        }
        self.aws.sorted.clone()
    }

    /// The AWS settings are no use without what's in AWS.
    fn want_aws_settings(&mut self) {
        let there = self.settings.as_ref().is_some_and(|p| p.at.section() == Section::Aws);
        if there && self.aws.things.is_none() && !self.aws.signed_out && !get().aws().parts.is_empty() {
            self.refresh_aws(true);
        }
    }

    pub fn show_settings(&mut self, at: Option<Row>) {
        self.notice_settings();
        let was = self.settings.take();
        let at = at.or(was.as_ref().map(|p| p.at)).unwrap_or(Row::Set(Id::Alerts));
        let in_repo = was.is_some_and(|p| p.in_repo);
        self.settings = Some(Page { at, typing: None, open: None, in_repo, scroll: 0, follow: true, problem: None, drawn: vec![], sections: vec![] });
        self.load_profiles();
        self.want_aws_settings();
    }

    /// Says if something in the files can't be used, and asks about the repository's commands.
    pub fn greet_settings(&mut self) {
        let s = get();
        if let Some(p) = s.problem() {
            self.say(p);
        }
        if s.needs_answer() && self.dialog.is_none() {
            self.dialog = Some(Dialog::Agree);
        }
    }

    /// Picks up changes made to the files by hand, or by another coded.
    pub(super) fn notice_settings(&mut self) {
        let mut s = (*get()).clone();
        // Not while you're typing, as the row may go.
        if self.settings.as_ref().is_none_or(|p| p.typing.is_none()) && s.refresh() {
            self.use_settings(s);
            self.greet_settings();
        }
    }

    pub(super) fn agree(&mut self, yes: bool) {
        self.dialog = None;
        let mut s = (*get()).clone();
        if let Err(e) = s.answer(yes) {
            self.say(format!("{e:#}"));
        }
        self.use_settings(s);
    }

    /// Puts new settings to work without a restart.
    pub(super) fn use_settings(&mut self, s: Settings) {
        let old = get();
        let types = s.types().len();
        put_in_use(s);
        let new = get();
        let changed = |id| old.text(id) != new.text(id);
        if changed(Id::Markdown) {
            self.show_source = new.is(Id::Markdown, set::SOURCE);
        }
        if changed(Id::Azure) {
            self.use_azure();
        }
        if changed(Id::OpenChanges) {
            let scope = opening_scope();
            for r in self.reviews.values_mut().filter(|r| r.scope != Scope::SinceLooked) {
                (r.scope, r.loaded) = (scope, false);
            }
            self.want_diffs();
        }
        if changed(Id::Aws) || changed(Id::Region) || old.profile() != new.profile() || old.aws() != new.aws() {
            self.aws_changed(changed(Id::Region) || old.profile() != new.profile());
        }
        let n = self.env_keys().len();
        if let Some(p) = &mut self.settings {
            let gone = |r: Row| matches!(r, Row::Type(t) if t >= types);
            p.open = p.open.filter(|r| !gone(*r));
            if gone(p.at.whole()) {
                p.at = Row::AddType;
            }
            // The same goes for anything of AWS's.
            if p.at.section() == Section::Aws && !rows(Section::Aws, p.open, n).contains(&p.at) {
                let all = rows(Section::Aws, None, n);
                p.at = if all.contains(&p.at.whole()) { p.at.whole() } else { all[0] };
                p.open = None;
            }
        }
    }

    /// Turns pull requests and pipelines on or off.
    pub(super) fn use_azure(&mut self) {
        if !get().on(Id::Azure) {
            self.leave_pipes();
            self.leave_prs();
            self.forget_items();
            (self.prs.remote, self.prs.jobs, self.pipes.jobs) = (None, None, None);
            (self.prs.list, self.prs.asked, self.pipes.asked) = (None, None, None);
            return;
        }
        // Tests have nothing in the background.
        if self.diffs.is_none() || self.prs.remote.is_some() {
            return;
        }
        self.prs.remote = Remote::of(&self.root);
        if let Some(r) = self.prs.remote.clone() {
            self.prs.jobs = Some(prs::spawn_worker(self.root.clone(), r.clone(), self.tx.clone()));
            self.pipes.jobs = Some(pipes::spawn_pipes(self.root.clone(), r, self.tx.clone()));
            self.load_looked();
        }
    }

    pub(super) fn can_just_quit(&self) -> bool {
        match get().text(Id::Quit).as_str() {
            set::ALWAYS => false,
            set::NEVER => true,
            _ => self.terms.is_empty() && self.running().is_empty(),
        }
    }

    pub(super) fn settings_paste(&mut self, text: &str) {
        if let Some(t) = self.settings.as_mut().and_then(|p| p.typing.as_mut()) {
            t.extend(text.trim().chars().map(|c| if c.is_control() { ' ' } else { c }));
        }
    }

    pub(super) fn settings_key(&mut self, k: KeyEvent) {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let Some(p) = &mut self.settings else { return };
        p.follow = true;
        if let Some(t) = &mut p.typing {
            match k.code {
                KeyCode::Enter => return self.finish_typing(),
                KeyCode::Esc => (p.typing, p.problem) = (None, None),
                KeyCode::Backspace => drop(t.pop()),
                KeyCode::Char('u') if ctrl => t.clear(),
                KeyCode::Char(c) if !ctrl => t.push(c),
                _ => {}
            }
            return;
        }
        p.problem = None;
        let at = p.at;
        match k.code {
            KeyCode::Up | KeyCode::Char('k') => self.settings_step(-1),
            KeyCode::Down | KeyCode::Char('j') => self.settings_step(1),
            KeyCode::PageUp | KeyCode::Char('[') => self.settings_section(-1),
            KeyCode::PageDown | KeyCode::Char(']') => self.settings_section(1),
            KeyCode::Enter | KeyCode::Char(' ') => self.change_setting(true),
            KeyCode::Right => self.choose(true),
            KeyCode::Left => self.choose(false),
            KeyCode::Tab => p.in_repo = !p.in_repo,
            KeyCode::Char('p') => {
                self.settings_preview = !self.settings_preview;
                self.save_layout();
            }
            KeyCode::Char('r') => self.reset(at),
            KeyCode::Char('x') if matches!(at, Row::Type(_) | Row::Part(..)) => self.remove_type(at),
            KeyCode::Char('x') if matches!(at.whole(), Row::AwsPart(_) | Row::AwsGroup(_)) => self.remove_aws(at.whole()),
            KeyCode::Char('n') if matches!(at.whole(), Row::AwsPart(_) | Row::AddPart | Row::Suggest) => (p.at, p.typing) = (Row::AddPart, Some(String::new())),
            KeyCode::Char('n') if matches!(at.whole(), Row::AwsGroup(_) | Row::AddGroup) => (p.at, p.typing) = (Row::AddGroup, Some(String::new())),
            KeyCode::Char('R') if at.section() == Section::Aws => {
                (self.aws.problems, self.aws.signed_out) = (vec![], false);
                self.aws.again();
                self.refresh_aws(true);
            }
            KeyCode::Char('n') if at.section() == Section::Types => {
                (p.at, p.typing) = (Row::AddType, Some(String::new()));
            }
            KeyCode::Char('/') => {
                self.open_any();
                if let Some(Dialog::Any(a)) = &mut self.dialog {
                    a.filter = FILTERS.iter().position(|f| f.0 == "Settings").unwrap_or(0);
                }
                self.find_anything();
            }
            KeyCode::Esc | KeyCode::Char('q') => self.settings = None,
            _ => {}
        }
    }

    /// Up and down go on into the next section.
    fn settings_step(&mut self, by: isize) {
        let n = self.env_keys().len();
        let Some(p) = &mut self.settings else { return };
        let all: Vec<Row> = Section::ALL.into_iter().flat_map(|s| rows(s, p.open, n)).collect();
        let i = all.iter().position(|r| *r == p.at).unwrap_or(0);
        p.at = all[i.saturating_add_signed(by).min(all.len() - 1)];
        self.want_aws_settings();
    }

    fn settings_section(&mut self, by: isize) {
        let Some(p) = &mut self.settings else { return };
        let i = Section::ALL.iter().position(|s| *s == p.at.section()).unwrap_or(0);
        let to = Section::ALL[i.saturating_add_signed(by).min(Section::ALL.len() - 1)];
        p.at = rows(to, p.open, 0)[0];
        self.want_aws_settings();
    }

    /// Enter: the next choice, or typing, or opening a type.
    fn change_setting(&mut self, forward: bool) {
        let s = get();
        let Some(at) = self.settings.as_ref().map(|p| p.at) else { return };
        // What an environment has can be typed too, as it could be anything that's there.
        let few = !matches!(at, Row::AwsEnvBit(_, Bit::Has(_))) && choices(self, at).is_some();
        let now = value(self, &s, at);
        let Some(p) = &mut self.settings else { return };
        match at {
            Row::Set(id) if s.from(id) == From::NotAgreed => self.dialog = Some(Dialog::Agree),
            Row::Type(_) | Row::AwsPart(_) | Row::AwsGroup(_) | Row::AwsEnv(_) => p.open = if p.open == Some(at) { None } else { Some(at) },
            Row::AddType | Row::AddPart | Row::AddGroup => p.typing = Some(String::new()),
            Row::Profile => {
                self.load_profiles();
                self.aws.just_profile();
                self.dialog = Some(Dialog::Profiles(self.aws.choice));
            }
            Row::Suggest => self.suggest_parts(),
            _ if few => self.choose(forward),
            _ => p.typing = Some(now),
        }
    }

    fn choose(&mut self, forward: bool) {
        let Some(at) = self.settings.as_ref().map(|p| p.at) else { return };
        let Some(all) = choices(self, at) else { return };
        let now = value(self, &get(), at);
        let to = match all.iter().position(|c| *c == now) {
            Some(i) => all[(i + if forward { 1 } else { all.len() - 1 }) % all.len()].clone(),
            None if all.is_empty() => return,
            None => all[0].clone(),
        };
        self.change(at, &to);
    }

    fn finish_typing(&mut self) {
        let Some((at, typed)) = self.settings.as_mut().and_then(|p| Some((p.at, p.typing.take()?))) else { return };
        if matches!(at, Row::AddType | Row::AddPart | Row::AddGroup) && typed.trim().is_empty() {
            return;
        }
        if let Some(p) = &mut self.settings {
            p.problem = None;
        }
        self.change(at, typed.trim());
        // So you can put it right rather than type it again.
        if let Some(p) = self.settings.as_mut().filter(|p| p.problem.is_some()) {
            p.typing = Some(typed);
        }
    }

    fn change(&mut self, at: Row, to: &str) {
        let Some(in_repo) = self.settings.as_ref().map(|p| p.in_repo) else { return };
        let mut s = (*get()).clone();
        let done = match at {
            Row::Set(id) => {
                // What it would be anyway needn't be written down.
                let usual = !in_repo && s.without_mine(id) == to;
                s.set(id, Some(to).filter(|_| !usual), in_repo)
            }
            Row::Part(t, part) => s.set_type(t, part, to, in_repo),
            Row::AddType => s.add_type(to, in_repo).map(|t| {
                if let Some(p) = &mut self.settings {
                    (p.at, p.open) = (Row::Part(t, Part::Commands), Some(Row::Type(t)));
                }
            }),
            Row::Type(_) => Ok(()),
            _ => self.change_aws(&mut s, at, to),
        };
        match done {
            Ok(()) => {
                let hidden = match (at, in_repo) {
                    (Row::Set(id), true) if s.from(id) == From::Mine => Some("Saved with the repository, but your own setting is used here. r takes yours away, once Tab has you back on Just me."),
                    (Row::Set(id), _) if matches!(s.from(id), From::Option(_)) => Some("Saved, but an option you started coded with is used until you quit."),
                    _ => None,
                };
                self.use_settings(s);
                if let (Some(p), Some(h)) = (&mut self.settings, hidden) {
                    p.problem = Some(h.into());
                }
            }
            Err(e) => self.settings_failed(e),
        }
    }

    fn change_aws(&mut self, s: &mut Settings, at: Row, to: &str) -> anyhow::Result<()> {
        let to = to.trim();
        // A name to start from, which you go on to change.
        let slug: String = to.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
        let open = |app: &mut App, whole: Row, on: Row| {
            if let Some(p) = &mut app.settings {
                (p.open, p.at) = (Some(whole), on);
            }
        };
        match at {
            Row::AddPart => {
                let n = s.aws().parts.len();
                let like = envs::like(s.aws().parts.first().map_or("", |p| &p.names), slug.trim_matches('-'));
                s.set_part(None, Some(EnvPart { name: to.into(), kind: ThingKind::Beanstalk, names: like, logs: String::new(), only: String::new() }))?;
                open(self, Row::AwsPart(n), Row::AwsPartBit(n, Bit::Kind));
            }
            Row::AddGroup => {
                let n = s.aws().groups.len();
                let start = slug.trim_matches('-');
                s.set_group(None, Some(EnvGroup { name: to.into(), envs: if start.is_empty() { "*".into() } else { format!("{start}*") }, live: false }))?;
                open(self, Row::AwsGroup(n), Row::AwsGroupBit(n, Bit::Envs));
            }
            Row::AwsPartBit(i, b) => {
                let Some(mut p) = s.aws().parts.get(i).cloned() else { return Ok(()) };
                match b {
                    Bit::Name => p.name = to.into(),
                    Bit::Kind => p.kind = ThingKind::ALL.into_iter().find(|k| k.name() == to).unwrap_or(p.kind),
                    Bit::Logs => p.logs = to.into(),
                    Bit::Only => p.only = to.into(),
                    _ => p.names = to.into(),
                }
                s.set_part(Some(i), Some(p))?;
            }
            Row::AwsGroupBit(i, b) => {
                let Some(mut g) = s.aws().groups.get(i).cloned() else { return Ok(()) };
                match b {
                    Bit::Name => g.name = to.into(),
                    Bit::Live => g.live = to == "on",
                    _ => g.envs = to.into(),
                }
                s.set_group(Some(i), Some(g))?;
            }
            Row::AwsEnvBit(i, b) => {
                let Some(key) = self.env_keys().get(i).cloned() else { return Ok(()) };
                let mut own = self.own(&key);
                match b {
                    Bit::Name => own.name = Some(to.to_string()).filter(|n| !n.is_empty() && *n != envs::title(&key)),
                    Bit::LeaveOut => own.skip = to == "on",
                    Bit::Has(p) => {
                        let Some(part) = s.aws().parts.get(p).cloned() else { return Ok(()) };
                        own.parts.retain(|(n, _)| !n.eq_ignore_ascii_case(&part.name));
                        if to == NOT_HAD {
                            own.parts.push((part.name, None));
                        } else if !to.is_empty() {
                            let there = self.aws.things.iter().flatten().find(|t| t.kind == part.kind && t.name.eq_ignore_ascii_case(to));
                            if self.aws.things.is_some() && there.is_none() {
                                anyhow::bail!("there's no {} called {to}", part.kind.name());
                            }
                            own.parts.push((part.name, Some(there.map_or(to.to_string(), |t| t.name.clone()))));
                        }
                    }
                    _ => {}
                }
                s.set_own(own)?;
            }
            _ => {}
        }
        Ok(())
    }

    fn remove_aws(&mut self, at: Row) {
        let mut s = (*get()).clone();
        let done = match at {
            Row::AwsPart(i) => s.set_part(Some(i), None),
            Row::AwsGroup(i) => s.set_group(Some(i), None),
            _ => Ok(()),
        };
        match done {
            Ok(()) => {
                if let Some(p) = &mut self.settings {
                    p.open = None;
                }
                self.use_settings(s);
            }
            Err(e) => self.settings_failed(e),
        }
    }

    fn settings_failed(&mut self, e: anyhow::Error) {
        let e = format!("{e:#}");
        let mut c = e.chars();
        let e: String = c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default();
        if let Some(p) = &mut self.settings {
            p.problem = Some(format!("{e}."));
        }
    }

    fn reset(&mut self, at: Row) {
        let Some(in_repo) = self.settings.as_ref().map(|p| p.in_repo) else { return };
        let mut s = (*get()).clone();
        let done = match at {
            Row::Set(id) if in_repo && id.spec().who == Who::Me => Ok(()),
            Row::Set(id) => s.set(id, None, in_repo),
            // For one you added, that would take it away. x does that.
            Row::Type(t) | Row::Part(t, _) if t < STAGES => s.reset_type(t, in_repo),
            // Back to what the patterns say.
            Row::AwsEnv(i) => s.set_own(Own { key: self.env_keys().get(i).cloned().unwrap_or_default(), ..Own::default() }),
            Row::AwsEnvBit(i, b) => {
                let mut own = self.own(&self.env_keys().get(i).cloned().unwrap_or_default());
                match b {
                    Bit::Name => own.name = None,
                    Bit::LeaveOut => own.skip = false,
                    Bit::Has(p) => own.parts.retain(|(n, _)| !s.aws().parts.get(p).is_some_and(|x| x.name.eq_ignore_ascii_case(n))),
                    _ => {}
                }
                s.set_own(own)
            }
            _ => Ok(()),
        };
        match done {
            Ok(()) => self.use_settings(s),
            Err(e) => self.settings_failed(e),
        }
    }

    /// The first three are stages of a ticket, so they stay but no longer name anything.
    fn remove_type(&mut self, at: Row) {
        let (Row::Type(t) | Row::Part(t, _)) = at else { return };
        let Some(in_repo) = self.settings.as_ref().map(|p| p.in_repo) else { return };
        let mut s = (*get()).clone();
        let elsewhere = s.type_from(t) == if in_repo { From::Mine } else { From::Repo };
        let done = if t < STAGES || elsewhere { s.set_type(t, Part::Commands, "", in_repo) } else { s.reset_type(t, in_repo) };
        if let Err(e) = done {
            return self.settings_failed(e);
        }
        if let Some(p) = &mut self.settings {
            (p.at, p.open) = (Row::Type(t), None);
        }
        self.use_settings(s);
    }

    pub(super) fn settings_mouse(&mut self, m: MouseEvent) {
        let at = (m.column, m.row).into();
        let Some(p) = &mut self.settings else { return };
        match m.kind {
            MouseEventKind::ScrollUp => p.scroll = p.scroll.saturating_sub(3),
            MouseEventKind::ScrollDown => p.scroll += 3,
            MouseEventKind::Down(MouseButton::Left) if p.typing.is_none() => {
                p.problem = None;
                if let Some((_, s)) = p.sections.iter().find(|(r, _)| r.contains(at)) {
                    (p.at, p.follow) = (rows(*s, p.open, 0)[0], true);
                    self.want_aws_settings();
                } else if let Some((_, row)) = p.drawn.iter().find(|(r, _)| r.contains(at)).copied() {
                    // The first click picks it, the next one changes it.
                    let again = p.at == row;
                    p.at = row;
                    if again || matches!(row, Row::Type(_) | Row::AwsPart(_) | Row::AwsGroup(_) | Row::AwsEnv(_)) {
                        self.change_setting(true);
                    }
                }
            }
            _ => {}
        }
    }
}
