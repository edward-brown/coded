//! State, and what each key, click and background update does to it.
use crate::files::Tree;
use crate::markdown::Row;
use crate::repo::{self, Change, Worktree};
use crate::sessions::{self, Live, Session, Status};
use crate::term::Term;
use crate::viewer::{self, Doc};
use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};
use ratatui::crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::Rect;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

pub enum Msg {
    Input(Event),
    Output,
    /// Session id at the start, and process id.
    Exited(String, u32),
    Scan { worktrees: Vec<Worktree>, sessions: Vec<Session>, live: Option<HashMap<String, Live>> },
    Changes(PathBuf, BTreeMap<PathBuf, Change>),
    Doc(u64, Doc),
    FileList(PathBuf, Vec<String>),
}

#[derive(PartialEq, Clone, Copy)]
pub enum Focus {
    Main,
    Files,
}

pub enum PickKind {
    File,
    Session,
    Worktree,
}

pub struct Picker {
    pub kind: PickKind,
    pub query: String,
    pub items: Vec<(String, String)>,
    pub shown: Vec<usize>,
    pub selected: usize,
}

pub enum Dialog {
    Pick(Picker),
    NewSession { name: String, worktree: bool },
    Quit,
}

pub struct FileView {
    pub path: PathBuf,
    pub worktree: PathBuf,
    pub doc: Option<Doc>,
    pub scroll: usize,
    id: u64,
    /// The preview wrapped to a width, kept until the file or the width changes.
    rows: Option<(u16, Vec<Row>)>,
}

impl FileView {
    pub fn has_preview(&self) -> bool {
        self.doc.as_ref().is_some_and(|d| d.preview.is_some())
    }

    pub fn lay_out(&mut self, width: u16) {
        if self.rows.as_ref().is_some_and(|(w, _)| *w == width) {
            return;
        }
        let Some(Doc { preview: Some(p), marks, .. }) = &self.doc else { return };
        // Stay at the same place in the file when the wrapping changes.
        let line = self.rows.as_ref().and_then(|(_, r)| r.get(self.scroll)).map(|r| r.line);
        let rows = p.rows(width as usize, marks);
        if let Some(line) = line {
            self.scroll = row_of_line(&rows, line);
        }
        self.rows = Some((width, rows));
    }

    pub fn rows(&self) -> &[Row] {
        self.rows.as_ref().map_or(&[], |(_, r)| r)
    }

    fn height(&self, preview: bool) -> usize {
        if preview { self.rows().len() } else { self.doc.as_ref().map_or(0, |d| d.lines.len()) }
    }
}

fn row_of_line(rows: &[Row], line: usize) -> usize {
    rows.iter().position(|r| r.line >= line).unwrap_or(rows.len().saturating_sub(1))
}

/// Where things were last drawn, for the mouse.
#[derive(Default, Clone, Copy)]
pub struct Areas {
    pub sessions: Rect,
    pub files: Rect,
    pub main: Rect,
}

pub struct App {
    pub repo_name: String,
    pub root: PathBuf,
    pub worktrees: Vec<Worktree>,
    /// The sessions on show, in order.
    pub sessions: Vec<Session>,
    pub show_archived: bool,
    /// Show Markdown as written rather than previewed.
    pub show_source: bool,
    pub archived_count: usize,
    /// Everything found, archived or not.
    all: Vec<Session>,
    pub live: HashMap<String, Live>,
    /// False until Claude Code has said which sessions are running.
    pub live_known: bool,
    pub live_failed: bool,
    pub terms: HashMap<String, Term>,
    pub notes: HashMap<String, String>,
    pub selected: Option<String>,
    pub session_scroll: usize,
    pub file: Option<FileView>,
    pub focus: Focus,
    pub prefix: bool,
    pub dialog: Option<Dialog>,
    pub mouse: bool,
    pub areas: Areas,
    pub quit: bool,
    pub extra_args: Vec<String>,
    trees: HashMap<PathBuf, Tree>,
    /// Worktree picked by hand for a session, until the session moves by itself.
    pinned: HashMap<String, (PathBuf, PathBuf)>,
    /// Sessions started here that have no transcript yet.
    fresh: Vec<Session>,
    start_when_known: bool,
    tx: Sender<Msg>,
    watch: Sender<PathBuf>,
    next_id: u64,
}

