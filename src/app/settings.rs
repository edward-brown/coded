//! The settings page: moving round it, changing things, and putting them into effect.
use super::*;
use crate::settings::{COLOURS, From, How, Part, STAGES, Section, Settings, Who, get, put_in_use};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Row {
    Set(Id),
    /// A session type, counted from 0, or part of the one that's open.
    Type(usize),
    Part(usize, Part),
    AddType,
}

pub struct Page {
    pub at: Row,
    /// What you're typing, for the row you're on.
    pub typing: Option<String>,
    /// Which session type is open.
    pub open: Option<usize>,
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
            _ => Section::Types,
        }
    }
}

/// The rows of a section, with a session type's parts under it if it's open.
pub fn rows(section: Section, open: Option<usize>) -> Vec<Row> {
    if section != Section::Types {
        return set::ALL.iter().filter(|s| s.section == section).map(|s| Row::Set(s.id)).collect();
    }
    let mut all = Vec::new();
    for t in 0..get().types().len() {
        all.push(Row::Type(t));
        if open == Some(t) {
            all.extend([Part::Name, Part::Colour, Part::Commands].map(|p| Row::Part(t, p)));
        }
    }
    all.push(Row::AddType);
    all
}

/// What a row is set to, as you'd type it.
fn value(s: &Settings, row: Row) -> String {
    match row {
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
fn choices(row: Row) -> Option<Vec<&'static str>> {
    match row {
        Row::Set(id) => match id.spec().how {
            How::Switch => Some(vec!["on", "off"]),
            How::Choice(all) => Some(all.to_vec()),
            How::Text(_) => None,
        },
        Row::Part(_, Part::Colour) => Some(COLOURS.iter().map(|c| c.0).collect()),
        _ => None,
    }
}

impl App {
    pub fn show_settings(&mut self, at: Option<Row>) {
        self.notice_settings();
        let was = self.settings.take();
        let at = at.or(was.as_ref().map(|p| p.at)).unwrap_or(Row::Set(Id::Alerts));
        let in_repo = was.is_some_and(|p| p.in_repo);
        self.settings = Some(Page { at, typing: None, open: None, in_repo, scroll: 0, follow: true, problem: None, drawn: vec![], sections: vec![] });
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
    fn use_settings(&mut self, s: Settings) {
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
        if let Some(p) = &mut self.settings {
            let gone = |r: Row| matches!(r, Row::Type(t) | Row::Part(t, _) if t >= types);
            if gone(p.at) {
                p.at = Row::AddType;
            }
            p.open = p.open.filter(|t| *t < types);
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
        let Some(p) = &mut self.settings else { return };
        let all: Vec<Row> = Section::ALL.into_iter().flat_map(|s| rows(s, p.open)).collect();
        let i = all.iter().position(|r| *r == p.at).unwrap_or(0);
        p.at = all[i.saturating_add_signed(by).min(all.len() - 1)];
    }

    fn settings_section(&mut self, by: isize) {
        let Some(p) = &mut self.settings else { return };
        let i = Section::ALL.iter().position(|s| *s == p.at.section()).unwrap_or(0);
        let to = Section::ALL[i.saturating_add_signed(by).min(Section::ALL.len() - 1)];
        p.at = rows(to, p.open)[0];
    }

    /// Enter: the next choice, or typing, or opening a type.
    fn change_setting(&mut self, forward: bool) {
        let s = get();
        let Some(p) = &mut self.settings else { return };
        match p.at {
            Row::Set(id) if s.from(id) == From::NotAgreed => self.dialog = Some(Dialog::Agree),
            Row::Type(t) => p.open = if p.open == Some(t) { None } else { Some(t) },
            Row::AddType => p.typing = Some(String::new()),
            row if choices(row).is_some() => self.choose(forward),
            row => p.typing = Some(value(&s, row)),
        }
    }

    fn choose(&mut self, forward: bool) {
        let Some(at) = self.settings.as_ref().map(|p| p.at) else { return };
        let Some(all) = choices(at) else { return };
        let now = value(&get(), at);
        let i = all.iter().position(|c| *c == now).unwrap_or(0);
        let to = all[(i + if forward { 1 } else { all.len() - 1 }) % all.len()];
        self.change(at, to);
    }

    fn finish_typing(&mut self) {
        let Some((at, typed)) = self.settings.as_mut().and_then(|p| Some((p.at, p.typing.take()?))) else { return };
        if at == Row::AddType && typed.trim().is_empty() {
            return;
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
                    (p.at, p.open) = (Row::Part(t, Part::Commands), Some(t));
                }
            }),
            Row::Type(_) => Ok(()),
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
                    (p.at, p.follow) = (rows(*s, p.open)[0], true);
                } else if let Some((_, row)) = p.drawn.iter().find(|(r, _)| r.contains(at)).copied() {
                    // The first click picks it, the next one changes it.
                    let again = p.at == row;
                    p.at = row;
                    if again || matches!(row, Row::Type(_)) {
                        self.change_setting(true);
                    }
                }
            }
            _ => {}
        }
    }
}
