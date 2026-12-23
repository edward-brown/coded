//! State, and what each key, click and background update does to it.
mod any;
mod aws;
mod chats;
mod items;
mod next;
mod outbox;
mod pipes;
mod prs;
mod replies;
mod settings;
mod shell;
mod ticket;

use crate::files::Tree;
use crate::items::{Category, Item as AzureTicket};
use crate::alerts;
use crate::comment::Writing;
use crate::diff::{self, FileDiff, Item, Scope};
use crate::markdown::Row;
use crate::naming::{self, Kind};
use crate::paths;
use crate::plan::{self, Work};
use crate::prs::Remote;
use crate::review::{self, At, Branch, Note, Review};
use crate::repo::{self, Change, Worktree};
use crate::sessions::{self, Live, Session, Status};
use crate::settings::{self as set, Id};
use crate::since::Reply;
use crate::term::{Prompt, Term};
use crate::tidy::{self, Candidate, State};
use crate::viewer::{self, Doc};
use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};
use ratatui::crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyEventState, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::Rect;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

pub use any::{Any, FILTERS, Go, Sort};
pub use pipes::{Approve, LogRow, PipeNews, PipeTab, Pipes};
#[cfg(test)]
pub use pipes::Overview;
pub use prs::{News, PrTab, Prs, review_command};
pub use aws::{Aws, AwsNews, AwsRow, Everywhere, Give, LogView, Suggest, hours_said, when};
#[cfg(test)]
pub use aws::Look;
pub use settings::{Bit, Page, Row as SettingRow, rows as setting_rows};
pub use chats::Chats;
pub use items::{Board, BoardPick, Edit, ItemDialog, ItemNews, Items, ListRow, is_board};
pub use next::{Act, Next};
use outbox::Outgoing;
pub use shell::Shell;
pub use ticket::Ticket;
use prs::Then;

pub enum Msg {
    Input(Event),
    Output,
    /// Session id at the start, and process id.
    Exited(String, u32),
    /// A shell's process id.
    ShellEnded(u32),
    Scan { worktrees: Vec<Worktree>, sessions: Vec<Session>, live: Option<HashMap<String, Live>>, work: HashMap<String, Work> },
    Changes(PathBuf, BTreeMap<PathBuf, Change>),
    Doc(u64, Doc),
    FileList(PathBuf, Vec<String>),
    /// What a text search found, and what it was for.
    Found(String, Vec<(String, String)>),
    Tidy(Vec<Candidate>),
    Diffs(PathBuf, Scope, Vec<FileDiff>),
    Tidied(usize, Vec<String>),
    /// What the files looked like as you replied to a session, and when.
    Recorded(String, i64, Option<Reply>),
    /// What a search of old chats found, and what it was for.
    Chats(String, Vec<crate::chats::Hit>),
    News(News),
    Pipes(PipeNews),
    Items(ItemNews),
    Aws(AwsNews),
}

#[derive(PartialEq, Clone, Copy)]
pub enum Focus {
    Main,
    Files,
}

#[derive(PartialEq, Clone, Copy)]
pub enum Side {
    Files,
    Changes,
}

/// How the open file is shown.
#[derive(PartialEq, Clone, Copy)]
pub enum Mode {
    Preview,
    Source,
    Changes,
}

/// Something on screen that can be clicked.
#[derive(PartialEq, Clone, Copy)]
pub enum Button {
    Side(Side),
    Mode(Mode),
    Scope(Scope),
    /// Pull requests, rather than sessions.
    PrList(bool),
    PrTab(PrTab),
    /// A chat's terminal, rather than the chat.
    Shell(bool),
    PipeList,
    ItemList,
    /// Start typing a search for tickets.
    ItemSearch,
    /// Pick which board to show.
    ItemBoard,
    AwsList,
    AwsSearch,
    /// Show one group of environments.
    AwsOnly,
    PipeTab(PipeTab),
    Approve,
}

#[derive(PartialEq, Clone, Copy)]
pub enum PickKind {
    File,
    Text,
    Worktree,
}

pub struct Picker {
    pub kind: PickKind,
    pub query: String,
    pub items: Vec<(String, String)>,
    pub shown: Vec<usize>,
    pub selected: usize,
    /// A text search is still running.
    pub busy: bool,
}

/// A question older than this, in seconds, has probably been dealt with.
const WANTS_REPLY: i64 = 86400;

pub enum Dialog {
    Any(Any),
    Pick(Picker),
    /// Search old chats.
    Chats(Chats),
    New(NewSession),
    Comment(Writing),
    /// Find in the open file.
    Find(String),
    Tidy(Tidy),
    /// What comes next for a ticket.
    Next(Next),
    /// Something to change about a ticket.
    Item(ItemDialog),
    /// Which board's tickets to show.
    Board(items::BoardPick),
    /// Which of `Vote::ALL`, and how far you've got.
    Approve(Approve),
    Vote { at: usize, confirming: bool, sending: bool },
    Help,
    /// Which of your AWS profiles to use.
    Profiles(usize),
    /// Patterns for your names in AWS, to use or not.
    Suggest(Suggest),
    /// An error from the logs, for Claude.
    Give(Give),
    /// The repository has commands of its own for Claude to run.
    Agree,
    Quit,
}

pub enum Place {
    Existing(PathBuf),
    NewWorktree,
    Main,
}

pub struct NewSession {
    pub kind: Option<Kind>,
    pub ticket: String,
    pub description: String,
    pub places: Vec<Place>,
    pub place: usize,
    pub field: Field,
    /// Ticket number to description, from the work folders.
    pub known: HashMap<String, String>,
    /// Words to find a ticket by, and the ones that have them.
    pub find: String,
    pub matches: Vec<AzureTicket>,
    pub match_at: usize,
    /// The ticket in Azure DevOps, if it's an open one.
    pub item: Option<AzureTicket>,
    /// Mark it as yours when the session starts.
    pub claim: bool,
    items: Vec<AzureTicket>,
}

#[derive(PartialEq, Clone, Copy)]
pub enum Field {
    Skill,
    Ticket,
    Description,
    Place,
    Claim,
}

impl Field {
    pub const ALL: [Field; 5] = [Field::Skill, Field::Ticket, Field::Description, Field::Place, Field::Claim];

    fn step(self, forward: bool, claims: bool) -> Self {
        // Only a ticket that can be found can be marked as yours.
        let all = &Self::ALL[..if claims { 5 } else { 4 }];
        let at = all.iter().position(|f| *f == self).unwrap_or(0);
        all[(at + if forward { 1 } else { all.len() - 1 }) % all.len()]
    }
}

impl NewSession {
    fn new(worktrees: &[Worktree]) -> Self {
        let mut n = Self {
            kind: Kind::all().first().copied(),
            ticket: String::new(),
            description: String::new(),
            places: vec![],
            place: 0,
            field: Field::Skill,
            known: naming::work_folders(worktrees),
            find: String::new(),
            matches: vec![],
            match_at: 0,
            item: None,
            claim: false,
            items: vec![],
        };
        n.ticket_changed(worktrees);
        n
    }

    fn ticket_changed(&mut self, worktrees: &[Worktree]) {
        let existing = naming::worktree_for(&self.ticket, worktrees).map(|w| Place::Existing(w.path.clone()));
        let mut new = [Place::NewWorktree, Place::Main];
        if set::get().is(Id::StartIn, set::MAIN_FOLDER) {
            new.reverse();
        }
        self.places = existing.into_iter().chain(new).collect();
        self.place = 0;
        self.item = self.items.iter().find(|i| i.id.to_string() == self.ticket).cloned();
        if let Some(i) = &self.item {
            self.known.entry(self.ticket.clone()).or_insert_with(|| i.title.clone());
        }
    }

    /// Open tickets have turned up, to find by name.
    fn look_up(&mut self, items: &[AzureTicket]) {
        self.items = items.to_vec();
        self.item = self.items.iter().find(|i| i.id.to_string() == self.ticket).cloned();
        if let Some(i) = &self.item {
            self.known.entry(self.ticket.clone()).or_insert_with(|| i.title.clone());
        }
        self.search();
    }

    fn search(&mut self) {
        let words: Vec<String> = self.find.to_lowercase().split_whitespace().map(String::from).collect();
        let has = |i: &&AzureTicket| !words.is_empty() && words.iter().all(|w| i.title.to_lowercase().contains(w));
        self.matches = self.items.iter().filter(has).take(6).cloned().collect();
        self.match_at = 0;
    }

    /// Takes the ticket that's picked in the list under the search.
    fn take_match(&mut self, worktrees: &[Worktree]) {
        if let Some(i) = self.matches.get(self.match_at) {
            self.ticket = i.id.to_string();
            self.find.clear();
            self.matches.clear();
            self.ticket_changed(worktrees);
        }
    }

    /// It's a ticket that isn't already being worked on by you.
    pub fn can_claim(&self) -> bool {
        self.item.as_ref().is_some_and(|i| !i.yours || i.status.category != Category::Doing)
    }

    /// What was typed, or else what the ticket's work folder says.
    pub fn about(&self) -> &str {
        let typed = self.description.trim();
        if typed.is_empty() { self.known.get(&self.ticket).map_or("", |s| s) } else { typed }
    }

    /// "214 - Gift cards - Plan", leaving out whatever is missing.
    pub fn title(&self) -> String {
        let kind = self.kind.map_or(String::new(), Kind::label);
        [self.ticket.as_str(), self.about(), kind.as_str()].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" - ")
    }

    fn change(&mut self, forward: bool) {
        let turn = |at: usize, len: usize| if forward { (at + 1) % len } else { (at + len - 1) % len };
        match self.field {
            Field::Skill => {
                let all: Vec<Option<Kind>> = Kind::all().into_iter().map(Some).chain([None]).collect();
                let at = all.iter().position(|k| *k == self.kind).unwrap_or(0);
                self.kind = all[turn(at, all.len())];
            }
            Field::Place => self.place = turn(self.place, self.places.len()),
            Field::Claim => self.claim = !self.claim,
            _ => {}
        }
    }
}

pub struct Tidy {
    /// `None` while looking.
    pub items: Option<Vec<Candidate>>,
    pub selected: usize,
    pub confirming: bool,
    pub removing: bool,
}

/// A row of the session list.
#[derive(Debug, PartialEq)]
pub enum Entry {
    Heading(&'static str),
    /// An empty ticket holds the sessions without one.
    Ticket { ticket: String, name: String, count: usize, open: bool, selected: bool },
    /// Which session, and whether it's under its ticket.
    Session { at: usize, filed: bool },
    /// What the session above it wants to know.
    Question(usize),
}

/// What the mouse button is holding.
#[derive(Clone, Copy, PartialEq)]
enum Drag {
    Side,
    Split,
    /// Pressed in a file at this column and row, on this source line.
    File { from: (u16, u16), line: usize },
    /// Pressed in the terminal at this column and row.
    Shell { from: (u16, u16) },
    /// Pressed in the review on this row.
    Review { from: (u16, u16), row: usize },
}

pub struct FileView {
    pub path: PathBuf,
    pub worktree: PathBuf,
    pub doc: Option<Doc>,
    pub scroll: usize,
    /// Selected source lines: where the selection began, and where it is now.
    pub marked: Option<(usize, usize)>,
    /// The source line drawn on each row of the screen.
    pub drawn: Vec<usize>,
    /// Links drawn: row, columns, and where they go.
    pub links: Vec<(u16, std::ops::Range<u16>, String)>,
    /// A line to go to once the file has loaded.
    goto: Option<usize>,
    /// Or a heading.
    goto_heading: Option<String>,
    id: u64,
    /// The preview wrapped to a width, kept until the file or the width changes.
    rows: Option<(u16, Vec<Row>)>,
    /// The same for the view with changes.
    diff_rows: Option<(u16, Vec<review::Row>)>,
}

impl FileView {
    fn new(path: PathBuf, worktree: PathBuf, id: u64) -> Self {
        Self { path, worktree, doc: None, scroll: 0, marked: None, drawn: vec![], links: vec![], goto: None, goto_heading: None, id, rows: None, diff_rows: None }
    }