impl App {
    pub fn new(worktrees: Vec<Worktree>, extra_args: Vec<String>) -> (Self, Receiver<Msg>) {
        let (tx, rx) = channel();
        let watch = spawn_change_watcher(tx.clone());
        spawn_scanner(worktrees[0].path.clone(), worktrees.clone(), tx.clone());
        let app = Self::idle(worktrees, extra_args, tx, watch);
        app.watch_current();
        (app, rx)
    }

    /// An app with nothing running in the background.
    pub fn idle(worktrees: Vec<Worktree>, extra_args: Vec<String>, tx: Sender<Msg>, watch: Sender<PathBuf>) -> Self {
        let root = worktrees[0].path.clone();
        Self {
            repo_name: root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            root,
            worktrees,
            sessions: vec![],
            show_archived: false,
            show_source: false,
            archived_count: 0,
            all: vec![],
            live: HashMap::new(),
            live_known: false,
            live_failed: false,
            terms: HashMap::new(),
            notes: HashMap::new(),
            selected: None,
            session_scroll: 0,
            file: None,
            focus: Focus::Main,
            prefix: false,
            dialog: None,
            mouse: true,
            areas: Areas::default(),
            quit: false,
            extra_args,
            trees: HashMap::new(),
            pinned: HashMap::new(),
            fresh: vec![],
            start_when_known: false,
            tx,
            watch,
            next_id: 0,
        }
    }

    pub fn sender(&self) -> Sender<Msg> {
        self.tx.clone()
    }

    pub fn current(&self) -> Option<&Session> {
        let id = self.selected.as_ref()?;
        self.sessions.iter().find(|s| &s.id == id)
    }

    pub fn worktree(&self) -> PathBuf {
        let Some(s) = self.current() else { return self.root.clone() };
        match self.pinned.get(&s.id) {
            Some((chosen, _)) if chosen.is_dir() => chosen.clone(),
            _ => s.worktree.clone(),
        }
    }

    pub fn branch(&self) -> &str {
        let w = self.worktree();
        self.worktrees.iter().find(|t| t.path == w).map_or("", |t| &t.branch)
    }

    pub fn tree(&mut self) -> &mut Tree {
        let w = self.worktree();
        self.trees.entry(w.clone()).or_insert_with(|| Tree::new(w))
    }

    pub fn status(&self, id: &str) -> Status {
        match self.live.get(id) {
            Some(l) => l.status,
            None if self.terms.contains_key(id) => Status::YourTurn,
            None => Status::Idle,
        }
    }

    /// Running in some other terminal. Opening it here too would leave two copies writing one transcript.
    pub fn is_elsewhere(&self, id: &str) -> bool {
        !self.terms.contains_key(id) && self.live.get(id).is_some_and(|l| !l.background)
    }

    fn watch_current(&self) {
        let _ = self.watch.send(self.worktree());
    }

