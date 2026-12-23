//! Each chat's own terminal: your shell, in the worktree the chat is about.
use super::*;

pub struct Shell {
    pub term: Term,
    /// Where it was opened. You may have gone elsewhere in it since.
    pub dir: PathBuf,
    /// What's running in it, such as "dotnet watch". `None` when it's waiting for you to type.
    pub running: Option<String>,
    /// The process the terminal is taking keys for, when last checked.
    leader: Option<i32>,
    pub picked: Option<Picked>,
}

/// Lines you've dragged over, to give to Claude.
pub struct Picked {
    /// The rows of the screen, first to last.
    pub rows: (u16, u16),
    /// What each of those rows showed, to stop marking them once they've moved.
    pub shown: Vec<Vec<char>>,
    pub text: String,
}

impl Shell {
    pub fn new(term: Term, dir: PathBuf) -> Self {
        Self { term, dir, running: None, leader: None, picked: None }
    }
}

impl Picked {
    pub fn lines(&self) -> usize {
        self.text.lines().count()
    }
}

impl App {
    /// The terminal is in the main pane.
    pub fn on_shell(&self) -> bool {
        self.shell_on && !self.prs.on && !self.pipes.on && !self.items.on && !self.aws.on && self.file.is_none() && !self.reviewing && !self.on_ticket() && self.current().is_some()
    }

    /// What's on show was opened from the terminal, which is where Esc goes.
    pub fn from_shell(&self) -> bool {
        self.shell_on
    }

    /// This chat's terminal, if it has been opened.
    pub fn shell(&self) -> Option<&Shell> {
        self.shells.get(self.selected.as_ref()?)
    }

    /// Goes to this chat's terminal, starting it the first time, or back to the chat.
    pub(super) fn switch_shell(&mut self) {
        if self.on_shell() {
            return self.show_chat();
        }
        // A pull request's chat is a session like any other.
        if self.prs.on
            && let Some(id) = self.selected.clone()
        {
            self.select(id, false);
        }
        let Some(id) = self.selected.clone().filter(|_| self.current().is_some()) else {
            return self.say("Pick a session first. Its terminal opens in its worktree.");
        };
        self.show_chat();
        self.shell_on = true;
        if !self.shells.contains_key(&id) {
            self.start_shell(id);
        }
    }

    fn start_shell(&mut self, id: String) {
        let dir = Some(self.worktree()).filter(|d| d.is_dir()).unwrap_or(self.root.clone());
        let program = std::env::var("SHELL").ok().filter(|s| !s.is_empty()).unwrap_or("/bin/sh".into());
        let tx = self.tx.clone();
        let pid = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
        let ours = pid.clone();
        let on_event = move |ended| {
            let _ = tx.send(if ended { Msg::ShellEnded(ours.load(std::sync::atomic::Ordering::Relaxed)) } else { Msg::Output });
        };
        match Term::start(&program, &[], &dir, (self.areas.main.height, self.areas.main.width), on_event) {
            Ok(term) => {
                pid.store(term.pid.unwrap_or(0), std::sync::atomic::Ordering::Relaxed);
                self.shells.insert(id, Shell::new(term, dir));
            }
            Err(e) => {
                self.show_chat();
                self.say(format!("Couldn't start {program}: {e}"));
            }
        }
    }

    pub(super) fn shell_ended(&mut self, pid: u32) {
        let ended = |(_, s): &(&String, &Shell)| s.term.pid == Some(pid);
        let Some(id) = self.shells.iter().find(ended).map(|(id, _)| id.clone()) else { return };
        let Some(s) = self.shells.remove(&id) else { return };
        if self.selected.as_ref() != Some(&id) || !self.shell_on {
            return;
        }
        if s.term.started.elapsed() < Duration::from_secs(1) {
            let why = s.term.last_words();
            self.say(format!("The terminal closed straight away. {}", why.lines().last().unwrap_or("")));
        }
        // You may be reading a file you opened from it.
        if self.on_shell() {
            self.show_chat();
        }
        self.shell_on = false;
    }

    /// Notices what's running in each of them.
    pub(super) fn tick_shells(&mut self) {
        for s in self.shells.values_mut() {
            let leader = s.term.leader().filter(|l| Some(*l as u32) != s.term.pid);
            if leader != s.leader {
                s.leader = leader;
                s.running = leader.map(|l| name_of(l).unwrap_or("something".into()));
            }
        }
    }