    /// First and last selected lines.
    pub fn selection(&self) -> Option<(usize, usize)> {
        self.marked.map(|(a, b)| (a.min(b), a.max(b)))
    }

    fn line_text(&self, line: usize) -> String {
        let l = self.doc.as_ref().and_then(|d| d.lines.get(line.checked_sub(1)?));
        l.map(|l| l.iter().map(|(_, t)| t.as_str()).collect()).unwrap_or_default()
    }

    fn line_count(&self) -> usize {
        self.doc.as_ref().map_or(0, |d| d.lines.len())
    }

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

    pub fn diff(&self) -> Option<&FileDiff> {
        self.doc.as_ref()?.diff.as_ref()
    }

    pub fn lay_out_changes(&mut self, width: u16) {
        if self.diff_rows.as_ref().is_some_and(|(w, _)| *w == width) {
            return;
        }
        let line = self.diff_rows.is_some().then(|| self.line_at(Mode::Changes, self.scroll));
        let Some(d) = self.diff() else { return };
        let mut rows = Vec::new();
        for (i, item) in d.items.iter().enumerate() {
            let Item::Line(l) = item else { continue };
            let parts = diff::wrap(&l.text, width as usize).into_iter().enumerate();
            rows.extend(parts.map(|(n, text)| review::Row { at: At::Item(0, i), first: n == 0, text }));
        }
        self.diff_rows = Some((width, rows));
        if let Some(line) = line {
            self.scroll = self.row_at(Mode::Changes, line);
        }
    }

    pub fn diff_rows(&self) -> &[review::Row] {
        self.diff_rows.as_ref().map_or(&[], |(_, r)| r)
    }

    /// The source line a row of the changes shows. Removed lines count as the one that follows.
    pub fn diff_line(&self, row: usize) -> usize {
        let next = |r: &review::Row| match (r.at, self.diff()) {
            (At::Item(_, i), Some(d)) => match &d.items[i] {
                Item::Line(l) => l.new,
                Item::Skipped(_) => None,
            },
            _ => None,
        };
        self.diff_rows().iter().skip(row).find_map(next).unwrap_or(self.line_count().max(1))
    }

    fn line_at(&self, mode: Mode, row: usize) -> usize {
        match mode {
            Mode::Preview => self.rows().get(row).map_or(1, |r| r.line),
            Mode::Source => row + 1,
            Mode::Changes => self.diff_line(row),
        }
    }

    fn row_at(&self, mode: Mode, line: usize) -> usize {
        match mode {
            Mode::Preview => row_of_line(self.rows(), line),
            Mode::Source => line.saturating_sub(1),
            Mode::Changes => (0..self.diff_rows().len()).find(|r| self.diff_line(*r) >= line).unwrap_or(0),
        }
    }

    fn height(&self, mode: Mode) -> usize {
        match mode {
            Mode::Preview => self.rows().len(),
            Mode::Source => self.line_count(),
            Mode::Changes => self.diff_rows().len(),
        }
    }

    /// Makes sure the rows for a way of showing it are ready.
    fn prepare(&mut self, mode: Mode, width: u16) {
        match mode {
            Mode::Preview => self.lay_out(width.saturating_sub(3)),
            Mode::Source => {}
            Mode::Changes => self.lay_out_changes(width.saturating_sub(DIFF_GUTTER)),
        }
    }
}

/// Columns for both line numbers and the sign in a comparison.
pub const DIFF_GUTTER: u16 = 14;

fn row_of_line(rows: &[Row], line: usize) -> usize {
    rows.iter().position(|r| r.line >= line).unwrap_or(rows.len().saturating_sub(1))
}

/// Where things were last drawn, for the mouse.
#[derive(Default, Clone, Copy)]
pub struct Areas {
    pub sessions: Rect,
    pub files: Rect,
    pub main: Rect,
    /// The line between the two sides, and the "Files" heading. Both can be dragged.
    pub divider: Rect,
    pub split: Rect,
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
    /// Show open files with their changes.
    pub show_changes: bool,
    /// Which tab the left side is on.
    pub side: Side,
    /// The main pane shows every change, when no file is open.
    pub reviewing: bool,
    pub reviews: HashMap<PathBuf, Review>,
    pub prs: Prs,
    pub pipes: Pipes,
    pub items: Items,
    pub aws: Aws,
    /// When Shift was last tapped, with nothing pressed since.
    shift: Option<Instant>,
    /// Changes you've marked as seen, by `FileDiff::id`.
    pub seen: std::collections::HashSet<u64>,
    /// Tabs and switches as last drawn.
    pub buttons: Vec<(Rect, Button)>,
    /// What was drawn on each row of the list of changes.
    pub change_list: Vec<Branch>,
    pub list_scroll: usize,
    pub archived_count: usize,
    /// Everything found, archived or not.
    pub all: Vec<Session>,
    pub live: HashMap<String, Live>,
    /// False until Claude Code has said which sessions are running.
    pub live_known: bool,
    pub live_failed: bool,
    pub terms: HashMap<String, Term>,
    /// Terminals of your own, by the session they go with.
    pub shells: HashMap<String, Shell>,
    /// The terminal is on show in place of the chat.
    shell_on: bool,
    pub notes: HashMap<String, String>,
    pub selected: Option<String>,
    pub session_scroll: usize,
    /// Bring the selected session into view at the next drawing.
    pub follow: bool,
    /// Tickets whose sessions are on show.
    open_tickets: std::collections::HashSet<String>,
    /// How far each ticket has got.
    pub work: HashMap<String, Work>,
    /// The settings are open, in front of everything else.
    pub settings: Option<Page>,
    /// Show what the setting you're on does.
    pub settings_preview: bool,
    /// The ticket whose page is open. Files and changes you open from it are in front.
    pub ticket: Option<Ticket>,
    pub file: Option<FileView>,
    pub focus: Focus,
    pub prefix: bool,
    pub dialog: Option<Dialog>,
    pub mouse: bool,
    pub areas: Areas,
    pub quit: bool,
    pub extra_args: Vec<String>,
    /// Size of the left side, and of the session list, if you've changed them.
    pub side_width: Option<u16>,
    pub list_height: Option<u16>,
    pub hide_side: bool,
    /// Which frame the working spinner is on.
    pub frame: usize,
    /// A short message in the bottom bar.
    pub toast: Option<(String, Instant)>,
    /// What to highlight in the open file.
    pub find: String,
    /// The main pane as last drawn, to find paths under the mouse.
    pub main_text: Vec<Vec<char>>,
    /// Whether this terminal window is in front.
    focused: bool,
    drag: Option<Drag>,
    /// Files to go back to, with the line.
    history: Vec<(PathBuf, usize)>,
    /// Waiting for a session to be able to take them.
    outbox: Vec<Outgoing>,
    /// The last reply to each session, and those that may turn out to be one.
    pub replies: HashMap<String, Reply>,
    pending: HashMap<String, replies::Pending>,
    chat_jobs: Option<Sender<chats::Job>>,
    trees: HashMap<PathBuf, Tree>,
    /// Worktree picked by hand for a session, until the session moves by itself.
    pinned: HashMap<String, (PathBuf, PathBuf)>,
    /// Sessions started here that have no transcript yet.
    fresh: Vec<Session>,
    start_when_known: bool,
    tx: Sender<Msg>,
    watch: Sender<PathBuf>,
    /// Asks for a comparison. Absent in tests.
    diffs: Option<Sender<(PathBuf, Scope, Option<Reply>)>>,
    next_id: u64,
}

impl App {
    pub fn new(worktrees: Vec<Worktree>, extra_args: Vec<String>) -> (Self, Receiver<Msg>) {
        let (tx, rx) = channel();
        let watch = spawn_change_watcher(tx.clone());
        spawn_scanner(worktrees[0].path.clone(), worktrees.clone(), tx.clone());
        let diffs = spawn_differ(tx.clone());
        let mut app = Self::idle(worktrees, extra_args, tx, watch);
        app.diffs = Some(diffs);
        app.show_source = set::get().is(Id::Markdown, set::SOURCE);
        app.use_azure();
        app.start_aws();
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
            show_changes: false,
            side: Side::Files,
            reviewing: false,
            reviews: HashMap::new(),
            prs: Prs::default(),
            pipes: Pipes::default(),
            items: Items::default(),
            aws: Aws::default(),
            shift: None,
            seen: std::collections::HashSet::new(),
            buttons: vec![],
            change_list: vec![],
            list_scroll: 0,
            archived_count: 0,
            all: vec![],
            live: HashMap::new(),
            live_known: false,
            live_failed: false,
            terms: HashMap::new(),
            shells: HashMap::new(),
            shell_on: false,
            notes: HashMap::new(),
            selected: None,
            session_scroll: 0,
            follow: false,
            open_tickets: std::collections::HashSet::new(),
            work: HashMap::new(),
            settings: None,
            settings_preview: false,
            ticket: None,
            file: None,
            focus: Focus::Main,
            prefix: false,
            dialog: None,
            mouse: true,
            areas: Areas::default(),
            quit: false,
            extra_args,
            side_width: None,
            list_height: None,
            hide_side: false,
            frame: 0,
            toast: None,
            find: String::new(),
            main_text: vec![],
            focused: true,
            drag: None,
            history: vec![],
            outbox: vec![],
            replies: HashMap::new(),
            pending: HashMap::new(),
            chat_jobs: None,
            trees: HashMap::new(),
            pinned: HashMap::new(),
            fresh: vec![],
            start_when_known: false,
            tx,
            watch,
            diffs: None,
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

    /// Any session, whether or not it's in the list.
    pub fn any_session(&self, id: &str) -> Option<&Session> {
        self.all.iter().find(|s| s.id == id)
    }

    /// The folder on show. A pull request's may not exist yet.
    pub fn worktree(&self) -> PathBuf {
        if let Some(id) = self.prs.selected.filter(|_| self.prs.on) {
            return self.pr_folder(id);
        }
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
            None if self.terms.contains_key(id) => Status::Ready,
            None => Status::Closed,
        }
    }

    /// Claude stopped on a question lately, and you haven't answered. It isn't stuck, unlike `Status::Asking`.
    pub fn wants_reply(&self, s: &Session) -> bool {
        let over = self.work.get(&s.ticket).is_some_and(|w| w.merged);
        s.asked.is_some() && set::get().on(Id::Questions) && !s.archived && !over && matches!(self.status(&s.id), Status::Ready | Status::Closed) && now() - s.last_active < WANTS_REPLY
    }

    /// Working, or waiting for you.
    fn is_live(&self, id: &str) -> bool {
        matches!(self.status(id), Status::Working | Status::Asking) || self.sessions.iter().any(|s| s.id == id && self.wants_reply(s))
    }