    pub fn handle(&mut self, msg: Msg) {
        match msg {
            Msg::Output => {}
            Msg::Input(Event::Key(k)) if k.kind != KeyEventKind::Release => self.key(k),
            Msg::Input(Event::Paste(t)) => self.paste(&t),
            Msg::Input(Event::Mouse(m)) => self.mouse(m),
            Msg::Input(_) => {}
            Msg::Exited(key, pid) => self.exited(&key, pid),
            Msg::Scan { worktrees, sessions, live } => self.scanned(worktrees, sessions, live),
            Msg::Changes(w, c) => {
                if let Some(t) = self.trees.get_mut(&w) {
                    t.set_changes(c);
                }
            }
            Msg::Doc(id, doc) => {
                if let Some(f) = self.file.as_mut().filter(|f| f.id == id) {
                    if f.doc.as_ref().is_some_and(|d| d.preview.is_some()) && doc.preview.is_none() {
                        f.rows = None;
                    }
                    f.doc = Some(doc);
                    // Wrap again, at the width it had.
                    if let Some((w, _)) = f.rows {
                        let scroll = f.scroll;
                        f.rows = None;
                        f.lay_out(w);
                        f.scroll = scroll;
                    }
                    f.scroll = f.scroll.min(f.height(f.has_preview() && !self.show_source).max(1) - 1);
                }
            }
            Msg::FileList(w, files) => {
                if w == self.worktree()
                    && let Some(Dialog::Pick(p)) = &mut self.dialog
                    && matches!(p.kind, PickKind::File)
                {
                    p.items = files.into_iter().map(|f| (f, String::new())).collect();
                    p.filter();
                }
            }
        }
    }

    fn exited(&mut self, key: &str, pid: u32) {
        // The session id may have changed since it started, so go by process.
        let Some(id) = self
            .terms
            .iter()
            .find(|(k, t)| t.pid == Some(pid) || (pid == 0 && k.as_str() == key))
            .map(|(k, _)| k.clone())
        else {
            return;
        };
        let Some(t) = self.terms.remove(&id) else { return };
        self.live.remove(&id);
        if t.started.elapsed() < Duration::from_secs(5) {
            self.notes.insert(id, format!("Claude stopped straight away. It said:\n\n{}", t.last_words()));
        }
    }

    fn scanned(&mut self, worktrees: Vec<Worktree>, mut found: Vec<Session>, live: Option<HashMap<String, Live>>) {
        let before = self.worktree();
        if !worktrees.is_empty() {
            self.worktrees = worktrees;
        }
        self.live_failed = live.is_none();
        self.live_known = true;
        self.live = live.unwrap_or_default();
        // "/clear" and "/resume" give a running process a different session.
        for (id, l) in &self.live {
            let old = self.terms.iter().find(|(k, t)| t.pid == Some(l.pid) && *k != id).map(|(k, _)| k.clone());
            if let Some(old) = old
                && !self.terms.contains_key(id)
                && let Some(t) = self.terms.remove(&old)
            {
                self.terms.insert(id.clone(), t);
                if self.selected.as_ref() == Some(&old) {
                    self.selected = Some(id.clone());
                }
                if let Some(s) = self.sessions.iter().find(|s| s.id == old) {
                    let mut s = s.clone();
                    s.id = id.clone();
                    self.fresh.push(s);
                }
            }
        }
        self.fresh.retain(|f| {
            !found.iter().any(|s| s.id == f.id) && (self.terms.contains_key(&f.id) || self.notes.contains_key(&f.id))
        });
        for f in &mut self.fresh {
            if let Some(l) = self.live.get(&f.id)
                && let Some(w) = sessions::worktree_of(&l.cwd, &self.worktrees)
            {
                f.worktree = w.into();
            }
        }
        found.extend(self.fresh.iter().cloned());
        self.all = found;
        self.relist();
        let now: HashMap<&str, &Path> = self.sessions.iter().map(|s| (s.id.as_str(), s.worktree.as_path())).collect();
        self.pinned.retain(|id, (_, from)| now.get(id.as_str()).is_some_and(|w| w == from));
        if self.current().is_none() {
            self.selected = self.sessions.first().map(|s| s.id.clone());
        }
        if self.worktree() != before {
            self.watch_current();
        }
        self.tree().refresh();
        if std::mem::take(&mut self.start_when_known) {
            self.open_session();
        }
    }

    fn relist(&mut self) {
        self.archived_count = self.all.iter().filter(|s| s.archived).count();
        let shown = |s: &&Session| !s.archived || self.show_archived || self.terms.contains_key(&s.id);
        let found = self.all.iter().filter(shown).cloned().collect();
        self.merge(found);
    }

