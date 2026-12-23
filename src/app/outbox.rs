//! Messages on their way to a session. Claude has to be able to take them, and they mustn't end up answering
//! a question it has just asked, so nothing is sent until it has been seen in the prompt.
use super::*;
use crate::term::Prompt;

pub(super) struct Outgoing {
    id: String,
    text: String,
    /// Otherwise it's left in the prompt for you to send.
    send: bool,
    /// Where these came from, to put them back if they can't be sent.
    comments: Option<(PathBuf, Vec<Note>)>,
    pasted: Option<Instant>,
}

/// How long Claude gets to show what was pasted.
const PASTE: Duration = Duration::from_secs(3);

enum Next {
    Wait,
    Paste,
    Send,
    /// Left in the prompt with whatever else is there.
    Leave,
    /// It never arrived.
    Retry,
}

impl Outgoing {
    fn next(&self, asking: bool, prompt: &Prompt) -> Next {
        match (self.pasted, prompt) {
            (None, _) if asking => Next::Wait,
            (None, _) if !self.send => Next::Paste,
            (None, Prompt::Empty) => Next::Paste,
            (None, _) => Next::Wait,
            (Some(_), Prompt::Holds(t)) if shows(t, &self.text) => Next::Send,
            (Some(at), _) if at.elapsed() < PASTE => Next::Wait,
            (Some(_), Prompt::Holds(_)) => Next::Leave,
            (Some(_), Prompt::Empty) => Next::Retry,
            // Something is in front of the prompt. What was pasted is still there underneath.
            (Some(_), Prompt::Missing) => Next::Wait,
        }
    }
}

/// Whether the prompt holds this text and nothing before it. Claude shortens long ones to "[Pasted text #1 +3 lines]".
fn shows(prompt: &str, text: &str) -> bool {
    let bare = |t: &str| t.chars().filter(|c| !c.is_whitespace()).collect::<String>();
    let (prompt, text) = (bare(prompt), bare(text));
    let short = prompt.starts_with("[Pastedtext") && prompt.ends_with(']') && prompt.matches('[').count() == 1;
    // A long one can scroll inside the prompt, so its end will do.
    short || prompt == text || (prompt.chars().count() > 40 && text.ends_with(&prompt))
}

impl App {
    /// Leaves text in a session's prompt once it can take it. You press Enter to send.
    pub(super) fn leave_in_prompt(&mut self, id: String, text: String) {
        self.outbox.push(Outgoing { id, text, send: false, comments: None, pasted: None });
        self.send_waiting();
    }

    /// Sends a message to a session that's open or opening.
    pub(super) fn send_message(&mut self, id: String, text: String) {
        self.outbox.push(Outgoing { id, text, send: true, comments: None, pasted: None });
        self.say("Sending it to Claude");
        self.send_waiting();
    }

    /// Sends comments to the selected session, starting it if it has to. You stay where you are.
    pub(super) fn send_comments(&mut self, worktree: PathBuf, mut notes: Vec<Note>) {
        // The lines may have moved since you wrote about them.
        notes.iter_mut().for_each(|n| n.follow(&worktree));
        let Some(id) = self.selected.clone() else { return self.keep(worktree, notes) };
        if self.is_elsewhere(&id) {
            self.keep(worktree, notes);
            return self.say("This session is open in another terminal, so your comment is kept in Changes.");
        }
        let text = notes.iter().map(|n| self.comment_text(&id, &worktree, n)).collect::<Vec<_>>();
        // A gap makes it clear where each one ends, if any has several lines.
        let text = text.join(if notes.iter().any(|n| n.text.contains('\n')) { "\n\n" } else { "\n" });
        if !self.terms.contains_key(&id) {
            self.open_session();
        }
        let many = notes.len() > 1;
        self.outbox.push(Outgoing { id: id.clone(), text, send: true, comments: Some((worktree, notes)), pasted: None });
        self.say(match (self.status(&id), self.terms.get(&id).map(|t| t.prompt())) {
            (Status::Asking, _) => "Claude is asking you something. This goes once you've answered.",
            (_, Some(Prompt::Holds(_))) if self.outbox.iter().filter(|o| o.id == id).count() == 1 => {
                "You have a half-written message in the chat. This goes once you've sent or cleared it."
            }
            _ if many => "Sending your comments to Claude",
            _ => "Sending your comment to Claude",
        });
        self.send_waiting();
    }