    /// The session list as drawn: what's happening now, then everything else under its ticket.
    pub fn entries(&self) -> Vec<Entry> {
        let with = |want| (0..self.sessions.len()).filter(move |i| self.status(&self.sessions[*i].id) == want);
        let wants = (0..self.sessions.len()).filter(|i| self.wants_reply(&self.sessions[*i]));
        let live: Vec<usize> = with(Status::Asking).chain(wants).chain(with(Status::Working)).collect();
        let mut rows = Vec::new();
        if !live.is_empty() {
            rows.push(Entry::Heading("Happening now"));
            for at in &live {
                rows.push(Entry::Session { at: *at, filed: false });
                if self.wants_reply(&self.sessions[*at]) {
                    rows.push(Entry::Question(*at));
                }
            }
        }
        let rest: Vec<usize> = (0..self.sessions.len()).filter(|i| !live.contains(i)).collect();
        if !live.is_empty() && !rest.is_empty() {
            rows.push(Entry::Heading("Everything else"));
        }
        if rest.iter().all(|i| self.sessions[*i].ticket.is_empty()) {
            rows.extend(rest.into_iter().map(|at| Entry::Session { at, filed: false }));
            return rows;
        }
        let mut groups: Vec<(&str, Vec<usize>)> = Vec::new();
        for i in rest {
            let ticket = self.sessions[i].ticket.as_str();
            match groups.iter_mut().find(|(t, _)| *t == ticket) {
                Some((_, g)) => g.push(i),
                None => groups.push((ticket, vec![i])),
            }
        }
        groups.sort_by_key(|(t, _)| t.is_empty());
        for (ticket, group) in groups {
            // Any of the ticket's sessions may know what it's about, those named by a skill best.
            let on_it = || self.sessions.iter().filter(|s| s.ticket == ticket && !s.about.is_empty());
            let about = on_it().find(|s| s.kind.is_some()).or_else(|| on_it().next()).map(|s| s.about.clone());
            let named = || self.items.for_ticket(ticket).map(|i| i.title.clone());
            let name = if ticket.is_empty() { "No ticket".into() } else { about.or_else(named).unwrap_or_default() };
            let open = self.open_tickets.contains(ticket);
            let selected = group.iter().any(|i| Some(&self.sessions[*i].id) == self.selected.as_ref());
            rows.push(Entry::Ticket { ticket: ticket.into(), name, count: group.len(), open, selected });
            if open {
                rows.extend(group.into_iter().map(|at| Entry::Session { at, filed: true }));
            }
        }
        rows
    }

    /// The sessions on show, in the order the number keys count them.
    pub fn numbered(&self) -> Vec<usize> {
        self.entries().into_iter().filter_map(|e| if let Entry::Session { at, .. } = e { Some(at) } else { None }).collect()
    }

    /// Opens the selected session's ticket, unless it's up at the top anyway.
    pub fn reveal_selected(&mut self) {
        self.follow = true;
        if let Some(s) = self.current().filter(|s| !self.is_live(&s.id)) {
            let ticket = s.ticket.clone();
            self.open_tickets.insert(ticket);
        }
    }

    /// Opens every ticket, or closes them if they're all open.
    fn toggle_all_tickets(&mut self) {
        let closed = self.entries().iter().any(|e| matches!(e, Entry::Ticket { open: false, .. }));
        self.open_tickets.clear();
        if closed {
            self.open_tickets = self.sessions.iter().map(|s| s.ticket.clone()).collect();
        }
    }

    /// Running in some other terminal. Opening it here too would leave two copies writing one transcript.
    pub fn is_elsewhere(&self, id: &str) -> bool {
        !self.terms.contains_key(id) && self.live.get(id).is_some_and(|l| !l.background)
    }

    fn watch_current(&self) {
        let _ = self.watch.send(self.worktree());
        self.want_diffs();
    }

    /// Compares the current worktree again, if its changes are on show.
    fn want_diffs(&self) {
        // A pull request's changes only move when its commits do.
        if !self.prs.on && (self.side == Side::Changes || self.reviewing) {
            let w = self.worktree();
            let scope = self.reviews.get(&w).map_or_else(|| self.first_scope(), |r| r.scope);
            let reply = self.reply().filter(|_| scope == Scope::SinceReply).cloned();
            if scope == Scope::SinceReply && reply.is_none() {
                let _ = self.tx.send(Msg::Diffs(w, scope, vec![]));
            } else if let Some(d) = &self.diffs {
                let _ = d.send((w, scope, reply));
            }
        }
    }

    pub fn review(&mut self) -> &mut Review {
        let w = self.worktree();
        let scope = self.first_scope();
        let r = self.reviews.entry(w).or_insert_with(|| Review::on(scope));
        // The same folder may have been looked at as a worktree, which can be compared in other ways.
        if self.prs.on && matches!(r.scope, Scope::Uncommitted | Scope::SinceReply) {
            (r.scope, r.loaded) = (scope, false);
        }
        r
    }

    /// Which changes to show first.
    fn first_scope(&self) -> Scope {
        if self.prs.on { Scope::Branch } else { opening_scope() }
    }

    /// Compares the current worktree and waits for it.
    #[cfg(test)]
    pub fn review_now(&mut self) {
        let w = self.worktree();
        let (_, mut files) = diff::all(&w, Scope::Branch, None).unwrap().unwrap();
        diff::colour_all(&w, Scope::Branch, &mut files, &[]);
        self.show_changes_tab();
        self.handle(Msg::Diffs(w, Scope::Branch, files));
    }

    pub fn show_changes_tab(&mut self) {
        if self.prs.on {
            return self.show_pr_tab(PrTab::Changes);
        }
        self.side = Side::Changes;
        self.reviewing = true;
        self.file = None;
        self.focus = Focus::Main;
        self.want_diffs();
    }

    pub fn press(&mut self, b: Button) {
        match b {
            Button::PrList(on) => {
                self.leave_pipes();
                if on { self.show_prs() } else { self.leave_prs() }
            }
            Button::PipeList => self.show_pipes(),
            Button::ItemList => self.show_items(),
            Button::AwsList => self.show_aws(),
            Button::AwsSearch => self.aws_key(KeyEvent::new(KeyCode::Char('/'), KeyModifiers::NONE)),
            Button::AwsOnly => self.aws_key(KeyEvent::new(KeyCode::Char('F'), KeyModifiers::NONE)),
            Button::ItemSearch => self.items.typing = true,
            Button::ItemBoard => self.items_key(KeyEvent::new(KeyCode::Char('B'), KeyModifiers::NONE)),
            Button::PipeTab(t) => self.show_pipe_tab(t),
            Button::Approve => self.start_approving(),
            Button::PrTab(t) => self.show_pr_tab(t),
            Button::Shell(on) if on != self.on_shell() => self.switch_shell(),
            Button::Shell(_) => {}
            // Reading a pull request's list of files doesn't mean leaving its overview.
            Button::Side(Side::Changes) if self.prs.on => self.side = Side::Changes,
            Button::Side(Side::Files) if self.prs.on => self.with_checkout(Then::Files),
            Button::Side(Side::Changes) => self.show_changes_tab(),
            Button::Side(Side::Files) => {
                self.side = Side::Files;
                self.reviewing = false;
            }
            Button::Mode(m) => self.set_mode(m),
            Button::Scope(s) => {
                let r = self.review();
                if r.scope != s {
                    r.scope = s;
                    r.loaded = false;
                    self.want_diffs();
                    if self.prs.on {
                        self.fetch_pr(false);
                    }
                }
            }
        }
    }

    /// How the open file is being shown.
    pub fn mode(&self) -> Mode {
        let Some(f) = &self.file else { return Mode::Source };
        if self.show_changes && f.diff().is_some_and(|d| d.message.is_none()) {
            Mode::Changes
        } else if !self.show_source && f.has_preview() {
            Mode::Preview
        } else {
            Mode::Source
        }
    }

    /// Changes how files are shown, keeping the same part of this one in view.
    fn set_mode(&mut self, to: Mode) {
        let (from, width) = (self.mode(), self.areas.main.width);
        self.show_changes = to == Mode::Changes;
        if to != Mode::Changes && self.file.as_ref().is_some_and(FileView::has_preview) {
            self.show_source = to == Mode::Source;
        }
        let to = self.mode();
        if let Some(f) = &mut self.file {
            let line = f.line_at(from, f.scroll);
            f.prepare(to, width);
            f.scroll = if f.scroll == 0 { 0 } else { f.row_at(to, line) };
        }
    }

    fn toggle_changes(&mut self) {
        if self.show_changes {
            let back = if !self.show_source && self.file.as_ref().is_some_and(FileView::has_preview) { Mode::Preview } else { Mode::Source };
            self.set_mode(back);
        } else if self.file.as_ref().is_some_and(|f| f.doc.is_some() && f.diff().is_none()) {
            self.say("This file has no changes.");
        } else {
            self.set_mode(Mode::Changes);
        }
    }

