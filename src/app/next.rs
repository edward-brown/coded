//! Works out what comes next for a ticket, and starts it once you say so.
use super::*;
use crate::plan::Stage;

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    /// A new session that runs the command.
    Start(Option<Kind>),
    /// Sends the command to a session that's there already.
    Tell(String),
    /// Goes to a session that's busy or waiting for you.
    Open(String),
    ReadPlan,
    Pr(u64),
    Tidy,
}

pub struct Next {
    pub ticket: String,
    pub title: String,
    pub act: Act,
    pub command: String,
    pub editing: bool,
    /// Where a new session would go.
    pub places: Vec<Place>,
    pub place: usize,
    /// Anything worth knowing first, and whether it's a warning.
    pub notes: Vec<(bool, String)>,
    /// The other way of doing it, with its command: in a new session, or the one that's there.
    pub other: Option<(Act, String)>,
    /// The setting that has no command in it, if that's what is stopping this.
    pub unset: Option<Id>,
}

impl App {
    pub(super) fn show_next(&mut self) {
        self.leave_prs();
        let shown = self.ticket.as_ref().map(|t| t.id.clone());
        let Some(ticket) = shown.or_else(|| self.current().map(|s| s.ticket.clone())).filter(|t| !t.is_empty()) else {
            return self.say("This session isn't on a ticket.");
        };
        self.fetch_prs_for_ticket();
        self.want_items();
        let next = self.next_step(&ticket);
        if let Some(id) = next.unset {
            return self.say(format!("There's no command for a ticket that's {}. Settings has it, under Next steps.", id.spec().label));
        }
        self.dialog = Some(Dialog::Next(next));
    }

    /// A pull request may have turned up since the question was asked.
    pub(super) fn renew_next(&mut self) {
        if let Some(Dialog::Next(n)) = &self.dialog
            && !n.editing
            && matches!(self.stage(&n.ticket), Some(Stage::Pr(_)))
        {
            self.dialog = Some(Dialog::Next(self.next_step(&n.ticket)));
        }
    }

    pub fn next_step(&self, ticket: &str) -> Next {
        let work = self.work.get(ticket);
        let phases = work.and_then(|w| w.plan.as_ref()).map_or(&[][..], |p| &p.phases);
        let sessions = self.ticket_sessions(ticket);
        let session = |k: Kind| sessions.iter().find(|s| s.kind == Some(k) && !s.archived).copied();
        let titled = self.items.for_ticket(ticket).map_or(ticket, |i| i.title.as_str());
        let about = sessions.iter().filter(|s| !s.about.is_empty()).max_by_key(|s| s.kind.is_some()).map_or(titled, |s| &s.about);
        let stage = self.stage(ticket);
        let mut notes = Vec::new();
        let s = set::get();
        let command = |id: Id| set::fill_in(&s.text(id), &[("ticket", ticket), ("title", about)]);
        let mut unset = None;
        let mut needs = |id: Id| {
            let c = command(id);
            unset = c.is_empty().then_some(id);
            c
        };
        // Carries on in the session there is, starts one if there isn't, or goes to it if it's busy.
        let with = |k: Kind, start: String, tell: String, notes: &mut Vec<(bool, String)>| match session(k) {
            None => (Act::Start(Some(k)), start, None),
            Some(s) if matches!(self.status(&s.id), Status::Working | Status::Asking) || self.is_elsewhere(&s.id) => {
                notes.push(match self.status(&s.id) {
                    _ if self.is_elsewhere(&s.id) => (true, "It's open in another terminal, so carry on there.".into()),
                    Status::Asking => (true, "Claude is asking you something first.".into()),
                    _ => (false, "Claude is working on it now.".into()),
                });
                (Act::Open(s.id.clone()), String::new(), None)
            }
            Some(s) => (Act::Tell(s.id.clone()), tell, Some((Act::Start(Some(k)), start)).filter(|(_, c)| !c.is_empty())),
        };
        let (title, (act, command, other)) = match stage {
            None | Some(Stage::Researched) => {
                let tell = "Carry on with the plan".to_string();
                (format!("plan {about}"), with(Kind::Plan, needs(Id::NextPlan), tell, &mut notes))
            }
            Some(Stage::SignOff) => {
                notes.push((false, "Once you're happy with it, tell Claude it's approved and it updates the plan.".into()));
                (format!("sign off the plan for {about}"), (Act::ReadPlan, String::new(), None))
            }
            Some(Stage::Ready) => (format!("build {about}"), with(Kind::Implement, needs(Id::NextBuild), "Start with the first phase".into(), &mut notes)),
            Some(Stage::Building(at, _)) => {
                let p = &phases[at];
                let begun = p.tasks.iter().any(|t| t.0);
                if let Some(last) = at.checked_sub(1).map(|i| &phases[i]).filter(|_| !begun) {
                    let count = |want| last.checks.iter().filter(|c| c.passed == want).count();
                    let (failed, unknown) = (count(Some(false)), count(None));
                    let named = |n: usize, what: &str| format!("Phase {} has {n} check{} {what}.", last.id, if n == 1 { "" } else { "s" });
                    if failed > 0 {
                        notes.push((true, named(failed, "that failed")));
                    } else if unknown > 0 {
                        notes.push((true, named(unknown, "with no result noted")));
                    }
                }
                let word = if begun { "finish" } else { "start" };
                let tell = match at.checked_sub(1) {
                    _ if begun => format!("Carry on with phase {}", p.id),
                    Some(last) => {
                        let values = [("ticket", ticket), ("title", about), ("done", phases[last].id.as_str()), ("next", p.id.as_str())];
                        let said = set::fill_in(&s.text(Id::NextPhase), &values);
                        if said.is_empty() { format!("Start phase {}", p.id) } else { said }
                    }
                    None => format!("Start phase {}", p.id),
                };
                (format!("{word} phase {}, {}", p.id, p.name), with(Kind::Implement, needs(Id::NextBuild), tell, &mut notes))
            }
            Some(Stage::Built) => {
                let command = needs(Id::NextPr);
                if self.prs.remote.is_some() && self.prs.list.is_none() {
                    notes.push((false, "Still checking Azure DevOps for a pull request.".into()));
                }
                let mut step = with(Kind::Implement, command.clone(), command, &mut notes);
                let new = |a: Act| if matches!(a, Act::Start(_)) { Act::Start(None) } else { a };
                (step.0, step.2) = (new(step.0), step.2.map(|(a, c)| (new(a), c)));
                (format!("open the pull request for {about}"), step)
            }
            Some(Stage::Pr(id)) => (format!("follow pull request {id}"), (Act::Pr(id), String::new(), None)),
            Some(Stage::Merged) => (format!("{about} is merged"), (Act::Tidy, String::new(), None)),
        };
        let mut n = Next { ticket: ticket.into(), title, act, command, editing: false, places: self.places_for(ticket), place: 0, notes, other, unset: None };
        // Going to a session that's busy needs no command.
        n.unset = unset.filter(|_| n.command.is_empty() && matches!(n.act, Act::Start(_) | Act::Tell(_)));
        n.warn(work, &self.root);
        n
    }