    /// Keeps the order steady so the number keys don't shift under you. New sessions go on top.
    fn merge(&mut self, found: Vec<Session>) {
        let mut by_id: HashMap<String, Session> = found.iter().map(|s| (s.id.clone(), s.clone())).collect();
        let mut kept: Vec<Session> = self.sessions.iter().filter_map(|s| by_id.remove(&s.id)).collect();
        let mut list: Vec<Session> = found.into_iter().filter(|s| by_id.contains_key(&s.id)).collect();
        list.sort_by_key(|s| std::cmp::Reverse(s.last_active));
        list.append(&mut kept);
        // Archived ones, when shown, stay underneath.
        list.sort_by_key(|s| s.archived);
        self.sessions = list;
    }

    pub fn select(&mut self, id: String, open: bool) {
        self.selected = Some(id);
        self.show_chat();
        self.watch_current();
        if open {
            self.open_session();
        }
    }

    fn show_chat(&mut self) {
        self.file = None;
        self.focus = Focus::Main;
    }

    /// Resumes the selected session in the main pane, unless it's already running somewhere.
    fn open_session(&mut self) {
        let Some(s) = self.current().cloned() else { return };
        if !self.live_known {
            self.start_when_known = true;
            return;
        }
        if self.terms.contains_key(&s.id) || self.is_elsewhere(&s.id) {
            return;
        }
        let dir = if s.start_dir.is_dir() { s.start_dir.clone() } else { self.root.clone() };
        self.launch(s.id.clone(), vec!["--resume".into(), s.id], &dir);
    }

    fn launch(&mut self, id: String, mut args: Vec<String>, dir: &Path) {
        args.extend(self.extra_args.iter().cloned());
        self.notes.remove(&id);
        let (tx, key) = (self.tx.clone(), id.clone());
        let pid = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
        let pid2 = pid.clone();
        let on_event = move |ended| {
            let _ = tx.send(if ended {
                Msg::Exited(key.clone(), pid2.load(std::sync::atomic::Ordering::Relaxed))
            } else {
                Msg::Output
            });
        };
        match Term::start("claude", &args, dir, (self.areas.main.height, self.areas.main.width), on_event) {
            Ok(t) => {
                pid.store(t.pid.unwrap_or(0), std::sync::atomic::Ordering::Relaxed);
                self.terms.insert(id, t);
            }
            Err(e) => {
                self.notes.insert(id, format!("Couldn't start claude: {e}\n\nCheck that `claude` runs in this terminal."));
            }
        }
    }

    fn new_session(&mut self, name: &str, worktree: bool) {
        let id = uuid();
        let mut args = vec!["--session-id".to_string(), id.clone()];
        let title = if name.is_empty() { "New session" } else { name };
        if !name.is_empty() {
            args.extend(["--name".into(), name.into()]);
        }
        if worktree {
            args.push("--worktree".into());
            if !name.is_empty() {
                args.push(slug(name));
            }
        }
        let s = Session {
            id: id.clone(),
            title: title.into(),
            kind: None,
            archived: false,
            start_dir: self.root.clone(),
            worktree: self.root.clone(),
            last_active: now(),
        };
        self.fresh.push(s.clone());
        self.sessions.insert(0, s);
        self.session_scroll = 0;
        self.select(id.clone(), false);
        let root = self.root.clone();
        self.launch(id, args, &root);
    }

    pub fn open_file(&mut self, path: PathBuf) {
        let worktree = self.worktree();
        self.next_id += 1;
        self.file = Some(FileView { path, worktree, doc: None, scroll: 0, id: self.next_id, rows: None });
        self.load_file();
    }

    /// Opens a file and waits for it to load.
    #[cfg(test)]
    pub fn open_file_now(&mut self, path: PathBuf) {
        let worktree = self.worktree();
        let mut docs = vec![];
        viewer::load(&path, &worktree, |d| docs.push(d));
        self.file = Some(FileView { path, worktree, doc: docs.pop(), scroll: 0, id: 0, rows: None });
    }

