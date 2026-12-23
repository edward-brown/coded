//! One `claude` or shell process in a pseudo-terminal, with its screen kept in memory.
use anyhow::Result;
use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use std::io::{Read, Write};
use std::num::NonZeroU16;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

const SCROLLBACK: usize = 5000;

/// What's in Claude's prompt.
#[derive(Clone, Debug, PartialEq)]
pub enum Prompt {
    /// Not on screen. Claude is starting, or asking something.
    Missing,
    Empty,
    Holds(String),
}

/// Finds the prompt between its two rules. Hints in it are faint, with the cursor on their first letter.
fn prompt_in(s: &vt100::Screen) -> Prompt {
    let (rows, cols) = s.size();
    let (rows, cols) = (rows.get(), cols.get());
    let text = |r: u16, c: u16| s.cell(r, c).map_or("", |c| c.contents());
    let rule = |r: u16| text(r, 0) == "─" && text(r, 1) == "─";
    let Some(top) = (1..rows).rev().find(|r| matches!(text(*r, 0), "❯" | ">") && rule(r - 1)) else { return Prompt::Missing };
    let Some(end) = (top + 1..rows).find(|r| rule(*r)) else { return Prompt::Missing };
    let (mut all, mut typed) = (String::new(), false);
    for r in top..end {
        for c in 1..cols {
            let Some(cell) = s.cell(r, c).filter(|c| !c.is_wide_continuation()) else { continue };
            let t = if cell.has_contents() { cell.contents() } else { " " };
            typed |= !t.trim().is_empty() && !cell.dim() && !cell.inverse();
            all.push_str(t);
        }
        all.push('\n');
    }
    if typed { Prompt::Holds(all) } else { Prompt::Empty }
}

/// Answers the few questions programs ask a terminal at startup.
#[derive(Default)]
struct Replies(Vec<u8>);

impl vt100::Callbacks for Replies {
    fn unhandled_csi(&mut self, screen: &mut vt100::Screen, i1: Option<u8>, _: Option<u8>, params: &[&[u16]], c: char) {
        match (i1, c, params.first().and_then(|p| p.first())) {
            (None, 'c', _) => self.0.extend(b"\x1b[?62;22c"),
            (None, 'n', Some(6)) => {
                let (r, c) = screen.cursor_position();
                self.0.extend(format!("\x1b[{};{}R", r + 1, c + 1).bytes());
            }
            _ => {}
        }
    }
}

type Parser = vt100::Parser<Replies>;

pub struct Term {
    pub pid: Option<u32>,
    pub started: std::time::Instant,
    parser: Arc<Mutex<Parser>>,
    writer: Arc<Mutex<Box<dyn Write + Send>>>,
    master: Box<dyn MasterPty + Send>,
    killer: Box<dyn portable_pty::ChildKiller + Send + Sync>,
    size: (u16, u16),
}

fn at_least_one(n: u16) -> NonZeroU16 {
    NonZeroU16::new(n).unwrap_or(NonZeroU16::MIN)
}