    /// Where a new session on this ticket could go, best first.
    fn places_for(&self, ticket: &str) -> Vec<Place> {
        let mut n = NewSession::new(&self.worktrees);
        n.ticket = ticket.into();
        n.ticket_changed(&self.worktrees);
        // The plan may only be in a worktree that isn't named after the ticket, or in the main folder.
        let holds = self.work.get(ticket).and_then(|w| sessions::worktree_of(&w.folder, &self.worktrees));
        let on_it = |w: &Path| self.worktrees.iter().any(|t| t.path == w && t.branch.rsplit('/').next().and_then(naming::leading_ticket).as_deref() == Some(ticket));
        match holds {
            Some(w) if w != self.root => {
                n.places.retain(|p| !matches!(p, Place::Existing(_)));
                n.places.insert(0, Place::Existing(w.into()));
            }
            Some(w) if on_it(w) => n.places.sort_by_key(|p| !matches!(p, Place::Main)),
            _ => {}
        }
        n.places
    }

    pub(super) fn next_key(&mut self, k: KeyEvent) {
        let Some(Dialog::Next(n)) = &mut self.dialog else { return };
        if n.editing {
            match k.code {
                KeyCode::Enter | KeyCode::Esc => n.editing = n.command.trim().is_empty(),
                KeyCode::Backspace => drop(n.command.pop()),
                KeyCode::Char(c) if !k.modifiers.contains(KeyModifiers::CONTROL) => n.command.push(c),
                _ => {}
            }
            return;
        }
        match k.code {
            KeyCode::Esc | KeyCode::Char('c') if k.code == KeyCode::Esc || k.modifiers.contains(KeyModifiers::CONTROL) => self.dialog = None,
            KeyCode::Char('e') if !n.command.is_empty() => n.editing = true,
            KeyCode::Char('w') if matches!(n.act, Act::Start(_)) => {
                n.place = (n.place + 1) % n.places.len();
                let ticket = n.ticket.clone();
                n.warn(self.work.get(&ticket), &self.root);
            }
            KeyCode::Char('f') if n.other.is_some() => {
                let ticket = n.ticket.clone();
                if let Some(o) = n.other.take() {
                    // A new session knows nothing of the last one, so each has its own command.
                    let was = std::mem::replace(&mut n.command, o.1);
                    n.other = Some((std::mem::replace(&mut n.act, o.0), was));
                }
                n.warn(self.work.get(&ticket), &self.root);
            }
            KeyCode::Enter => {
                if let Some(Dialog::Next(n)) = self.dialog.take() {
                    self.take_step(n);
                }
            }
            _ => {}
        }
    }

    fn take_step(&mut self, n: Next) {
        match n.act {
            Act::Start(kind) => {
                let mut s = NewSession::new(&self.worktrees);
                (s.kind, s.ticket, s.places, s.place) = (kind, n.ticket, n.places, n.place);
                self.start_session(s, Some(n.command.trim().into()));
            }
            Act::Tell(id) => {
                self.select(id.clone(), true);
                self.send_message(id, n.command.trim().into());
            }
            Act::Open(id) => self.select(id, true),
            Act::ReadPlan => {
                self.show_ticket(n.ticket);
                self.open_plan();
            }
            Act::Pr(id) => {
                self.show_prs();
                self.select_pr(Some(id));
            }
            Act::Tidy => self.tidy(),
        }
    }
}

const NO_PLAN: &str = "The plan isn't there yet, so Claude won't find it. Press w for somewhere else.";

impl Next {
    /// Says so if a new session wouldn't have the plan to work from.
    fn warn(&mut self, work: Option<&Work>, root: &Path) {
        self.notes.retain(|(_, n)| n != NO_PLAN);
        let Some(w) = work.filter(|w| w.plan.is_some() && matches!(self.act, Act::Start(Some(Kind::Implement)))) else { return };
        let s = set::get();
        let has = |p: &Path| w.folder.file_name().is_some_and(|f| p.join(s.text(Id::Folder)).join(f).join(s.text(Id::PlanFile)).is_file());
        let here = match &self.places[self.place] {
            Place::Existing(p) => has(p),
            Place::Main => w.on_main || has(root),
            Place::NewWorktree => w.on_main,
        };
        if !here {
            self.notes.push((true, NO_PLAN.into()));
        }
    }
}