    fn load_file(&self) {
        let Some(f) = &self.file else { return };
        let (tx, id, path, worktree) = (self.tx.clone(), f.id, f.path.clone(), f.worktree.clone());
        std::thread::spawn(move || {
            viewer::load(&path, &worktree, |doc| {
                let _ = tx.send(Msg::Doc(id, doc));
            });
        });
    }

    /// Called about once a second: picks up edits Claude makes to the file on screen.
    pub fn tick(&mut self) {
        if let Some(f) = &mut self.file
            && let Some(d) = &mut f.doc
        {
            let now = viewer::modified(&f.path);
            if now != d.modified {
                d.modified = now;
                self.next_id += 1;
                f.id = self.next_id;
                self.load_file();
            }
        }
    }

    fn paste(&mut self, text: &str) {
        match &mut self.dialog {
            Some(Dialog::Pick(p)) => {
                p.query.extend(text.chars().filter(|c| !c.is_control()));
                p.filter();
            }
            Some(Dialog::NewSession { name, .. }) => name.extend(text.chars().filter(|c| !c.is_control())),
            Some(Dialog::Quit) => {}
            None => {
                if self.file.is_none()
                    && let Some(t) = self.selected.as_ref().and_then(|id| self.terms.get(id))
                {
                    t.paste(text);
                }
            }
        }
    }

    fn key(&mut self, k: KeyEvent) {
        if self.dialog.is_some() {
            return self.dialog_key(k);
        }
        let ctrl_g = k.modifiers == KeyModifiers::CONTROL && k.code == KeyCode::Char('g');
        if std::mem::take(&mut self.prefix) {
            // Ctrl-G twice sends one to Claude, which uses it for "open in editor".
            return if ctrl_g { self.pane_key(k) } else { self.command(k) };
        }
        if ctrl_g {
            self.prefix = true;
        } else if self.focus == Focus::Files {
            self.files_key(k);
        } else {
            self.pane_key(k);
        }
    }

    fn command(&mut self, k: KeyEvent) {
        match k.code {
            KeyCode::Char(c @ '1'..='9') => {
                let i = c as usize - '1' as usize;
                if let Some(s) = self.sessions.get(i) {
                    self.select(s.id.clone(), true);
                }
            }
            KeyCode::Char('c') => self.show_chat(),
            KeyCode::Char('e') => self.focus = if self.focus == Focus::Files { Focus::Main } else { Focus::Files },
            KeyCode::Char('/') => self.find_file(),
            KeyCode::Char('s') => {
                let items = self.sessions.iter().map(|s| (s.title.clone(), s.id.clone())).collect();
                self.dialog = Some(Dialog::Pick(Picker::new(PickKind::Session, items)));
            }
            KeyCode::Char('w') => {
                let items = self.worktrees.iter().map(|w| (self.short(&w.path), w.path.to_string_lossy().into())).collect();
                self.dialog = Some(Dialog::Pick(Picker::new(PickKind::Worktree, items)));
            }
            KeyCode::Char('n') => self.dialog = Some(Dialog::NewSession { name: String::new(), worktree: true }),
            KeyCode::Char('a') => {
                self.show_archived = !self.show_archived;
                self.relist();
                if self.current().is_none() {
                    self.selected = self.sessions.first().map(|s| s.id.clone());
                    self.show_chat();
                    self.watch_current();
                }
                let max = self.sessions.len().saturating_sub(self.areas.sessions.height as usize);
                self.session_scroll = self.session_scroll.min(max);
            }
            KeyCode::Char('p') => self.toggle_source(),
            KeyCode::Char('m') => self.mouse = !self.mouse,
            KeyCode::Char('q') if self.terms.is_empty() => self.quit = true,
            KeyCode::Char('q') => self.dialog = Some(Dialog::Quit),
            _ => {}
        }
    }

