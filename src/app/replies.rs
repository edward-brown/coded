//! Notices when you reply to Claude, and keeps what the files looked like then.
use super::*;
use crate::since::{self, Reply};

/// Taken as you pressed Enter. It only counts once Claude has the message.
pub(super) struct Pending {
    at: i64,
    reply: Option<Reply>,
}

impl App {
    fn replies_folder() -> Option<PathBuf> {
        Some(Self::layout_file()?.with_file_name("replies"))
    }

    pub fn load_replies(&mut self) {
        self.replies = Self::replies_folder().map(|f| since::load(&f)).unwrap_or_default().into_iter().collect();
    }

    /// The reply that the current session's changes are counted from.
    pub fn reply(&self) -> Option<&Reply> {
        let w = self.worktree();
        self.replies.get(self.selected.as_ref()?).filter(|r| r.worktree == w)
    }

    /// Call this just before Claude gets a message. One sent while it's working is part of the same turn.
    pub(super) fn about_to_reply(&mut self, id: &str) {
        if !matches!(self.status(id), Status::Working | Status::Asking) {
            self.record_reply(id);
        }
    }

    fn record_reply(&mut self, id: &str) {
        // Absent in tests.
        if self.diffs.is_none() {
            return;
        }
        let Some(worktree) = self.sessions.iter().find(|s| s.id == id).map(|s| s.worktree.clone()) else { return };
        let Some(folder) = Self::replies_folder() else { return };
        self.next_id += 1;
        let store = folder.join(format!("{}-{}-{}", now(), std::process::id(), self.next_id));
        let (tx, id, at) = (self.tx.clone(), id.to_string(), now());
        if let Some(Pending { reply: Some(r), .. }) = self.pending.insert(id.clone(), Pending { at, reply: None }) {
            r.forget();
        }
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Recorded(id, at, Reply::take(&worktree, store, at).ok()));
        });
    }

    pub(super) fn recorded(&mut self, id: String, at: i64, reply: Option<Reply>) {
        match (self.pending.get_mut(&id).filter(|p| p.at == at), reply) {
            (Some(p), Some(r)) => p.reply = Some(r),
            (Some(_), None) => drop(self.pending.remove(&id)),
            // You've pressed Enter again since.
            (None, Some(r)) => r.forget(),
            (None, None) => {}
        }
        self.settle_replies();
    }

    /// Replies from another terminal, or that began some other way, are noticed as Claude starts work.
    pub(super) fn spot_replies(&mut self, was: &HashMap<String, Live>) {
        let started: Vec<String> = self
            .live
            .iter()
            .filter(|(id, l)| l.status == Status::Working && was.get(*id).is_none_or(|w| w.status == Status::Ready))
            .filter(|(id, _)| !self.pending.contains_key(*id) && self.replies.get(*id).is_none_or(|r| now() - r.at > 15))
            .map(|(id, _)| id.clone())
            .collect();
        for id in started {
            self.record_reply(&id);
        }
    }

    pub(super) fn settle_replies(&mut self) {
        let mut waiting = std::mem::take(&mut self.pending);
        let mut changed = false;
        waiting.retain(|id, p| {
            let Some(r) = &p.reply else { return true };
            let said = self.all.iter().find(|s| &s.id == id).and_then(|s| s.said.as_ref()).is_some_and(|(at, _)| *at >= p.at - 1);
            if said || self.status(id) == Status::Working {
                if let Some(f) = Self::replies_folder() {
                    let _ = since::save(&f, id, r);
                }
                if let Some(old) = self.replies.insert(id.clone(), r.clone()) {
                    old.forget();
                }
                changed = true;
                return false;
            }
            // Enter did something else, such as open a menu.
            if now() - p.at > 60 {
                r.forget();
                return false;
            }
            true
        });
        self.pending = waiting;
        if changed {
            self.want_diffs();
        }
    }
}
