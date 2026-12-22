//! The window that searches old chats.
use super::*;
use crate::chats::{Hit, Library};

#[derive(Default)]
pub struct Chats {
    pub query: String,
    /// Sessions that match, with what was said if it wasn't only the title.
    pub shown: Vec<(String, Option<Hit>)>,
    pub at: usize,
    pub busy: bool,
    /// Only sessions on this ticket.
    pub ticket: Option<String>,
    found: Vec<Hit>,
}

/// Shorter searches would match nearly everything.
const FROM: usize = 3;
const MOST: usize = 200;

pub(super) type Job = (Vec<Worktree>, String);

impl App {
    pub(super) fn open_chats(&mut self) {
        self.dialog = Some(Dialog::Chats(Chats::default()));
        self.list_chats();
        // Reads them now, so they're ready by the time you've typed something.
        self.ask_chats(String::new());
    }

    fn ask_chats(&mut self, query: String) {
        // Absent in tests.
        if self.diffs.is_none() {
            return;
        }
        let tx = self.tx.clone();
        let jobs = self.chat_jobs.get_or_insert_with(|| {
            let (ask, rx) = channel::<Job>();
            std::thread::spawn(move || {
                let mut library = Library::default();
                while let Ok(mut job) = rx.recv() {
                    while let Ok(newer) = rx.try_recv() {
                        job = newer;
                    }
                    let (worktrees, query) = job;
                    library.update(&sessions::transcripts(&worktrees));
                    let hits = library.search(&query, MOST);
                    if !query.is_empty() && tx.send(Msg::Chats(query, hits)).is_err() {
                        return;
                    }
                }
            });
            ask
        });
        let _ = jobs.send((self.worktrees.clone(), query));
    }

    pub fn found_chats(&mut self, query: String, found: Vec<Hit>) {
        if let Some(Dialog::Chats(c)) = &mut self.dialog
            && c.query.trim() == query
        {
            (c.busy, c.found) = (false, found);
            self.list_chats();
        }
    }

    fn list_chats(&mut self) {
        let Some(Dialog::Chats(c)) = &self.dialog else { return };
        let on = |s: &&Session| c.ticket.as_ref().is_none_or(|t| *t == s.ticket);
        let shown: Vec<(String, Option<Hit>)> = if c.query.trim().is_empty() {
            self.sessions.iter().filter(on).map(|s| (s.id.clone(), None)).collect()
        } else {
            let words: Vec<String> = c.query.to_lowercase().split_whitespace().map(String::from).collect();
            let titled = |s: &&Session| words.iter().all(|w| s.title.to_lowercase().contains(w.as_str()));
            let hit = |id: &str| c.found.iter().find(|h| h.session == id).cloned();
            let titles = self.all.iter().filter(on).filter(titled).map(|s| (s.id.clone(), hit(&s.id)));
            let said = c.found.iter().filter_map(|h| Some((self.all.iter().find(|s| s.id == h.session).filter(on)?, h)));
            titles.chain(said.filter(|(s, _)| !titled(s)).map(|(s, h)| (s.id.clone(), Some(h.clone())))).collect()
        };
        let was = c.shown.get(c.at).map(|(id, _)| id.clone()).filter(|_| c.at > 0);
        let at = was.and_then(|w| shown.iter().position(|(id, _)| *id == w)).unwrap_or(0);
        if let Some(Dialog::Chats(c)) = &mut self.dialog {
            (c.shown, c.at) = (shown, at);
        }
    }

    fn chats_typed(&mut self) {
        let Some(Dialog::Chats(c)) = &mut self.dialog else { return };
        let query = c.query.trim().to_string();
        c.at = 0;
        c.busy = query.chars().count() >= FROM;
        c.found.clear();
        if c.busy {
            // Tests have nothing to ask, and answer for themselves.
            self.ask_chats(query);
        }
        self.list_chats();
    }

    pub(super) fn chats_paste(&mut self, text: &str) {
        if let Some(Dialog::Chats(c)) = &mut self.dialog {
            c.query.extend(text.chars().map(|c| if c.is_control() { ' ' } else { c }));
            self.chats_typed();
        }
    }

    pub(super) fn chats_key(&mut self, k: KeyEvent) {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let ticket = self.current().map(|s| s.ticket.clone()).filter(|t| !t.is_empty());
        let Some(Dialog::Chats(c)) = &mut self.dialog else { return };
        let last = c.shown.len().saturating_sub(1);
        match k.code {
            KeyCode::Esc => self.dialog = None,
            KeyCode::Char('c') if ctrl => self.dialog = None,
            KeyCode::Up => c.at = c.at.saturating_sub(1),
            KeyCode::Down => c.at = (c.at + 1).min(last),
            KeyCode::PageUp => c.at = c.at.saturating_sub(5),
            KeyCode::PageDown => c.at = (c.at + 5).min(last),
            KeyCode::Tab => {
                c.ticket = if c.ticket.is_some() { None } else { ticket };
                c.at = 0;
                self.list_chats();
            }
            KeyCode::Char('y') if ctrl => self.quote_chat(),
            KeyCode::Char('u') if ctrl => {
                c.query.clear();
                self.chats_typed();
            }
            KeyCode::Backspace => {
                c.query.pop();
                self.chats_typed();
            }
            KeyCode::Char(x) if !ctrl => {
                c.query.push(x);
                self.chats_typed();
            }
            KeyCode::Enter => {
                let Some((id, _)) = c.shown.get(c.at).cloned() else { return };
                self.dialog = None;
                if self.all.iter().any(|s| s.id == id && s.archived) && !self.show_archived {
                    self.show_archived = true;
                    self.relist();
                }
                self.select(id, true);
            }
            _ => {}
        }
    }

    /// Leaves what was said in the prompt of the chat you're in, for you to add to.
    fn quote_chat(&mut self) {
        let Some(Dialog::Chats(c)) = &self.dialog else { return };
        let Some((from, Some(hit))) = c.shown.get(c.at) else { return self.say("Pick something that was said first.") };
        let title = self.all.iter().find(|s| s.id == *from).map_or("", |s| &s.title);
        let text = quote(title, hit);
        let Some(id) = self.current().map(|s| s.id.clone()) else { return };
        if self.is_elsewhere(&id) {
            return self.say("This session is open in another terminal, so there's nowhere to copy it to.");
        }
        self.dialog = None;
        self.leave_prs();
        self.show_chat();
        if !self.terms.contains_key(&id) {
            self.open_session();
        }
        self.leave_in_prompt(id, text);
        self.say("Copied into the chat. Add what you want to say about it, then press Enter.");
    }
}

fn quote(title: &str, hit: &Hit) -> String {
    const MOST: usize = 1500;
    let mut out = format!("From an earlier session, \"{title}\", {}:\n", crate::ui::ago(hit.at));
    for m in &hit.around {
        let mut text: String = m.text.chars().take(MOST).collect();
        if m.text.chars().count() > MOST {
            text += " …";
        }
        out += &format!("\n{}: {}\n", if m.you { "Me" } else { "Claude" }, text.replace('\n', "\n  "));
    }
    out + "\n"
}