    pub fn handle(&mut self, msg: Msg) {
        match msg {
            Msg::Output => self.send_waiting(),
            Msg::Input(Event::Key(k)) => {
                self.shift_key(k);
                if k.kind != KeyEventKind::Release && !matches!(k.code, KeyCode::Modifier(_)) {
                    self.key(capitals(k));
                }
            }
            Msg::Input(Event::Paste(t)) => self.paste(&t),
            Msg::Input(Event::Mouse(m)) => self.mouse(m),
            Msg::Input(Event::FocusGained) => self.focused = true,
            Msg::Input(Event::FocusLost) => self.focused = false,
            Msg::Input(_) => {}
            Msg::Exited(key, pid) => self.exited(&key, pid),
            Msg::ShellEnded(pid) => self.shell_ended(pid),
            Msg::Scan { worktrees, sessions, live, work } => {
                self.work = work;
                self.scanned(worktrees, sessions, live);
            }
            Msg::Changes(w, c) => {
                if let Some(t) = self.trees.get_mut(&w) {
                    t.set_changes(c);
                }
                self.want_diffs();
            }
            Msg::Diffs(w, scope, files) => {
                let first = self.first_scope();
                let r = self.reviews.entry(w.clone()).or_insert_with(|| Review::on(first));
                if r.scope == scope {
                    let first = !r.loaded;
                    r.set_files(files, &self.seen);
                    r.follow_notes(&w, &self.seen);
                    if first {
                        r.show_file(0);
                    }
                }
            }
            Msg::Doc(id, doc) => {
                if let Some(f) = self.file.as_mut().filter(|f| f.id == id) {
                    if f.doc.as_ref().is_some_and(|d| d.preview.is_some()) && doc.preview.is_none() {
                        f.rows = None;
                    }
                    let line = f.diff_rows.is_some().then(|| f.line_at(Mode::Changes, f.scroll));
                    let changes = f.diff_rows.take().filter(|_| self.show_changes);
                    f.doc = Some(doc);
                    if let (Some((w, _)), Some(line)) = (changes, line) {
                        f.lay_out_changes(w);
                        f.scroll = f.row_at(Mode::Changes, line);
                    }
                    // Wrap again, at the width it had.
                    if let Some((w, _)) = f.rows.as_ref().map(|r| (r.0, ())) {
                        let scroll = f.scroll;
                        f.rows = None;
                        f.lay_out(w);
                        f.scroll = scroll;
                    }
                    let mode = self.mode();
                    let width = self.areas.main.width;
                    let Some(f) = &mut self.file else { return };
                    f.prepare(mode, width);
                    f.scroll = f.scroll.min(f.height(mode).max(1) - 1);
                    let heading = f.goto_heading.take().and_then(|h| f.doc.as_ref()?.preview.as_ref()?.heading(&h));
                    if let Some(line) = heading.or(f.goto.take()) {
                        self.jump(line);
                    }
                }
            }
            Msg::FileList(w, files) => {
                if w == self.worktree() && matches!(self.dialog, Some(Dialog::Any(_))) {
                    return self.any_files(files);
                }
                if w == self.worktree()
                    && let Some(Dialog::Pick(p)) = &mut self.dialog
                    && matches!(p.kind, PickKind::File)
                {
                    p.items = files.into_iter().map(|f| (f, String::new())).collect();
                    p.filter();
                }
            }
            Msg::Found(query, found) => {
                if matches!(self.dialog, Some(Dialog::Any(_))) {
                    return self.any_text(query, found);
                }
                if let Some(Dialog::Pick(p)) = &mut self.dialog
                    && p.kind == PickKind::Text
                    && p.query == query
                {
                    p.shown = (0..found.len()).collect();
                    (p.items, p.selected, p.busy) = (found, 0, false);
                }
            }
            Msg::Tidy(items) => {
                if let Some(Dialog::Tidy(t)) = &mut self.dialog {
                    t.items = Some(items);
                }
            }
            Msg::Chats(query, found) => self.found_chats(query, found),
            Msg::Recorded(id, at, reply) => self.recorded(id, at, reply),
            Msg::News(n) => {
                self.news(n);
                self.find_anything();
            }
            Msg::Aws(n) => {
                self.aws_news(n);
                self.find_anything();
            }
            Msg::Items(n) => {
                self.item_news(n);
                self.find_anything();
            }
            Msg::Pipes(n) => {
                self.pipe_news(n);
                self.find_anything();
            }
            Msg::Tidied(gone, problems) => {
                let said = match (gone, problems.first()) {
                    (1, None) => "Removed 1 worktree. Its branch is still there.".into(),
                    (n, None) => format!("Removed {n} worktrees. Their branches are still there."),
                    (n, Some(p)) => format!("Removed {n}. Kept {}, first {p}", problems.len()),
                };
                self.say(said);
                if matches!(self.dialog, Some(Dialog::Tidy(_))) {
                    self.dialog = None;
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
        let selected = self.selected.clone();
        let was_live = selected.as_ref().is_some_and(|id| self.is_live(id));
        if !worktrees.is_empty() {
            self.worktrees = worktrees;
        }
        self.live_failed = live.is_none();
        let first = !std::mem::replace(&mut self.live_known, true);
        let was = std::mem::replace(&mut self.live, live.unwrap_or_default());
        // At the start there's no telling how long they've been working.
        if !first {
            self.spot_replies(&was);
        }
        // "/clear" and "/resume" give a running process a different session.
        for (id, l) in &self.live {
            let old = self.terms.iter().find(|(k, t)| t.pid == Some(l.pid) && *k != id).map(|(k, _)| k.clone());
            if let Some(old) = old
                && !self.terms.contains_key(id)
                && let Some(t) = self.terms.remove(&old)
            {
                self.terms.insert(id.clone(), t);
                if let Some(s) = self.shells.remove(&old) {
                    self.shells.insert(id.clone(), s);
                }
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
        self.alert(&was);
        self.relist();
        let now: HashMap<&str, &Path> = self.sessions.iter().map(|s| (s.id.as_str(), s.worktree.as_path())).collect();
        self.pinned.retain(|id, (_, from)| now.get(id.as_str()).is_some_and(|w| w == from));
        if self.current().is_none() {
            self.selected = self.session_to_show();
        }
        // Keep it on show when it finishes and moves down to its ticket.
        if self.selected != selected || was_live {
            let follow = self.follow || self.selected != selected;
            self.reveal_selected();
            self.follow = follow;
        }
        if self.worktree() != before {
            self.watch_current();
        }
        self.tree().refresh();
        self.settle_replies();
        if std::mem::take(&mut self.start_when_known) {
            self.open_session();
        }
        self.send_waiting();
    }

    /// Tells you when a session stops working, unless you're looking at it.
    fn alert(&self, was: &HashMap<String, Live>) {
        let wanted = set::get().on(Id::Alerts);
        for (id, l) in self.live.iter().filter(|_| wanted) {
            let stopped = l.status != Status::Working && was.get(id).is_some_and(|w| w.status == Status::Working);
            let looking = self.focused && self.settings.is_none() && !self.pipes.on && !self.items.on && !self.aws.on && !self.shell_on && !self.on_ticket() && self.file.is_none() && !self.reviewing && self.selected.as_ref() == Some(id);
            if stopped
                && !looking
                && let Some(s) = self.all.iter().find(|s| &s.id == id)
            {
                alerts::notify(&s.title, &match &s.asked {
                    _ if l.status == Status::Asking => "Claude needs an answer".to_string(),
                    Some(question) => question.clone(),
                    None => "Claude has finished".into(),
                });
            }
        }
    }

    /// Something on screen is moving, so it needs drawing again soon.
    pub fn animating(&self) -> bool {
        if self.settings.is_some() || !set::get().on(Id::Spinner) {
            return false;
        }
        if self.items.on || self.aws.on {
            return false;
        }
        if self.pipes.on {
            return self.pipes.moving();
        }
        !self.hide_side && !self.prs.on && self.sessions.iter().any(|s| self.status(&s.id) == Status::Working)
    }

    pub fn say(&mut self, text: impl Into<String>) {
        self.toast = Some((text.into(), Instant::now()));
    }

    /// Starts a comment on the selected lines, or opens the one under the cursor.
    fn write_comment(&mut self) {
        let writing = if let Some(f) = &self.file {
            let Some((from, to)) = f.selection() else { return };
            // The words help Claude find the place if the lines have moved.
            let first = (from..=to).map(|l| f.line_text(l)).find(|t| !t.trim().is_empty()).unwrap_or_default();
            let quote: String = first.trim().chars().take(80).collect();
            let path = f.path.strip_prefix(&f.worktree).unwrap_or(&f.path).to_path_buf();
            if !f.drawn.contains(&to) {
                self.jump(to);
            }
            let Some(f) = &self.file else { return };
            Writing::new(f.worktree.clone(), Note { path, from, to, quote, ..Note::default() }, None)
        } else {
            let w = self.worktree();
            let r = self.review();
            if let Some(n) = r.note() {
                let old = &r.notes[n];
                if old.sent.is_some() {
                    // Claude has this one, so there's more to say about the same lines.
                    let (from, to) = old.place();
                    let quote = if old.now.is_none() { old.quote.clone() } else { String::new() };
                    Writing::new(w, Note { path: old.path.clone(), removed: old.removed, from, to, quote, ..Note::default() }, None)
                } else {
                    Writing::new(w, old.clone(), Some(n))
                }
            } else {
                // From a heading, the nearest line. Otherwise what you type next would run as keys.
                self.review_step(|r, seen| r.to_code(seen));
                let Some(draft) = self.review().draft() else {
                    return self.say("There are no lines to comment on in this file.");
                };
                Writing::new(w, draft, None)
            }
        };
        let mut writing = writing;
        let n = &mut writing.note;
        // So the lines can be found again once Claude has changed the file.
        if n.was.is_empty() && !n.removed && !self.prs.on {
            n.was = viewer::read(&writing.worktree.join(&n.path)).unwrap_or_default();
            if n.quote.is_empty() {
                let first = n.was.lines().skip(n.from - 1).take(n.to + 1 - n.from).find(|l| !l.trim().is_empty());
                n.quote = first.unwrap_or("").trim().chars().take(80).collect();
            }
        }
        self.dialog = Some(Dialog::Comment(writing));
    }

    /// Sends a comment, or keeps it beside the code for later. On a pull request it's always kept.
    fn finish_comment(&mut self, w: Writing, later: bool) {
        let send = !self.prs.on && !later;
        let note = Note { text: w.text(), ..w.note };
        if let Some(f) = &mut self.file {
            f.marked = None;
        }
        if let Some(r) = self.reviews.get_mut(&w.worktree) {
            r.anchor = None;
            if let Some(n) = w.editing {
                r.change_note(n, (!send).then(|| note.text.clone()), &self.seen);
            }
        }
        if send {
            return self.send_comments(w.worktree, vec![note]);
        }
        if w.editing.is_none() {
            self.keep(w.worktree, vec![note]);
        }
        if self.prs.on && self.file.is_some() {
            self.say("Kept with this pull request. S hands your comments to Claude to post.");
        } else if !self.prs.on {
            self.say("Kept in Changes. S sends everything you've kept.");
        }
    }

    fn relist(&mut self) {
        self.archived_count = self.all.iter().filter(|s| s.archived).count();
        let shown = |s: &&Session| !s.archived || self.show_archived || self.terms.contains_key(&s.id) || self.shells.contains_key(&s.id);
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
        self.leave_pipes();
        self.leave_prs();
        self.selected = Some(id);
        self.reveal_selected();
        self.show_chat();
        self.watch_current();
        if open {
            self.open_session();
        }
    }

    fn show_chat(&mut self) {
        if self.prs.on {
            return self.show_pr_tab(PrTab::Claude);
        }
        self.ticket = None;
        self.shell_on = false;
        self.file = None;
        self.reviewing = false;
        self.focus = Focus::Main;
        self.find.clear();
        self.history.clear();
    }

    /// Goes back from a file or the changes to what they belong to.
    fn leave(&mut self) {
        let (ticket, shell) = (self.ticket.take(), self.shell_on);
        if self.prs.on { self.show_pr_tab(PrTab::Overview) } else { self.show_chat() }
        (self.ticket, self.shell_on) = (ticket, shell);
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
        let at = args.iter().position(|a| a == "--").unwrap_or(args.len());
        args.splice(at..at, claude_options(&self.extra_args));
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

    /// Runs the command, or else the skill that was picked.
    fn start_session(&mut self, n: NewSession, command: Option<String>) {
        let id = uuid();
        let title = n.title();
        let mut args = vec!["--session-id".to_string(), id.clone()];
        // Without a description, Claude's own title says more than "214 - Plan".
        if !n.about().is_empty() {
            args.extend(["--name".into(), title.clone()]);
        }
        let mut dir = self.root.clone();
        match &n.places[n.place] {
            Place::Existing(path) => dir = path.clone(),
            Place::NewWorktree => {
                args.push("--worktree".into());
                let name = format!("{} {}", n.ticket, n.about());
                if !name.trim().is_empty() {
                    args.push(slug(&name));
                }
            }
            Place::Main => {}
        }
        if let Some(command) = command {
            args.extend(["--".into(), command]);
        } else if let Some(command) = n.kind.and_then(Kind::command) {
            // After "--", so it can't be read as an option's value.
            args.extend(["--".into(), format!("/{command} {}", n.ticket).trim_end().into()]);
        }
        let s = Session {
            id: id.clone(),
            ticket: if set::get().on(Id::Track) { n.ticket.clone() } else { String::new() },
            about: n.about().into(),
            title: if title.is_empty() { "New session".into() } else { title },
            kind: n.kind,
            archived: false,
            start_dir: dir.clone(),
            worktree: dir.clone(),
            last_active: now(),
            said: None,
            asked: None,
        };
        self.fresh.push(s.clone());
        self.sessions.insert(0, s);
        self.session_scroll = 0;
        self.select(id.clone(), false);
        self.launch(id, args, &dir);
    }

    pub fn open_file(&mut self, path: PathBuf) {
        let worktree = self.worktree();
        self.next_id += 1;
        self.file = Some(FileView::new(path, worktree, self.next_id));
        self.load_file();
    }

    /// Opens a file at a line, remembering the one you were in.
    fn visit(&mut self, path: PathBuf, line: Option<usize>) {
        if let Some(f) = &self.file {
            self.history.push((f.path.clone(), f.drawn.first().copied().unwrap_or(1)));
        }
        self.focus = Focus::Main;
        if path.starts_with(self.worktree()) {
            self.tree().reveal(&path);
        }
        self.open_file(path);
        if let Some(f) = &mut self.file {
            f.goto = line;
            f.marked = line.map(|l| (l, l));
        }
    }

    fn back(&mut self) {
        if let Some((path, line)) = self.history.pop() {
            self.open_file(path);
            if let Some(f) = &mut self.file {
                f.goto = Some(line);
            }
        }
    }

    /// Follows a link or path: another file, a heading in this one, or a web page.
    fn follow(&mut self, text: &str) -> bool {
        if let Some(name) = text.strip_prefix('#') {
            let line = self.file.as_ref().and_then(|f| f.doc.as_ref()?.preview.as_ref()?.heading(name));
            if let Some(line) = line {
                self.jump(line);
            }
            return line.is_some();
        }
        if paths::is_web(text) {
            alerts::open_web(text);
            return true;
        }
        let Some(target) = paths::parse(text) else { return false };
        let tree = self.worktree();
        let beside = self.file.as_ref().and_then(|f| Some(f.path.parent()?.to_path_buf()));
        // A link in a document counts from that document first.
        let folders: Vec<PathBuf> = [Some(tree.clone()), beside, Some(self.root.clone())].into_iter().flatten().collect();
        let near = self.file.is_some() && folders.get(1).is_some_and(|b| b.join(&target.text).exists());
        let found = if near {
            folders[1].join(&target.text).canonicalize().ok()
        } else {
            paths::resolve(&target.text, &folders, || repo::all_files(&tree))
        };
        match found {
            Some(p) if p.is_dir() => {
                self.tree().reveal(&p);
                self.focus = Focus::Files;
                self.hide_side = false;
                true
            }
            Some(p) => {
                self.visit(p, target.line);
                if let (Some(f), None) = (&mut self.file, target.line) {
                    f.goto_heading = text.split_once('#').map(|(_, h)| h.to_string());
                }
                true
            }
            None => false,
        }
    }

    /// Scrolls so a source line is near the top.
    fn jump(&mut self, line: usize) {
        let (mode, area) = (self.mode(), self.areas.main);
        let Some(f) = &mut self.file else { return };
        f.prepare(mode, area.width);
        let row = f.row_at(mode, line);
        f.scroll = row.saturating_sub(area.height as usize / 4).min(f.height(mode).saturating_sub(1));
    }

    /// Goes to the next line with the search text, wrapping round.
    fn find_next(&mut self, forward: bool, from: Option<usize>) {
        let Some(f) = &mut self.file else { return };
        let total = f.line_count();
        if self.find.is_empty() || total == 0 {
            return;
        }
        let any_case = !self.find.chars().any(char::is_uppercase);
        let hit = |n: usize| {
            let t = f.line_text(n);
            if any_case { t.to_lowercase().contains(&self.find) } else { t.contains(&self.find) }
        };
        let here = from.or(f.marked.map(|m| m.1)).or(f.drawn.first().copied()).unwrap_or(1);
        let start = if from.is_some() { 0 } else { 1 };
        let found = (start..=total).map(|i| (here - 1 + if forward { i } else { total * 2 - i }) % total + 1).find(|n| hit(*n));
        match found {
            Some(n) => {
                f.marked = Some((n, n));
                self.jump(n);
            }
            None => self.say(format!("\"{}\" isn't in this file", self.find)),
        }
    }

    /// Opens a file and waits for it to load.
    #[cfg(test)]
    pub fn open_file_now(&mut self, path: PathBuf) {
        let worktree = self.worktree();
        let mut docs = vec![];
        viewer::load(&path, &worktree, |d| docs.push(d));
        self.file = Some(FileView::new(path, worktree, 0));
        self.file.as_mut().unwrap().doc = docs.pop();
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
        self.notice_settings();
        self.send_waiting();
        self.tick_prs();
        self.tick_pipes();
        self.tick_items();
        self.tick_aws();
        self.tick_shells();
        if self.toast.as_ref().is_some_and(|(_, at)| at.elapsed() > Duration::from_secs(6)) {
            self.toast = None;
        }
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
                self.requery();
            }
            Some(Dialog::Any(a)) => {
                a.query.extend(text.chars().filter(|c| !c.is_control()));
                self.any_typed();
            }
            Some(Dialog::Comment(w)) => w.insert(text),
            Some(Dialog::Chats(_)) => self.chats_paste(text),
            Some(Dialog::Next(n)) if n.editing => n.command.extend(text.chars().map(|c| if c.is_control() { ' ' } else { c })),
            Some(Dialog::Find(t)) => t.extend(text.chars().filter(|c| !c.is_control())),
            Some(Dialog::Item(ItemDialog { edit: Edit::Comment(t) | Edit::Status { comment: t, typing: true, .. } | Edit::Who { typed: t, .. } | Edit::Move { typed: t, .. }, sending: false, .. })) => {
                t.extend(text.trim().chars().map(|c| if c.is_control() { ' ' } else { c }));
            }
            Some(Dialog::Approve(a)) if a.typing => a.comment.push_str(&text.split_whitespace().collect::<Vec<_>>().join(" ")),
            Some(Dialog::New(n)) if n.field == Field::Description => n.description.extend(text.chars().filter(|c| !c.is_control())),
            Some(Dialog::New(n)) => {
                n.ticket = naming::first_ticket(text).unwrap_or_else(|| {
                    text.chars().fold(String::new(), |t, c| t.clone() + &naming::ticket_char(&t, c).map(String::from).unwrap_or_default())
                });
                n.field = Field::Ticket;
                n.ticket_changed(&self.worktrees);
            }
            Some(_) => {}
            None => {
                if self.settings.is_some() {
                    self.settings_paste(text);
                } else if self.aws.on {
                    self.aws_paste(text);
                } else if self.items.on {
                    self.items_paste(text);
                } else if self.on_shell() {
                    if let Some(s) = self.shell() {
                        s.term.paste(text);
                    }
                } else if self.file.is_none()
                    && !self.pipes.on
                    && !self.reviewing
                    && !self.on_overview()
                    && !self.on_ticket()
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
        let first = set::prefix().chars().last().unwrap_or('G').to_ascii_lowercase();
        let first = k.modifiers == KeyModifiers::CONTROL && k.code == KeyCode::Char(first);
        if std::mem::take(&mut self.prefix) {
            // Twice sends one to Claude, which uses Ctrl-G for "open in editor".
            return match first {
                true if self.pipes.on || self.items.on || self.aws.on || self.settings.is_some() => {}
                true => self.pane_key(k),
                false => self.command(k),
            };
        }
        if first {
            self.prefix = true;
        } else if self.settings.is_some() {
            self.settings_key(k);
        } else if self.aws.on {
            self.aws_key(k);
        } else if self.items.on {
            self.items_key(k);
        } else if self.pipes.on {
            self.pipe_key(k);
        } else if self.focus == Focus::Files {
            self.files_key(k);
        } else {
            self.pane_key(k);
        }
    }

    pub fn command(&mut self, k: KeyEvent) {
        if !matches!(k.code, KeyCode::Char(' ' | ',' | 'm' | '?' | 'q')) {
            self.settings = None;
        }
        // Most of these are about sessions, so go back to them first.
        if self.items.on && !matches!(k.code, KeyCode::Char(' ' | ',' | 'T' | 'm' | '?' | 'q' | 't')) {
            self.items.on = false;
        }
        if self.aws.on && !matches!(k.code, KeyCode::Char(' ' | ',' | 'A' | 'm' | '?' | 'q' | 't')) {
            self.aws.on = false;
        }
        if self.pipes.on && !matches!(k.code, KeyCode::Char(' ' | ',' | 'l' | 'b' | 'm' | '?' | 'q' | 't')) {
            self.leave_pipes();
        }
        match k.code {
            KeyCode::Char(c @ '1'..='9') => {
                let i = c as usize - '1' as usize;
                if let Some(s) = self.numbered().get(i).map(|at| &self.sessions[*at]) {
                    self.select(s.id.clone(), true);
                }
            }
            KeyCode::Char(' ') => self.open_any(),
            KeyCode::Char('c') => self.show_chat(),
            KeyCode::Char('`') => self.switch_shell(),
            KeyCode::Char('i') => self.show_this_ticket(),
            KeyCode::Char('N') => self.show_next(),
            KeyCode::Char('d') => self.show_changes_tab(),
            KeyCode::Char('l') if self.pipes.on => self.leave_pipes(),
            KeyCode::Char('l') => self.show_pipes(),
            KeyCode::Char('A') if self.aws.on => self.aws.on = false,
            KeyCode::Char('A') => self.show_aws(),
            KeyCode::Char('T') if self.items.on => self.items.on = false,
            KeyCode::Char('T') => self.show_items(),
            KeyCode::Char('r') if self.prs.on => self.leave_prs(),
            KeyCode::Char('r') => self.show_prs(),
            KeyCode::Char('o') if self.prs.on => self.show_pr_tab(PrTab::Overview),
            KeyCode::Char('/' | 'f' | 'e') if self.prs.on && !self.worktree().is_dir() => {
                self.say("Checking this pull request out first. Try again in a moment.");
                self.with_checkout(Then::Files);
            }
            KeyCode::Char('e') => {
                self.press(Button::Side(Side::Files));
                self.focus = if self.focus == Focus::Files { Focus::Main } else { Focus::Files };
                self.hide_side &= self.focus == Focus::Main;
            }
            KeyCode::Char('/') => self.find_file(),
            KeyCode::Char('s') => {
                self.open_chats();
            }
            KeyCode::Char('w') => {
                self.leave_prs();
                let items = self.worktrees.iter().map(|w| (self.short(&w.path), w.path.to_string_lossy().into())).collect();
                self.dialog = Some(Dialog::Pick(Picker::new(PickKind::Worktree, items)));
            }
            KeyCode::Char('n') => {
                self.want_items();
                let mut n = NewSession::new(&self.worktrees);
                n.look_up(self.items.list.as_deref().unwrap_or_default());
                self.dialog = Some(Dialog::New(n));
            }
            KeyCode::Char('f') => self.dialog = Some(Dialog::Pick(Picker::new(PickKind::Text, vec![]))),
            KeyCode::Char('b') => {
                self.hide_side = !self.hide_side;
                if self.hide_side {
                    self.focus = Focus::Main;
                }
                self.save_layout();
            }
            KeyCode::Char('t') => self.tidy(),
            KeyCode::Char('x') => self.toggle_all_tickets(),
            KeyCode::Char(',') => self.show_settings(None),
            KeyCode::Char('?') => self.dialog = Some(Dialog::Help),
            KeyCode::Char('a') => {
                self.show_archived = !self.show_archived;
                self.relist();
                if self.current().is_none() && !self.prs.on {
                    self.selected = self.session_to_show();
                    self.reveal_selected();
                    self.show_chat();
                    self.watch_current();
                }
            }
            KeyCode::Char('p') => self.toggle_source(),
            KeyCode::Char('m') => self.mouse = !self.mouse,
            KeyCode::Char('q') if self.can_just_quit() => self.quit = true,
            KeyCode::Char('q') => self.dialog = Some(Dialog::Quit),
            _ => {}
        }
    }

    fn tidy(&mut self) {
        self.dialog = Some(Dialog::Tidy(Tidy { items: None, selected: 0, confirming: false, removing: false }));
        // A session that's running, here or elsewhere, needs its worktree.
        let running = self.all.iter().chain(&self.fresh).filter(|s| self.live.contains_key(&s.id) || self.terms.contains_key(&s.id));
        let mut in_use: Vec<PathBuf> = running.map(|s| s.worktree.clone()).collect();
        in_use.extend(self.live.values().filter_map(|l| Some(sessions::worktree_of(&l.cwd, &self.worktrees)?.to_path_buf())));
        in_use.extend(self.shells.values().filter_map(|s| Some(sessions::worktree_of(&s.dir, &self.worktrees)?.to_path_buf())));
        let (tx, worktrees) = (self.tx.clone(), self.worktrees.clone());
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Tidy(tidy::look(&worktrees, &in_use)));
        });
    }

    fn layout_file() -> Option<PathBuf> {
        let state = std::env::var_os("XDG_STATE_HOME").map(PathBuf::from);
        let state = state.or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".local/state")))?;
        Some(state.join("coded/layout.json"))
    }

