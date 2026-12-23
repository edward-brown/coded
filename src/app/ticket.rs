//! A ticket's page: how far it has got, and its sessions.
use super::*;
use crate::plan::Stage;

pub struct Ticket {
    pub id: String,
    /// The phase under the cursor.
    pub at: usize,
    pub scroll: usize,
    /// Bring the cursor back on screen.
    pub follow: bool,
}

impl App {
    /// A ticket's page is in the main pane.
    pub fn on_ticket(&self) -> bool {
        self.ticket.is_some() && !self.prs.on && !self.pipes.on && !self.items.on && !self.aws.on && self.file.is_none() && !self.reviewing
    }

    pub fn stage(&self, ticket: &str) -> Option<Stage> {
        Some(self.work.get(ticket)?.stage(self.ticket_pr(ticket).map(|p| p.id)))
    }

    /// Its open pull request, if they've been fetched.
    pub fn ticket_pr(&self, ticket: &str) -> Option<&crate::prs::Pr> {
        let its = |p: &&crate::prs::Pr| p.source.rsplit('/').next().and_then(naming::leading_ticket).as_deref() == Some(ticket);
        self.prs.list.iter().flatten().find(its)
    }

    /// Its sessions, newest first.
    pub fn ticket_sessions(&self, ticket: &str) -> Vec<&Session> {
        let mut all: Vec<&Session> = self.sessions.iter().filter(|s| s.ticket == ticket).collect();
        all.sort_by_key(|s| std::cmp::Reverse(s.last_active));
        all
    }

    pub(super) fn show_ticket(&mut self, id: String) {
        // Its files and changes come along with it.
        let newest = self.ticket_sessions(&id).first().map(|s| s.id.clone());
        if self.current().is_none_or(|s| s.ticket != id) && newest.is_some() {
            self.selected = newest;
        }
        self.show_chat();
        self.watch_current();
        self.open_tickets.insert(id.clone());
        // What you're most likely to want is the phase that has just been finished.
        let at = self.work.get(&id).and_then(|w| w.plan.as_ref()).map_or(0, |p| match p.next() {
            Some(n) if n > 0 && p.phases[n].tasks.iter().all(|t| !t.0) => n - 1,
            Some(n) => n,
            None => p.phases.len().saturating_sub(1),
        });
        self.want_live(&id);
        self.ticket = Some(Ticket { id, at, scroll: 0, follow: true });
        self.fetch_prs_for_ticket();
        self.want_items();
    }

    pub(super) fn fetch_prs_for_ticket(&mut self) {
        if self.prs.remote.is_some() && self.prs.asked.is_none_or(|t| t.elapsed() > Duration::from_secs(120)) {
            self.refresh_prs();
        }
    }

    /// Opens the plan at the phase under the cursor.
    pub(super) fn open_plan(&mut self) {
        let Some(t) = &self.ticket else { return };
        let Some(w) = self.work.get(&t.id) else { return };
        let line = w.plan.as_ref().and_then(|p| p.phases.get(t.at)).map(|p| p.line);
        let file = w.folder.join(set::get().text(if w.plan.is_some() { Id::PlanFile } else { Id::ResearchFile }));
        if !file.is_file() {
            return self.say("The plan is only on the main branch, so there's no file to open here.");
        }
        self.visit(file, line);
        if let Some(f) = &mut self.file {
            f.marked = None;
        }
    }

    pub(super) fn show_this_ticket(&mut self) {
        self.leave_prs();
        match self.current().map(|s| s.ticket.clone()).filter(|t| !t.is_empty()) {
            Some(t) => self.show_ticket(t),
            None => self.say("This session isn't on a ticket."),
        }
    }

    /// Clicking a ticket opens it, then closes it again.
    pub fn click_ticket(&mut self, id: String) {
        let on_it = self.ticket.as_ref().is_some_and(|t| t.id == id) && self.on_ticket();
        if self.open_tickets.contains(&id) && (on_it || !self.work.contains_key(&id)) {
            self.open_tickets.remove(&id);
        } else if self.work.contains_key(&id) {
            self.show_ticket(id);
        } else {
            self.open_tickets.insert(id);
        }
    }

    pub(super) fn ticket_key(&mut self, k: KeyEvent) {
        let page = self.areas.main.height.max(2) as isize - 1;
        let Some(t) = &mut self.ticket else { return };
        let plan = self.work.get(&t.id).and_then(|w| w.plan.as_ref());
        let last = plan.map_or(0, |p| p.phases.len().saturating_sub(1));
        let step = |t: &mut Ticket, by: isize| (t.at, t.follow) = (t.at.saturating_add_signed(by).min(last), true);
        match k.code {
            KeyCode::Up | KeyCode::Char('k') => step(t, -1),
            KeyCode::Down | KeyCode::Char('j') => step(t, 1),
            KeyCode::PageUp => t.scroll = t.scroll.saturating_add_signed(-page),
            KeyCode::PageDown => t.scroll += page as usize,
            KeyCode::Enter => {
                self.show_chat();
                self.open_session();
            }
            KeyCode::Char('p') => self.open_plan(),
            KeyCode::Char('N') => self.show_next(),
            KeyCode::Char('t') => {
                let Some(id) = self.ticket.as_ref().map(|t| t.id.clone()) else { return };
                match self.items.for_ticket(&id).cloned() {
                    // Once it's merged, closing it is what's left.
                    Some(i) => self.edit_status(i, (self.stage(&id) == Some(Stage::Merged)).then_some(Category::Closed)),
                    None => self.say("It isn't an open ticket in Azure DevOps."),
                }
            }
            KeyCode::Char('/') => self.command(k),
            KeyCode::Char('d') => self.show_changes_tab(),
            KeyCode::Tab => self.focus = Focus::Files,
            KeyCode::Esc => self.show_chat(),
            _ => {}
        }
    }
}