fn new_parser(rows: u16, cols: u16) -> Parser {
    Parser::new_with_callbacks(at_least_one(rows), at_least_one(cols), SCROLLBACK, Replies::default())
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Term {
    /// `on_event(false)` runs after output arrives, `on_event(true)` once the process has ended.
    pub fn start(
        program: &str,
        args: &[String],
        cwd: &Path,
        (rows, cols): (u16, u16),
        on_event: impl Fn(bool) + Send + 'static,
    ) -> Result<Self> {
        let size = PtySize { rows: rows.max(2), cols: cols.max(20), pixel_width: 0, pixel_height: 0 };
        let pair = native_pty_system().openpty(size)?;
        let mut cmd = CommandBuilder::new(program);
        cmd.args(args);
        cmd.cwd(cwd);
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        // So a coded started from inside a Claude session doesn't pass itself off as part of it.
        for v in ["CLAUDECODE", "CLAUDE_CODE_CHILD_SESSION", "CLAUDE_CODE_SESSION_ID", "TERM_PROGRAM", "TMUX"] {
            cmd.env_remove(v);
        }
        let mut child = pair.slave.spawn_command(cmd)?;
        drop(pair.slave);
        let parser = Arc::new(Mutex::new(new_parser(size.rows, size.cols)));
        let mut reader = pair.master.try_clone_reader()?;
        let writer = Arc::new(Mutex::new(pair.master.take_writer()?));
        let (pid, killer) = (child.process_id(), child.clone_killer());
        let (p, w) = (parser.clone(), writer.clone());
        std::thread::spawn(move || {
            let mut buf = [0u8; 16384];
            while let Ok(n @ 1..) = reader.read(&mut buf) {
                let mut parser = lock(&p);
                if catch_unwind(AssertUnwindSafe(|| parser.process(&buf[..n]))).is_err() {
                    let (r, c) = parser.screen().size();
                    *parser = new_parser(r.get(), c.get());
                }
                let reply = std::mem::take(&mut parser.callbacks_mut().0);
                drop(parser);
                if !reply.is_empty() {
                    let _ = lock(&w).write_all(&reply);
                }
                on_event(false);
            }
            let _ = child.wait();
            on_event(true);
        });
        Ok(Self {
            pid,
            started: std::time::Instant::now(),
            parser,
            writer,
            master: pair.master,
            killer,
            size: (size.rows, size.cols),
        })
    }

    pub fn resize(&mut self, rows: u16, cols: u16) {
        let (rows, cols) = (rows.max(2), cols.max(20));
        if self.size != (rows, cols) {
            self.size = (rows, cols);
            lock(&self.parser).screen_mut().set_size(at_least_one(rows), at_least_one(cols));
            let _ = self.master.resize(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 });
        }
    }

    fn send(&self, bytes: &[u8]) {
        let mut w = lock(&self.writer);
        let _ = w.write_all(bytes);
        let _ = w.flush();
    }

    pub fn key(&self, k: KeyEvent) {
        let app_cursor = {
            let mut p = lock(&self.parser);
            p.screen_mut().set_scrollback(0);
            p.screen().application_cursor()
        };
        self.send(&encode_key(k, app_cursor));
    }

    pub fn paste(&self, text: &str) {
        let text = text.replace("\r\n", "\r").replace('\n', "\r");
        if lock(&self.parser).screen().bracketed_paste() {
            self.send(format!("\x1b[200~{text}\x1b[201~").as_bytes());
        } else {
            self.send(text.as_bytes());
        }
    }

    pub fn prompt(&self) -> Prompt {
        let mut p = lock(&self.parser);
        // You may have scrolled back.
        let back = p.screen().scrollback();
        p.screen_mut().set_scrollback(0);
        let found = prompt_in(p.screen());
        p.screen_mut().set_scrollback(back);
        found
    }

    /// Passes the mouse on if the program asked for it, otherwise scrolls back through its output.
    pub fn mouse(&self, m: MouseEvent, area: Rect) {
        let mut p = lock(&self.parser);
        let wheel = match m.kind {
            MouseEventKind::ScrollUp => 3isize,
            MouseEventKind::ScrollDown => -3,
            _ => 0,
        };
        if p.screen().mouse_protocol_mode() != vt100::MouseProtocolMode::None {
            drop(p);
            let button = |b| match b {
                MouseButton::Left => 0,
                MouseButton::Middle => 1,
                MouseButton::Right => 2,
            };
            let (code, end) = match m.kind {
                MouseEventKind::ScrollUp => (64, 'M'),
                MouseEventKind::ScrollDown => (65, 'M'),
                MouseEventKind::Down(b) => (button(b), 'M'),
                MouseEventKind::Up(b) => (button(b), 'm'),
                MouseEventKind::Drag(b) => (button(b) + 32, 'M'),
                _ => return,
            };
            let (x, y) = (m.column.saturating_sub(area.x) + 1, m.row.saturating_sub(area.y) + 1);
            self.send(format!("\x1b[<{code};{x};{y}{end}").as_bytes());
        } else if wheel != 0 {
            let at = p.screen().scrollback().saturating_add_signed(wheel);
            p.screen_mut().set_scrollback(at);
        }
    }

    #[cfg(test)]
    pub fn contents(&self) -> String {
        lock(&self.parser).screen().contents()
    }

    /// The last few lines on screen, to explain a process that ended straight away.
    pub fn last_words(&self) -> String {
        let text = lock(&self.parser).screen().contents();
        let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
        lines[lines.len().saturating_sub(8)..].join("\n")
    }

    /// Whether what's running has asked for the mouse.
    pub fn wants_mouse(&self) -> bool {
        lock(&self.parser).screen().mouse_protocol_mode() != vt100::MouseProtocolMode::None
    }

    /// Back through what has gone off the top, or down again.
    pub fn scroll(&self, by: isize) {
        let mut p = lock(&self.parser);
        let at = p.screen().scrollback().saturating_add_signed(by);
        p.screen_mut().set_scrollback(at);
    }

    /// The words on some rows of the screen as you see it, with lines that were wrapped joined up again.
    pub fn text_of(&self, from: u16, to: u16) -> String {
        let p = lock(&self.parser);
        let cols = p.screen().size().1.get();
        let text = p.screen().contents_between(from, 0, to, cols);
        text.lines().map(str::trim_end).collect::<Vec<_>>().join("\n").trim_matches('\n').into()
    }

    /// The process group it's taking keys for, which is the shell itself while nothing else is running.
    pub fn leader(&self) -> Option<i32> {
        self.master.process_group_leader()
    }

    pub fn kill(&mut self) {
        let _ = self.killer.kill();
    }

    /// Draws the screen and returns where the cursor goes.
    pub fn draw(&self, area: Rect, buf: &mut Buffer, base: Style) -> Option<Position> {
        let p = lock(&self.parser);
        let s = p.screen();
        let (rows, cols) = s.size();
        for r in 0..rows.get().min(area.height) {
            for c in 0..cols.get().min(area.width) {
                let (Some(cell), Some(out)) = (s.cell(r, c), buf.cell_mut((area.x + c, area.y + r))) else { continue };
                if cell.is_wide_continuation() {
                    out.set_symbol("");
                    continue;
                }
                let mut st = base;
                if let Some(f) = color(cell.fgcolor()) {
                    st = st.fg(f);
                }
                if let Some(b) = color(cell.bgcolor()) {
                    st = st.bg(b);
                }
                for (on, m) in [
                    (cell.bold(), Modifier::BOLD),
                    (cell.dim(), Modifier::DIM),
                    (cell.italic(), Modifier::ITALIC),
                    (cell.underline(), Modifier::UNDERLINED),
                    (cell.inverse(), Modifier::REVERSED),
                ] {
                    if on {
                        st = st.add_modifier(m);
                    }
                }
                out.set_symbol(if cell.has_contents() { cell.contents() } else { " " }).set_style(st);
            }
        }
        let (r, c) = s.cursor_position();
        (!s.hide_cursor() && s.scrollback() == 0 && r < area.height && c < area.width)
            .then(|| Position::new(area.x + c, area.y + r))
    }
}