    pub fn load_seen(&mut self) {
        let saved = Self::layout_file().and_then(|f| std::fs::read(f.with_file_name("seen.json")).ok());
        let ids: Vec<u64> = saved.and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        self.seen = ids.into_iter().collect();
    }

    fn save_seen(&self) {
        if let Some(f) = Self::layout_file().filter(|_| self.diffs.is_some()) {
            let _ = f.parent().map(std::fs::create_dir_all);
            let ids: Vec<u64> = self.seen.iter().copied().collect();
            let _ = std::fs::write(f.with_file_name("seen.json"), serde_json::json!(ids).to_string());
        }
    }

    pub fn load_layout(&mut self) {
        let saved = Self::layout_file().and_then(|f| std::fs::read(f).ok());
        let Some(v) = saved.and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()) else { return };
        let size = |k: &str| v[k].as_u64().map(|n| n.min(1000) as u16);
        (self.side_width, self.list_height) = (size("side_width"), size("list_height"));
        self.hide_side = v["hide_side"] == true;
        self.settings_preview = v["settings_preview"] == true;
    }

    fn save_layout(&self) {
        let v = serde_json::json!({"side_width": self.side_width, "list_height": self.list_height, "hide_side": self.hide_side, "settings_preview": self.settings_preview});
        if let Some(f) = Self::layout_file() {
            let _ = f.parent().map(std::fs::create_dir_all);
            let _ = std::fs::write(f, v.to_string());
        }
    }