    pub fn short(&self, w: &Path) -> String {
        if w == self.root {
            return format!("{} (main folder)", self.repo_name);
        }
        w.strip_prefix(&self.root).unwrap_or(w).to_string_lossy().into()
    }

    fn find_file(&mut self) {
        self.dialog = Some(Dialog::Pick(Picker::new(PickKind::File, vec![])));
        let (tx, w) = (self.tx.clone(), self.worktree());
        std::thread::spawn(move || {
            let files = repo::all_files(&w);
            let _ = tx.send(Msg::FileList(w, files));
        });
    }

    fn files_key(&mut self, k: KeyEvent) {
        let page = self.areas.files.height.max(2) as isize - 1;
        let t = self.tree();
        match k.code {
            KeyCode::Up | KeyCode::Char('k') => t.move_by(-1),
            KeyCode::Down | KeyCode::Char('j') => t.move_by(1),
            KeyCode::PageUp => t.move_by(-page),
            KeyCode::PageDown => t.move_by(page),
            KeyCode::Home => t.move_by(isize::MIN),
            KeyCode::End => t.move_by(isize::MAX),
            KeyCode::Left | KeyCode::Char('h') => t.left(),
            KeyCode::Right | KeyCode::Char('l') => t.right(),
            KeyCode::Enter | KeyCode::Char(' ') => {
                let i = t.selected;
                if let Some(p) = t.activate(i) {
                    self.open_file(p);
                }
            }
            KeyCode::Char('/') => self.find_file(),
            KeyCode::Tab => self.focus = Focus::Main,
            KeyCode::Esc => self.show_chat(),
            _ => {}
        }
    }

    fn pane_key(&mut self, k: KeyEvent) {
        let page = self.areas.main.height.max(2) as isize - 1;
        if self.file.is_some() {
            match k.code {
                KeyCode::Up | KeyCode::Char('k') => self.scroll_file(-1),
                KeyCode::Down | KeyCode::Char('j') => self.scroll_file(1),
                KeyCode::PageUp | KeyCode::Char('b') => self.scroll_file(-page),
                KeyCode::PageDown | KeyCode::Char(' ') => self.scroll_file(page),
                KeyCode::Home | KeyCode::Char('g') => self.scroll_file(isize::MIN),
                KeyCode::End | KeyCode::Char('G') => self.scroll_file(isize::MAX),
                KeyCode::Char('/') => self.find_file(),
                KeyCode::Char('p') => self.toggle_source(),
                KeyCode::Tab => self.focus = Focus::Files,
                KeyCode::Esc => self.show_chat(),
                _ => {}
            }
            return;
        }
        let Some(id) = self.selected.clone() else { return };
        match self.terms.get(&id) {
            Some(t) => t.key(k),
            None if k.code == KeyCode::Enter => self.open_session(),
            None => {}
        }
    }

    pub fn previewing(&self) -> bool {
        !self.show_source && self.file.as_ref().is_some_and(FileView::has_preview)
    }

    /// Switches between preview and source, keeping the same part of the file in view.
    fn toggle_source(&mut self) {
        let was_preview = self.previewing();
        let Some(f) = self.file.as_mut().filter(|f| f.has_preview()) else { return };
        self.show_source = !self.show_source;
        f.scroll = if was_preview {
            f.rows().get(f.scroll).map_or(0, |r| r.line - 1)
        } else if f.scroll == 0 {
            0
        } else {
            row_of_line(f.rows(), f.scroll + 1)
        };
    }

    fn scroll_file(&mut self, by: isize) {
        let height = self.areas.main.height as usize;
        let preview = self.previewing();
        if let Some(f) = &mut self.file {
            let lines = f.height(preview);
            // Leaves half a screen spare, since long source lines wrap.
            f.scroll = f.scroll.saturating_add_signed(by).min(lines.saturating_sub(height / 2));
        }
    }