    /// Keeps comments beside the code, to send later.
    pub fn keep(&mut self, worktree: PathBuf, notes: Vec<Note>) {
        let scope = self.first_scope();
        let r = self.reviews.entry(worktree.clone()).or_insert_with(|| Review::on(scope));
        for n in notes {
            r.add_note(n, &self.seen);
        }
        if !self.prs.on {
            r.follow_notes(&worktree, &self.seen);
        }
    }

    /// Comments that are waiting for Claude to be able to take them.
    pub fn waiting(&self) -> usize {
        self.outbox.iter().filter_map(|o| Some(o.comments.as_ref()?.1.len())).sum()
    }

    /// Moves each session's next message along. Runs whenever Claude draws something.
    pub(super) fn send_waiting(&mut self) {
        let mut busy: Vec<String> = Vec::new();
        for mut o in std::mem::take(&mut self.outbox) {
            // One at a time for each session, in order.
            if busy.contains(&o.id) {
                self.outbox.push(o);
                continue;
            }
            let Some(t) = self.terms.get(&o.id) else {
                if self.start_when_known {
                    self.outbox.push(o);
                } else if let Some((worktree, notes)) = o.comments {
                    self.keep(worktree, notes);
                    self.say("Claude isn't running, so your comment is kept in Changes. S sends it.");
                }
                continue;
            };
            busy.push(o.id.clone());
            // Not known to be running yet, so it's still starting.
            let Some(live) = self.live.get(&o.id) else {
                self.outbox.push(o);
                continue;
            };
            match o.next(live.status == Status::Asking, &t.prompt()) {
                Next::Wait => {}
                Next::Paste => {
                    t.paste(&o.text);
                    if !o.send {
                        continue;
                    }
                    o.pasted = Some(Instant::now());
                }
                Next::Retry => o.pasted = None,
                Next::Send => {
                    self.about_to_reply(&o.id);
                    let Some(t) = self.terms.get(&o.id) else { continue };
                    t.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
                    let many = o.comments.as_ref().map(|c| c.1.len());
                    if let Some((worktree, notes)) = o.comments {
                        // They stay beside the code, to compare with what Claude does.
                        self.keep(worktree, notes.into_iter().map(|n| Note { sent: Some(now()), ..n }).collect());
                    }
                    self.say(match many {
                        None => "Sent it to Claude",
                        Some(1) => "Sent your comment to Claude",
                        Some(_) => "Sent your comments to Claude",
                    });
                    continue;
                }
                Next::Leave => {
                    self.say("Your message is in the chat with something else you typed, so it hasn't been sent.");
                    continue;
                }
            }
            self.outbox.push(o);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_sends_what_it_can_see_in_the_prompt() {
        let text = "src/a.cs line 1 (\"x\"): why?";
        let note = |pasted| Outgoing { id: "a".into(), text: text.into(), send: true, comments: Some((PathBuf::new(), vec![])), pasted };
        let holds = |t: &str| Prompt::Holds(t.into());
        let new = note(None);
        assert!(matches!(new.next(false, &Prompt::Empty), Next::Paste));
        // A question, or a message you're part way through.
        assert!(matches!(new.next(true, &Prompt::Empty), Next::Wait));
        assert!(matches!(new.next(false, &Prompt::Missing), Next::Wait));
        assert!(matches!(new.next(false, &holds("half a thought")), Next::Wait));

        let pasted = note(Some(Instant::now()));
        assert!(matches!(pasted.next(false, &holds("src/a.cs line 1\n(\"x\"): why?")), Next::Send));
        assert!(matches!(pasted.next(false, &holds("[Pasted text #2 +3 lines]")), Next::Send));
        assert!(matches!(pasted.next(false, &holds("oh src/a.cs line 1 (\"x\"): why?")), Next::Wait));
        // A question came up in between, so Enter would answer it.
        assert!(matches!(pasted.next(false, &Prompt::Missing), Next::Wait));

        let Some(old) = Instant::now().checked_sub(PASTE * 2) else { return };
        let late = note(Some(old));
        assert!(matches!(late.next(false, &Prompt::Missing), Next::Wait));
        assert!(matches!(late.next(false, &Prompt::Empty), Next::Retry));
        assert!(matches!(late.next(false, &holds("oh and")), Next::Leave));
    }
}