    /// Filters the list again, or for a text search, starts a new one.
    fn requery(&mut self) {
        let worktree = self.worktree();
        let Some(Dialog::Pick(p)) = &mut self.dialog else { return };
        if p.kind != PickKind::Text {
            return p.filter();
        }
        let query = p.query.clone();
        p.busy = query.trim().chars().count() > 1;
        if !p.busy {
            (p.items, p.shown) = (vec![], vec![]);
            return;
        }
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let found = repo::search(&worktree, &query, 500);
            let _ = tx.send(Msg::Found(query, found));
        });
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
        if self.side == Side::Changes {
            match k.code {
                KeyCode::Up | KeyCode::Char('k') => self.review_step(|r, _| r.next_file(false)),
                KeyCode::Down | KeyCode::Char('j') => self.review_step(|r, _| r.next_file(true)),
                KeyCode::Char(' ') => self.toggle_seen(),
                KeyCode::Left | KeyCode::Char('h') => self.review_step(|r, seen| r.step_folder(false, seen)),
                KeyCode::Right | KeyCode::Char('l') => self.review_step(|r, seen| r.step_folder(true, seen)),
                KeyCode::Enter | KeyCode::Tab => self.show_changes_tab(),
                KeyCode::Esc => self.leave(),
                _ => {}
            }
            return;
        }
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
            KeyCode::Esc => self.leave(),
            _ => {}
        }
    }

    fn pane_key(&mut self, k: KeyEvent) {
        let page = self.areas.main.height.max(2) as isize - 1;
        if let Some(f) = &mut self.file {
            let total = f.line_count();
            if let (Some((_, end)), Some(by)) = (&mut f.marked, match k.code {
                KeyCode::Up | KeyCode::Char('k') => Some(-1),
                KeyCode::Down | KeyCode::Char('j') => Some(1),
                _ => None,
            }) {
                *end = end.saturating_add_signed(by).clamp(1, total.max(1));
                let line = *end;
                if !f.drawn.contains(&line) {
                    self.jump(line);
                }
                return;
            }
            match k.code {
                KeyCode::Up | KeyCode::Char('k') => self.scroll_file(-1),
                KeyCode::Down | KeyCode::Char('j') => self.scroll_file(1),
                KeyCode::PageUp | KeyCode::Char('b') => self.scroll_file(-page),
                KeyCode::PageDown | KeyCode::Char(' ') => self.scroll_file(page),
                KeyCode::Home | KeyCode::Char('g') => self.scroll_file(isize::MIN),
                KeyCode::End | KeyCode::Char('G') => self.scroll_file(isize::MAX),
                KeyCode::Char('/') => self.find_file(),
                KeyCode::Char('f') => self.dialog = Some(Dialog::Find(String::new())),
                KeyCode::Char(c @ ('n' | 'N')) if self.find.is_empty() => self.next_change(c == 'n'),
                KeyCode::Char('n') => self.find_next(true, None),
                KeyCode::Char('N') => self.find_next(false, None),
                KeyCode::Char('p') => self.toggle_source(),
                KeyCode::Char('d') => self.toggle_changes(),
                KeyCode::Char(c @ (']' | '[')) => self.next_changed_file(c == ']'),
                KeyCode::Char('v') => {
                    let line = f.drawn.get(f.drawn.len() / 4).copied();
                    f.marked = line.map(|l| (l, l));
                }
                KeyCode::Enter if f.marked.is_some() => self.write_comment(),
                KeyCode::Backspace => self.back(),
                KeyCode::Tab => self.focus = Focus::Files,
                KeyCode::Esc if f.marked.is_some() || !self.find.is_empty() => {
                    f.marked = None;
                    self.find.clear();
                }
                // Back to the review if that's where you opened it.
                KeyCode::Esc if self.reviewing => self.file = None,
                KeyCode::Char('S') if self.prs.on => self.hand_over_pr_notes(),
                KeyCode::Char('S') => self.send_kept(),
                KeyCode::Esc => self.leave(),
                _ => {}
            }
            return;
        }
        if self.reviewing {
            if !(self.prs.on && self.pr_key(k)) {
                self.review_key(k);
            }
            return;
        }
        if self.prs.on {
            return self.pr_pane_key(k);
        }
        if self.on_ticket() {
            return self.ticket_key(k);
        }
        if self.on_shell() {
            return self.shell_key(k);
        }
        let Some(id) = self.selected.clone() else { return };
        if k.code == KeyCode::Enter && self.terms.get(&id).is_some_and(|t| matches!(t.prompt(), Prompt::Holds(_))) {
            self.about_to_reply(&id);
        }
        match self.terms.get(&id) {
            Some(t) => t.key(k),
            None if k.code == KeyCode::Enter => self.open_session(),
            None => {}
        }
    }

    /// Switches a Markdown file between preview and source.
    fn toggle_source(&mut self) {
        if self.file.as_ref().is_some_and(FileView::has_preview) {
            self.set_mode(if self.mode() == Mode::Preview { Mode::Source } else { Mode::Preview });
        }
    }

    /// Selects the next block of changed lines in the open file, turning changes on.
    fn next_change(&mut self, forward: bool) {
        if self.mode() != Mode::Changes {
            return self.toggle_changes();
        }
        let Some(f) = &mut self.file else { return };
        let Some(d) = f.diff() else { return };
        let rows = f.diff_rows();
        let changed = |r: usize| matches!(rows[r].at, At::Item(_, i) if matches!(&d.items[i], Item::Line(l) if l.kind != diff::Kind::Same));
        let starts: Vec<usize> = (0..rows.len()).filter(|r| changed(*r) && (*r == 0 || !changed(*r - 1))).collect();
        let here = f.marked.map(|m| f.row_at(Mode::Changes, m.0.min(m.1)));
        let to = match (forward, here) {
            (true, None) => starts.iter().find(|s| **s >= f.scroll),
            (true, Some(h)) => starts.iter().find(|s| **s > h),
            (false, None) => starts.iter().rev().find(|s| **s < f.scroll),
            (false, Some(h)) => starts.iter().rev().find(|s| **s < h),
        };
        let Some(start) = to.copied() else { return self.say(if forward { "That was the last change." } else { "That was the first change." }) };
        let end = (start..rows.len()).take_while(|r| changed(*r)).last().unwrap_or(start);
        let line = (f.diff_line(start), f.diff_line(end));
        f.marked = Some(line);
        f.scroll = start.saturating_sub(self.areas.main.height as usize / 4);
    }

    fn next_changed_file(&mut self, forward: bool) {
        let files = self.tree().changed();
        let Some(f) = &self.file else { return };
        let at = files.iter().position(|p| *p == f.path);
        let to = match (at, forward) {
            (Some(i), true) => files.get(i + 1),
            (Some(i), false) => i.checked_sub(1).and_then(|i| files.get(i)),
            (None, _) => files.first(),
        };
        match to.cloned() {
            Some(p) => {
                self.tree().reveal(&p);
                self.open_file(p);
            }
            None => self.say(if forward { "That was the last changed file." } else { "That was the first changed file." }),
        }
    }

    fn review_step(&mut self, step: impl FnOnce(&mut Review, &std::collections::HashSet<u64>)) {
        if self.prs.on && !self.reviewing {
            self.show_pr_tab(PrTab::Changes);
        }
        self.reviewing = true;
        self.file = None;
        let (w, height) = (self.worktree(), self.areas.main.height as usize);
        let scope = self.first_scope();
        let r = self.reviews.entry(w).or_insert_with(|| Review::on(scope));
        step(r, &self.seen);
        r.follow_cursor(height);
    }

    fn toggle_seen(&mut self) {
        let w = self.worktree();
        if let Some(r) = self.reviews.get_mut(&w) {
            r.toggle_seen(&mut self.seen);
            r.follow_cursor(self.areas.main.height as usize);
            self.save_seen();
        }
    }

    fn review_key(&mut self, k: KeyEvent) {
        let page = self.areas.main.height.max(2) as isize - 1;
        match k.code {
            KeyCode::Up | KeyCode::Char('k') => self.review_step(|r, _| r.move_by(-1)),
            KeyCode::Down | KeyCode::Char('j') => self.review_step(|r, _| r.move_by(1)),
            KeyCode::PageUp => self.review_step(|r, _| r.move_by(-page)),
            KeyCode::PageDown => self.review_step(|r, _| r.move_by(page)),
            KeyCode::Home | KeyCode::Char('g') => self.review_step(|r, _| r.move_to(0)),
            KeyCode::End | KeyCode::Char('G') => self.review_step(|r, _| r.move_to(usize::MAX)),
            KeyCode::Char('n') => self.review_step(|r, _| r.next_change(true)),
            KeyCode::Char('N') => self.review_step(|r, _| r.next_change(false)),
            KeyCode::Char(']') => self.review_step(|r, _| r.next_file(true)),
            KeyCode::Char('[') => self.review_step(|r, _| r.next_file(false)),
            KeyCode::Left => self.review_step(|r, seen| r.fold(true, seen)),
            KeyCode::Right => self.review_step(|r, seen| r.fold(false, seen)),
            KeyCode::Char(c @ ('c' | 'C')) => {
                let mut any = false;
                self.review_step(|r, seen| any = r.next_note(c == 'c', seen));
                if !any {
                    self.say("There are no comments here. Enter adds one.");
                }
            }
            KeyCode::Char('v') if self.review().note().is_some_and(|n| self.review().notes[n].sent.is_some()) => {
                self.review_step(|r, seen| {
                    r.toggle_done(seen);
                });
            }
            KeyCode::Char('v') => self.review_step(|r, _| r.anchor = if r.anchor.is_some() { None } else { Some(r.cursor) }),
            KeyCode::Char(' ') => self.toggle_seen(),
            KeyCode::Char('x') | KeyCode::Delete => {
                let mut gone = false;
                self.review_step(|r, seen| gone = r.delete_note(seen));
                if !gone {
                    self.say("Move to a comment first, then x deletes it.");
                }
            }
            KeyCode::Enter => self.write_comment(),
            KeyCode::Char('o') => self.open_from_review(),
            KeyCode::Char('u') => {
                let now = self.review().scope;
                let other = match now {
                    Scope::Branch if !self.prs.on => Scope::Uncommitted,
                    Scope::Uncommitted => Scope::SinceReply,
                    Scope::Branch if self.prs.current().and_then(|p| self.prs.since(p)).is_some() => Scope::SinceLooked,
                    Scope::Branch => return self.say("There's nothing newer than when you last looked."),
                    _ => Scope::Branch,
                };
                self.press(Button::Scope(other));
            }
            KeyCode::Char('S') => self.send_kept(),
            KeyCode::Char('/') => self.command(k),
            KeyCode::Tab => self.focus = Focus::Files,
            KeyCode::Esc if self.review().anchor.is_some() => self.review().anchor = None,
            KeyCode::Esc => self.leave(),
            _ => {}
        }
    }

    /// Opens the file under the cursor, at the same line.
    fn open_from_review(&mut self) {
        let w = self.worktree();
        let r = self.review();
        let Some(f) = r.file().map(|f| &r.files[f]) else { return };
        if f.what == diff::What::Deleted {
            return self.say("This file has been deleted.");
        }
        let path = f.path.clone();
        let line = r.draft().filter(|d| !d.removed).map(|d| d.from);
        if self.prs.on {
            return self.with_checkout(Then::Open(path, line));
        }
        self.visit(w.join(path), line);
    }

    /// Sends every comment you've kept.
    fn send_kept(&mut self) {
        let w = self.worktree();
        let seen = &self.seen;
        let notes = self.reviews.get_mut(&w).map(|r| r.take_notes(seen)).unwrap_or_default();
        if notes.is_empty() {
            return self.say("There's nothing to send. Tab in the comment box keeps a comment for later.");
        }
        self.send_comments(w, notes);
    }

    fn comment_text(&self, id: &str, worktree: &Path, n: &Note) -> String {
        // Counted from the folder Claude is in, so it finds the right copy of the file.
        let full = worktree.join(&n.path);
        let cwd = self.live.get(id).map_or(worktree, |l| l.cwd.as_path());
        format!("{} {} (\"{}\"): {}", full.strip_prefix(cwd).unwrap_or(&full).display(), n.lines(), n.quote, n.text)
    }

    fn scroll_file(&mut self, by: isize) {
        let height = self.areas.main.height as usize;
        let mode = self.mode();
        if let Some(f) = &mut self.file {
            let lines = f.height(mode);
            // Leaves half a screen spare, since long source lines wrap.
            f.scroll = f.scroll.saturating_add_signed(by).min(lines.saturating_sub(height / 2));
        }
    }

    fn dialog_key(&mut self, k: KeyEvent) {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        if !ctrl && self.approve_key(k) {
            return;
        }
        if matches!(self.dialog, Some(Dialog::Item(_))) {
            return self.item_key(k);
        }
        if matches!(self.dialog, Some(Dialog::Next(_))) {
            return self.next_key(k);
        }
        if matches!(self.dialog, Some(Dialog::Chats(_))) {
            return self.chats_key(k);
        }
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
            Some(Dialog::Agree) => match k.code {
                KeyCode::Char(c @ ('y' | 'n')) => self.agree(c == 'y'),
                _ => {}
            },
            Some(Dialog::Board(_)) => self.board_key(k),
            Some(Dialog::Profiles(_)) => self.profiles_key(k),
            Some(Dialog::Suggest(_)) => self.suggest_key(k),
            Some(Dialog::Give(_)) => self.give_key(k),
            Some(Dialog::Item(_)) => {}
            // While you're finding a ticket, the arrows and Enter are for the ones it found.
            Some(Dialog::New(n)) if n.field == Field::Ticket && !n.find.is_empty() && !ctrl => match k.code {
                KeyCode::Up => n.match_at = n.match_at.saturating_sub(1),
                KeyCode::Down => n.match_at = (n.match_at + 1).min(n.matches.len().saturating_sub(1)),
                KeyCode::Enter | KeyCode::Tab => n.take_match(&self.worktrees),
                KeyCode::Backspace => {
                    n.find.pop();
                    n.search();
                }
                KeyCode::Char(c) => {
                    n.find.push(c);
                    n.search();
                }
                _ => {}
            },
            Some(Dialog::New(n)) => match k.code {
                KeyCode::Enter => {
                    if let Some(Dialog::New(n)) = self.dialog.take() {
                        self.start_new(n);
                    }
                }
                KeyCode::Tab | KeyCode::Down => n.field = n.field.step(true, n.can_claim()),
                KeyCode::BackTab | KeyCode::Up => n.field = n.field.step(false, n.can_claim()),
                KeyCode::Left => n.change(false),
                KeyCode::Right => n.change(true),
                KeyCode::Backspace if n.field == Field::Ticket => {
                    n.ticket.pop();
                    n.ticket_changed(&self.worktrees);
                }
                KeyCode::Backspace if n.field == Field::Description => {
                    n.description.pop();
                }
                KeyCode::Char(c) if n.field == Field::Description && !ctrl => n.description.push(c),
                // Typing a number anywhere else means the ticket.
                KeyCode::Char(c) if !ctrl && naming::ticket_char(&n.ticket, c).is_some() => {
                    n.field = Field::Ticket;
                    n.ticket.extend(naming::ticket_char(&n.ticket, c));
                    n.ticket_changed(&self.worktrees);
                }
                KeyCode::Char(c) if n.field == Field::Ticket && !ctrl && c.is_alphabetic() && !n.items.is_empty() => {
                    n.ticket.clear();
                    n.ticket_changed(&self.worktrees);
                    n.find.push(c);
                    n.search();
                }
                KeyCode::Char(' ') => n.change(true),
                _ => {}
            },
            Some(Dialog::Comment(w)) => match k.code {
                KeyCode::Enter | KeyCode::Tab if k.modifiers.is_empty() => {
                    if w.text().is_empty() {
                        self.dialog = None;
                    } else if let Some(Dialog::Comment(w)) = self.dialog.take() {
                        let keeps = set::get().is(Id::CommentEnter, set::KEEPS);
                        self.finish_comment(w, (k.code == KeyCode::Tab) != keeps);
                    }
                }
                _ => w.key(k),
            },
            Some(Dialog::Find(t)) => match k.code {
                KeyCode::Enter => self.dialog = None,
                KeyCode::Backspace | KeyCode::Char(_) if !ctrl => {
                    match k.code {
                        KeyCode::Char(c) => t.push(c),
                        _ => drop(t.pop()),
                    }
                    self.find = t.clone();
                    let here = self.file.as_ref().and_then(|f| f.marked.map(|m| m.1).or(f.drawn.first().copied()));
                    self.toast = None;
                    self.find_next(true, Some(here.unwrap_or(1)));
                }
                _ => {}
            },
            Some(Dialog::Help) => self.dialog = None,
            Some(Dialog::Next(_) | Dialog::Chats(_)) => {}
            Some(Dialog::Vote { .. }) => self.vote_key(k),
            Some(Dialog::Approve(_)) => {}
            Some(Dialog::Tidy(t)) => {
                let Some(items) = t.items.as_mut().filter(|_| !t.removing) else { return };
                let removable = |c: &Candidate| !matches!(c.state, State::Keep(_));
                if t.confirming {
                    match k.code {
                        KeyCode::Char('y') => {
                            let paths: Vec<PathBuf> = items.iter().filter(|c| c.picked).map(|c| c.path.clone()).collect();
                            t.removing = true;
                            let (tx, root) = (self.tx.clone(), self.root.clone());
                            std::thread::spawn(move || {
                                let (gone, problems) = tidy::remove(&root, &paths);
                                let _ = tx.send(Msg::Tidied(gone, problems));
                            });
                        }
                        KeyCode::Char('n') => t.confirming = false,
                        _ => {}
                    }
                    return;
                }
                match k.code {
                    KeyCode::Up | KeyCode::Char('k') => t.selected = t.selected.saturating_sub(1),
                    KeyCode::Down | KeyCode::Char('j') => t.selected = (t.selected + 1).min(items.len().saturating_sub(1)),
                    KeyCode::Char(' ') => {
                        if let Some(c) = items.get_mut(t.selected).filter(|c| removable(c)) {
                            c.picked = !c.picked;
                        }
                    }
                    KeyCode::Char('m') => items.iter_mut().filter(|c| c.state == State::Merged).for_each(|c| c.picked = true),
                    KeyCode::Enter => t.confirming = items.iter().any(|c| c.picked),
                    _ => {}
                }
            }
            Some(Dialog::Any(_)) => self.any_key(k),
            Some(Dialog::Pick(p)) => match k.code {
                KeyCode::Up => p.selected = p.selected.saturating_sub(1),
                KeyCode::Down => p.selected = (p.selected + 1).min(p.shown.len().saturating_sub(1)),
                KeyCode::Backspace => {
                    p.query.pop();
                    self.requery();
                }
                KeyCode::Char(c) if !ctrl => {
                    p.query.push(c);
                    self.requery();
                }
                KeyCode::Enter => {
                    let Some((label, value)) = p.shown.get(p.selected).map(|i| p.items[*i].clone()) else { return };
                    let Some(Dialog::Pick(p)) = self.dialog.take() else { return };
                    match p.kind {
                        PickKind::File => {
                            let path = self.worktree().join(label);
                            self.visit(path, None);
                        }
                        PickKind::Text => {
                            let Some((path, line)) = label.rsplit_once(':') else { return };
                            let path = self.worktree().join(path);
                            self.find = p.query.clone();
                            self.visit(path, line.parse().ok());
                        }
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
        if self.settings.is_some() {
            return self.settings_mouse(m);
        }
        let at = (m.column, m.row).into();
        let Areas { sessions, files, main, divider, split } = self.areas;
        let click = m.kind == MouseEventKind::Down(MouseButton::Left);
        if self.dragging(m) {
            return;
        }
        if click && let Some((_, b)) = self.buttons.iter().find(|(r, _)| r.contains(at)) {
            return self.press(*b);
        }
        if click && (divider.contains(at) || split.contains(at)) {
            self.drag = Some(if divider.contains(at) { Drag::Side } else { Drag::Split });
            return;
        }
        let wheel = match m.kind {
            MouseEventKind::ScrollUp => -3,
            MouseEventKind::ScrollDown => 3,
            _ => 0,
        };
        if self.items.on {
            return self.items_mouse(m);
        }
        if self.aws.on {
            return self.aws_mouse(at, click, wheel);
        }
        if self.pipes.on {
            return self.pipe_mouse(at, click, wheel);
        }
        if sessions.contains(at) && self.prs.on {
            if click && let Some(Some(id)) = self.prs.drawn.get((m.row - sessions.y) as usize).copied() {
                self.select_pr(Some(id));
            }
            self.prs.list_scroll = self.prs.list_scroll.saturating_add_signed(wheel);
        } else if sessions.contains(at) {
            let mut entries = self.entries();
            let max = entries.len().saturating_sub(sessions.height as usize);
            let row = self.session_scroll + (m.row - sessions.y) as usize;
            if click && row < entries.len() {
                match entries.swap_remove(row) {
                    Entry::Session { at, .. } | Entry::Question(at) => self.select(self.sessions[at].id.clone(), true),
                    Entry::Ticket { ticket, .. } => self.click_ticket(ticket),
                    Entry::Heading(_) => {}
                }
            }
            self.session_scroll = self.session_scroll.saturating_add_signed(wheel).min(max);
        } else if files.contains(at) && self.side == Side::Changes {
            if click {
                match self.change_list.get((m.row - files.y) as usize).cloned() {
                    Some(Branch::File { at, .. }) => {
                        self.focus = Focus::Main;
                        self.review_step(|r, _| r.show_file(at));
                        self.review().show_file(at);
                    }
                    Some(Branch::Folder { path, open, .. }) => self.review().set_folder(path, !open),
                    None => {}
                }
            }
            self.list_scroll = self.list_scroll.saturating_add_signed(wheel);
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
            let (x, y) = (m.column - main.x, m.row - main.y);
            if let Some(f) = &mut self.file {
                if click && let Some(line) = f.drawn.get(y as usize).copied() {
                    f.marked = None;
                    self.drag = Some(Drag::File { from: (x, y), line });
                }
                self.scroll_file(wheel);
            } else if self.reviewing {
                let r = self.review();
                let row = r.scroll + y as usize;
                if wheel != 0 {
                    r.scroll_by(wheel, main.height as usize);
                } else if click && row < r.rows().len() {
                    r.anchor = None;
                    r.move_to(row);
                    self.drag = Some(Drag::Review { from: (x, y), row });
                }
            } else if self.on_ticket() {
                if let Some(t) = &mut self.ticket {
                    t.scroll = t.scroll.saturating_add_signed(wheel);
                }
            } else if self.on_overview() {
                self.prs.scroll = self.prs.scroll.saturating_add_signed(wheel);
                if click {
                    self.follow_in_overview(x, y);
                }
            } else if self.on_shell() {
                self.shell_mouse(m, main);
            } else if !(click && self.follow_at(x, y))
                && let Some(t) = self.selected.as_ref().and_then(|id| self.terms.get(id))
            {
                t.mouse(m, main);
            }
        }
    }

    /// Follows the link or path at a place in the main pane.
    fn follow_at(&mut self, x: u16, y: u16) -> bool {
        let link = self.file.as_ref().and_then(|f| f.links.iter().find(|(row, cols, _)| *row == y && cols.contains(&x)));
        if let Some((.., to)) = link {
            let to = to.clone();
            if !self.follow(&to) {
                self.say(format!("Can't find {to}"));
            }
            return true;
        }
        let Some(t) = self.main_text.get(y as usize).and_then(|row| paths::at(row, x as usize)) else { return false };
        let text = t.line.map_or(t.text.clone(), |l| format!("{}:{l}", t.text));
        self.follow(&text)
    }

    /// Carries on with whatever the mouse button is holding. True if that used the event.
    fn dragging(&mut self, m: MouseEvent) -> bool {
        let Some(drag) = self.drag else { return false };
        let main = self.areas.main;
        let up = matches!(m.kind, MouseEventKind::Up(_));
        if !up && !matches!(m.kind, MouseEventKind::Drag(_)) {
            // The button was let go somewhere we couldn't see.
            self.drag = None;
            return false;
        }
        match drag {
            Drag::Side => self.side_width = Some(m.column),
            Drag::Split => self.list_height = Some(m.row.saturating_sub(self.areas.sessions.y + 1)),
            Drag::Review { from, row } => {
                let y = m.row.clamp(main.y, main.bottom().max(1) - 1) - main.y;
                let r = self.review();
                if y != from.1 || r.anchor.is_some() {
                    r.anchor = Some(row);
                    r.move_to(r.scroll + y as usize);
                } else if up && let Some(At::Head(_)) = r.rows().get(row).map(|r| r.at) {
                    let folded = r.rows().get(row + 1).is_none_or(|n| matches!(n.at, At::Head(_)));
                    let scroll = r.scroll;
                    self.review_step(|r, seen| r.fold(!folded, seen));
                    self.review().scroll = scroll;
                }
            }
            Drag::Shell { from } => {
                let y = m.row.clamp(main.y, main.bottom().max(1) - 1) - main.y;
                if y != from.1 || self.shell().is_some_and(|s| s.picked.is_some()) {
                    self.pick_lines(from.1, y);
                } else if up {
                    // A click, not a drag.
                    self.follow_at(from.0, from.1);
                }
            }
            Drag::File { from, line } => {
                let y = m.row.clamp(main.y, main.bottom().max(1) - 1) - main.y;
                let moved = y != from.1;
                if let Some(f) = &mut self.file {
                    let end = f.drawn.get(y as usize).or(f.drawn.last()).copied().unwrap_or(line);
                    if moved || f.marked.is_some() {
                        f.marked = Some((line, end));
                    }
                }
                if up && self.file.as_ref().is_some_and(|f| f.marked.is_none()) {
                    // A click, not a drag. The left edge selects, anywhere else follows links.
                    let numbers = match self.mode() {
                        Mode::Preview => 2,
                        Mode::Source => 5,
                        Mode::Changes => DIFF_GUTTER,
                    };
                    if from.0 < numbers {
                        if let Some(f) = &mut self.file {
                            f.marked = Some((line, line));
                        }
                    } else {
                        self.follow_at(from.0, from.1);
                    }
                }
            }
        }
        if up {
            self.drag = None;
            if matches!(drag, Drag::Side | Drag::Split) {
                self.save_layout();
            }
        }
        true
    }
}

/// With every key reported, Caps Lock is left for us to apply.
fn capitals(mut k: KeyEvent) -> KeyEvent {
    if let KeyCode::Char(c) = k.code
        && k.state.contains(KeyEventState::CAPS_LOCK)
        && (k.modifiers - KeyModifiers::SHIFT).is_empty()
        && c.is_lowercase()
    {
        k.code = KeyCode::Char(c.to_uppercase().next().unwrap_or(c));
    }
    k
}

impl Picker {
    fn new(kind: PickKind, items: Vec<(String, String)>) -> Self {
        let mut p = Self { kind, query: String::new(), items, shown: vec![], selected: 0, busy: false };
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
        let mut tracker = plan::Tracker::default();
        let mut worktrees = first;
        for round in 0u64.. {
            if round % 3 == 2 {
                worktrees = repo::worktrees(&root).unwrap_or(worktrees);
            }
            // Asked for first, so that once Claude has stopped, its last message is there to read.
            let live = sessions::live();
            let sessions = scanner.scan(&worktrees);
            let work = tracker.look(&worktrees, &sessions);
            if tx.send(Msg::Scan { worktrees: worktrees.clone(), sessions, live, work }).is_err() {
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

/// Compares worktrees when asked. Answers twice: at once in plain text, then with colours.
fn spawn_differ(tx: Sender<Msg>) -> Sender<(PathBuf, Scope, Option<Reply>)> {
    let (ask, rx) = channel::<(PathBuf, Scope, Option<Reply>)>();
    std::thread::spawn(move || {
        let mut last: Option<(PathBuf, Scope, u64)> = None;
        let mut before: Vec<FileDiff> = vec![];
        // The same, for changes since a reply.
        let mut since: Option<(Reply, String)> = None;
        while let Ok(mut want) = rx.recv() {
            while let Ok(newer) = rx.try_recv() {
                want = newer;
            }
            let (dir, scope, reply) = want;
            if let Some(r) = reply {
                let known = since.as_ref().filter(|(was, _)| *was == r && last.is_none()).map(|(_, now)| now.as_str());
                let Ok(Some((now, mut files))) = r.changes(known) else { continue };
                if known.is_none() {
                    before.clear();
                    let _ = tx.send(Msg::Diffs(dir.clone(), scope, files.clone()));
                }
                r.colour(&now, &mut files, &before);
                before = files.clone();
                (last, since) = (None, Some((r, now)));
                if tx.send(Msg::Diffs(dir, scope, files)).is_err() {
                    return;
                }
                continue;
            }
            let known = last.as_ref().filter(|(d, s, _)| *d == dir && *s == scope).map(|(.., n)| *n);
            let Ok(Some((seal, mut files))) = diff::all(&dir, scope, known) else { continue };
            last = Some((dir.clone(), scope, seal));
            if before.is_empty() || known.is_none() {
                let _ = tx.send(Msg::Diffs(dir.clone(), scope, files.clone()));
            }
            diff::colour_all(&dir, scope, &mut files, &before);
            before = files.clone();
            if tx.send(Msg::Diffs(dir, scope, files)).is_err() {
                return;
            }
        }
    });
    ask
}

/// The scope that worktrees start on.
fn opening_scope() -> Scope {
    match set::get().text(Id::OpenChanges).as_str() {
        set::NOT_COMMITTED => Scope::Uncommitted,
        set::SINCE_REPLY => Scope::SinceReply,
        _ => Scope::Branch,
    }
}

/// Your options for every claude: from the settings, then the command line. Chrome too, unless they say.
pub fn claude_options(given: &[String]) -> Vec<String> {
    let s = set::get();
    let mut all = set::split_options(&s.text(Id::Options)).unwrap_or_default();
    all.extend_from_slice(given);
    if !all.iter().any(|a| a == "--chrome" || a == "--no-chrome") {
        all.push(if s.on(Id::Chrome) { "--chrome" } else { "--no-chrome" }.into());
    }
    all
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
    fn sessions_get_your_options_and_chrome_unless_you_say() {
        let options = |given: &[&str]| claude_options(&given.iter().map(|a| a.to_string()).collect::<Vec<_>>()).join(" ");
        assert_eq!(options(&[]), "--chrome");
        assert_eq!(options(&["--no-chrome"]), "--no-chrome");
        let mut s = (*set::get()).clone();
        s.set(Id::Options, Some("--model opus"), false).unwrap();
        s.force(Id::Chrome, false, "--no-chrome");
        set::put_in_use(s);
        assert_eq!(options(&["--verbose"]), "--model opus --verbose --no-chrome");
    }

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