    fn dialog_key(&mut self, k: KeyEvent) {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        if k.code == KeyCode::Esc || (ctrl && k.code == KeyCode::Char('c')) {
            self.dialog = None;
            return;
        }
        match &mut self.dialog {
            Some(Dialog::Quit) => match k.code {
                KeyCode::Char('y') | KeyCode::Enter => self.quit = true,
                KeyCode::Char('n') => self.dialog = None,
                _ => {}
            },
            Some(Dialog::NewSession { name, worktree }) => match k.code {
                KeyCode::Tab => *worktree = !*worktree,
                KeyCode::Backspace => {
                    name.pop();
                }
                KeyCode::Char(c) if !ctrl => name.push(c),
                KeyCode::Enter => {
                    let (name, worktree) = (name.trim().to_string(), *worktree);
                    self.dialog = None;
                    self.new_session(&name, worktree);
                }
                _ => {}
            },
            Some(Dialog::Pick(p)) => match k.code {
                KeyCode::Up => p.selected = p.selected.saturating_sub(1),
                KeyCode::Down => p.selected = (p.selected + 1).min(p.shown.len().saturating_sub(1)),
                KeyCode::Backspace => {
                    p.query.pop();
                    p.filter();
                }
                KeyCode::Char(c) if !ctrl => {
                    p.query.push(c);
                    p.filter();
                }
                KeyCode::Enter => {
                    let Some((label, value)) = p.shown.get(p.selected).map(|i| p.items[*i].clone()) else { return };
                    let Some(Dialog::Pick(p)) = self.dialog.take() else { return };
                    match p.kind {
                        PickKind::File => {
                            let path = self.worktree().join(label);
                            self.tree().reveal(&path);
                            self.focus = Focus::Main;
                            self.open_file(path);
                        }
                        PickKind::Session => self.select(value, true),
                        PickKind::Worktree => {
                            if let Some(s) = self.current() {
                                let (id, from) = (s.id.clone(), s.worktree.clone());
                                self.pinned.insert(id, (value.into(), from));
                                self.file = None;
                                self.focus = Focus::Files;
                                self.watch_current();
                            }
                        }
                    }
                }
                _ => {}
            },
            None => {}
        }
    }

    fn mouse(&mut self, m: MouseEvent) {
        if self.dialog.is_some() {
            return;
        }
        let at = (m.column, m.row).into();
        let Areas { sessions, files, main } = self.areas;
        let click = m.kind == MouseEventKind::Down(MouseButton::Left);
        let wheel = match m.kind {
            MouseEventKind::ScrollUp => -3,
            MouseEventKind::ScrollDown => 3,
            _ => 0,
        };
        if sessions.contains(at) {
            if click && let Some(s) = self.sessions.get(self.session_scroll + (m.row - sessions.y) as usize) {
                self.select(s.id.clone(), true);
            }
            let max = self.sessions.len().saturating_sub(sessions.height as usize);
            self.session_scroll = self.session_scroll.saturating_add_signed(wheel).min(max);
        } else if files.contains(at) {
            let t = self.tree();
            if click {
                let i = t.scroll + (m.row - files.y) as usize;
                if i < t.rows.len() {
                    let file = t.activate(i);
                    if let Some(p) = file {
                        self.focus = Focus::Main;
                        self.open_file(p);
                    }
                }
            } else if wheel != 0 {
                let max = t.rows.len().saturating_sub(files.height as usize);
                t.scroll = t.scroll.saturating_add_signed(wheel).min(max);
                // Drawing keeps the selected row in view, so bring it along.
                t.selected = t.selected.clamp(t.scroll, t.scroll + (files.height as usize).max(1) - 1);
                t.move_by(0);
            }
        } else if main.contains(at) {
            if click {
                self.focus = Focus::Main;
            }
            if self.file.is_some() {
                self.scroll_file(wheel);
            } else if let Some(t) = self.selected.as_ref().and_then(|id| self.terms.get(id)) {
                t.mouse(m, main);
            }
        }
    }
}