impl Drop for Term {
    fn drop(&mut self) {
        self.kill();
    }
}

fn color(c: vt100::Color) -> Option<Color> {
    match c {
        vt100::Color::Default => None,
        vt100::Color::Idx(i) => Some(Color::Indexed(i)),
        vt100::Color::Rgb(r, g, b) => Some(Color::Rgb(r, g, b)),
    }
}

fn encode_key(k: KeyEvent, app_cursor: bool) -> Vec<u8> {
    let (ctrl, alt, shift) = (
        k.modifiers.contains(KeyModifiers::CONTROL),
        k.modifiers.contains(KeyModifiers::ALT),
        k.modifiers.contains(KeyModifiers::SHIFT),
    );
    let modifier = 1 + shift as u8 + 2 * alt as u8 + 4 * ctrl as u8;
    let letter = |c: char| match (modifier, app_cursor) {
        (1, true) => format!("\x1bO{c}"),
        (1, false) => format!("\x1b[{c}"),
        (m, _) => format!("\x1b[1;{m}{c}"),
    };
    let tilde = |n: u8| if modifier == 1 { format!("\x1b[{n}~") } else { format!("\x1b[{n};{modifier}~") };
    let special = match k.code {
        KeyCode::Up => letter('A'),
        KeyCode::Down => letter('B'),
        KeyCode::Right => letter('C'),
        KeyCode::Left => letter('D'),
        KeyCode::Home => letter('H'),
        KeyCode::End => letter('F'),
        KeyCode::Insert => tilde(2),
        KeyCode::Delete => tilde(3),
        KeyCode::PageUp => tilde(5),
        KeyCode::PageDown => tilde(6),
        KeyCode::BackTab => "\x1b[Z".into(),
        KeyCode::F(n @ 1..=4) => format!("\x1bO{}", (b'P' + n - 1) as char),
        KeyCode::F(n @ 5..=12) => tilde([15, 17, 18, 19, 20, 21, 23, 24][n as usize - 5]),
        // Claude Code reads Escape then Enter as "new line".
        KeyCode::Enter if shift || alt => "\x1b\r".into(),
        _ => String::new(),
    };
    if !special.is_empty() {
        return special.into_bytes();
    }
    let mut out = Vec::new();
    if alt {
        out.push(0x1b);
    }
    match k.code {
        KeyCode::Char(c) if ctrl => match c.to_ascii_lowercase() {
            c @ 'a'..='z' => out.push(c as u8 & 0x1f),
            ' ' | '@' | '2' => out.push(0),
            '[' | '3' => out.push(0x1b),
            '\\' | '4' => out.push(0x1c),
            ']' | '5' => out.push(0x1d),
            '^' | '6' => out.push(0x1e),
            '_' | '-' | '/' | '7' => out.push(0x1f),
            c => out.extend(c.to_string().bytes()),
        },
        KeyCode::Char(c) => out.extend(c.to_string().bytes()),
        KeyCode::Enter => out.push(b'\r'),
        KeyCode::Tab => out.push(b'\t'),
        KeyCode::Backspace => out.push(if ctrl { 0x17 } else { 0x7f }),
        KeyCode::Esc => out.push(0x1b),
        _ => out.clear(),
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn enc(code: KeyCode, m: KeyModifiers) -> Vec<u8> {
        encode_key(KeyEvent::new(code, m), false)
    }

    #[test]
    fn reads_claudes_prompt() {
        let read = |middle: &str| {
            let mut p = new_parser(8, 40);
            let rule = "─".repeat(40);
            p.process(format!("❯ an old message\r\n\r\n{rule}\r\n{middle}\r\n{rule}\r\n  auto mode on").as_bytes());
            prompt_in(p.screen())
        };
        assert_eq!(read("❯\u{a0}\x1b[7m \x1b[0m"), Prompt::Empty);
        assert_eq!(read("❯\u{a0}\x1b[7mP\x1b[0;2mress up to edit queued messages\x1b[0m"), Prompt::Empty);
        assert!(matches!(read("❯\u{a0}one\r\n  two\x1b[7m \x1b[0m"), Prompt::Holds(t) if t.contains("one") && t.contains("two")));
        // A question has no rule right above its answers.
        assert_eq!(read(" Do you want to create a.txt?\r\n ❯ 1. Yes\r\n   2. No"), Prompt::Missing);
        assert_eq!(read("Do you want to?\r\n❯ 1. Yes"), Prompt::Missing);
    }

    #[test]
    fn encodes_the_keys_claude_uses() {
        assert_eq!(enc(KeyCode::Char('c'), KeyModifiers::CONTROL), b"\x03");
        assert_eq!(enc(KeyCode::Char('é'), KeyModifiers::NONE), "é".as_bytes());
        assert_eq!(enc(KeyCode::Char('b'), KeyModifiers::ALT), b"\x1bb");
        assert_eq!(enc(KeyCode::BackTab, KeyModifiers::SHIFT), b"\x1b[Z");
        assert_eq!(enc(KeyCode::Enter, KeyModifiers::SHIFT), b"\x1b\r");
        assert_eq!(enc(KeyCode::Up, KeyModifiers::NONE), b"\x1b[A");
        assert_eq!(enc(KeyCode::Left, KeyModifiers::ALT), b"\x1b[1;3D");
        assert_eq!(enc(KeyCode::Backspace, KeyModifiers::NONE), b"\x7f");
    }
}