    /// What quitting would stop: what's running, and the name of its worktree.
    pub fn running(&self) -> Vec<(String, String)> {
        let mut all: Vec<(String, String)> = self.shells.values().filter_map(|s| Some((s.running.clone()?, s.dir.file_name()?.to_string_lossy().into_owned()))).collect();
        all.sort();
        all
    }

    pub(super) fn shell_key(&mut self, k: KeyEvent) {
        let Some(id) = self.selected.clone() else { return };
        let half = self.areas.main.height as isize / 2;
        let Some(s) = self.shells.get_mut(&id) else {
            // It ended while something else was on show.
            return self.start_shell(id);
        };
        if let Some(p) = s.picked.take() {
            match k.code {
                KeyCode::Enter => return self.give_to_claude(id, p.text),
                KeyCode::Esc => return,
                _ => {}
            }
        }
        match k.code {
            KeyCode::PageUp if k.modifiers == KeyModifiers::SHIFT => s.term.scroll(half),
            KeyCode::PageDown if k.modifiers == KeyModifiers::SHIFT => s.term.scroll(-half),
            _ => s.term.key(k),
        }
    }

    /// Leaves it in Claude's prompt, for you to add your question and send.
    fn give_to_claude(&mut self, id: String, text: String) {
        if self.is_elsewhere(&id) {
            return self.say("This chat is open in another terminal, so it can't be given anything from here.");
        }
        self.show_chat();
        self.open_session();
        if !self.terms.contains_key(&id) && !self.start_when_known {
            return;
        }
        self.leave_in_prompt(id, format!("From my terminal:\n```\n{text}\n```\n"));
        self.say("It goes in Claude's prompt. Add your question, then press Enter.");
    }

    pub(super) fn shell_mouse(&mut self, m: MouseEvent, main: Rect) {
        let (x, y) = (m.column - main.x, m.row - main.y);
        let Some(s) = self.selected.as_ref().and_then(|id| self.shells.get_mut(id)) else { return };
        // Programs such as vim want it for themselves.
        if s.term.wants_mouse() || !matches!(m.kind, MouseEventKind::Down(MouseButton::Left)) {
            return s.term.mouse(m, main);
        }
        s.picked = None;
        self.drag = Some(Drag::Shell { from: (x, y) });
    }

    /// Picks the lines from where you pressed to where you are now.
    pub(super) fn pick_lines(&mut self, from: u16, to: u16) {
        let rows = (from.min(to), from.max(to));
        let shown = self.main_text.get(rows.0 as usize..=rows.1 as usize).unwrap_or(&[]).to_vec();
        let Some(s) = self.selected.as_ref().and_then(|id| self.shells.get_mut(id)) else { return };
        let text = s.term.text_of(rows.0, rows.1);
        s.picked = Some(Picked { rows, shown, text }).filter(|p| !p.text.trim().is_empty());
    }
}

/// "dotnet watch" from "/usr/local/bin/dotnet watch --project src/Web".
fn name_of(pid: i32) -> Option<String> {
    let out = std::process::Command::new("ps").args(["-o", "args=", "-p", &pid.to_string()]).stdin(std::process::Stdio::null()).output().ok()?;
    short_name(&String::from_utf8_lossy(&out.stdout))
}

fn short_name(args: &str) -> Option<String> {
    let base = |w: &str| w.rsplit('/').next().unwrap_or(w).to_string();
    let words: Vec<String> = args.split_whitespace().take(2).filter(|w| !w.starts_with('-')).map(base).collect();
    let name: String = words.join(" ").chars().filter(|c| !c.is_control()).take(30).collect();
    (!name.is_empty()).then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_what_is_running() {
        assert_eq!(short_name("/usr/local/bin/dotnet watch --project src/Web\n").as_deref(), Some("dotnet watch"));
        assert_eq!(short_name("node /opt/lib/pnpm.cjs dev").as_deref(), Some("node pnpm.cjs"));
        assert_eq!(short_name("sleep -x").as_deref(), Some("sleep"));
        assert_eq!(short_name(" \n"), None);
    }
}