impl Picker {
    fn new(kind: PickKind, items: Vec<(String, String)>) -> Self {
        let mut p = Self { kind, query: String::new(), items, shown: vec![], selected: 0 };
        p.filter();
        p
    }

    fn filter(&mut self) {
        self.selected = 0;
        if self.query.trim().is_empty() {
            self.shown = (0..self.items.len()).collect();
            return;
        }
        let config = if matches!(self.kind, PickKind::File) { Config::DEFAULT.match_paths() } else { Config::DEFAULT };
        let mut matcher = Matcher::new(config);
        let pattern = Pattern::parse(&self.query, CaseMatching::Smart, Normalization::Smart);
        let mut buf = Vec::new();
        let mut scored: Vec<(u32, usize)> = self
            .items
            .iter()
            .enumerate()
            .filter_map(|(i, (label, _))| Some((pattern.score(Utf32Str::new(label, &mut buf), &mut matcher)?, i)))
            .collect();
        scored.sort_by_key(|(score, i)| (std::cmp::Reverse(*score), self.items[*i].0.len()));
        self.shown = scored.into_iter().map(|(_, i)| i).collect();
    }
}

fn spawn_scanner(root: PathBuf, first: Vec<Worktree>, tx: Sender<Msg>) {
    std::thread::spawn(move || {
        let mut scanner = sessions::Scanner::default();
        let mut worktrees = first;
        for round in 0u64.. {
            if round % 3 == 2 {
                worktrees = repo::worktrees(&root).unwrap_or(worktrees);
            }
            let sessions = scanner.scan(&worktrees);
            let live = sessions::live();
            if tx.send(Msg::Scan { worktrees: worktrees.clone(), sessions, live }).is_err() {
                return;
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    });
}

/// Rechecks the worktree on screen every few seconds, and at once when it changes.
fn spawn_change_watcher(tx: Sender<Msg>) -> Sender<PathBuf> {
    let (watch, rx) = channel::<PathBuf>();
    std::thread::spawn(move || {
        let Ok(mut dir) = rx.recv() else { return };
        loop {
            while let Ok(d) = rx.try_recv() {
                dir = d;
            }
            let began = Instant::now();
            if let Ok(c) = repo::changes(&dir)
                && tx.send(Msg::Changes(dir.clone(), c)).is_err()
            {
                return;
            }
            // Slow on a big repository? Then check less often.
            match rx.recv_timeout(Duration::from_secs(3).max(began.elapsed() * 10)) {
                Ok(d) => dir = d,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(_) => return,
            }
        }
    });
    watch
}

pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

fn uuid() -> String {
    use std::io::Read;
    let mut b = [0u8; 16];
    let _ = std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b));
    b[6] = b[6] & 0x0f | 0x40;
    b[8] = b[8] & 0x3f | 0x80;
    let h: String = b.iter().map(|b| format!("{b:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
}

/// "214 - Gift cards" becomes "214-gift-cards".
fn slug(name: &str) -> String {
    let s: String = name.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { ' ' }).collect();
    let s: String = s.split_whitespace().collect::<Vec<_>>().join("-").chars().take(60).collect();
    if s.is_empty() { "session".into() } else { s.trim_end_matches('-').into() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn makes_folder_names() {
        assert_eq!(slug("214 - Gift cards at checkout"), "214-gift-cards-at-checkout");
        assert_eq!(slug("??"), "session");
    }

    #[test]
    fn finds_files_by_part_of_their_name() {
        let items = ["docs/a.md", "src/Orders/OrderChatService.cs", "src/Orders/Other.cs"].map(|s| (s.into(), String::new()));
        let mut p = Picker::new(PickKind::File, items.to_vec());
        assert_eq!(p.shown.len(), 3);
        p.query = "orderchat".into();
        p.filter();
        assert_eq!(p.shown, [1]);
    }

    #[test]
    fn makes_valid_session_ids() {
        let u = uuid();
        assert_eq!(u.len(), 36);
        assert_eq!(&u[14..15], "4");
        assert_ne!(u, uuid());
    }
}
