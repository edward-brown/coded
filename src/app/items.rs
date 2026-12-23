//! Tickets from Azure DevOps: the list, searching it, and changing one.
use super::*;
use crate::items::{self, Assign, Category, Change, Details, Item, Outcome, Person, Project};
use crate::plan::Stage;
use crate::prs::Remote;

pub enum ItemNews {
    List(Result<Vec<Item>, String>, Project, String),
    Details(u64, Result<Box<Details>, String>),
    /// What a search found, and what it was for.
    Found(String, bool, Result<Vec<Item>, String>),
    Changed(u64, Change, Result<Outcome, String>),
}

pub enum ItemJob {
    List,
    Details(u64, Vec<Item>),
    Search(String, bool),
}

/// Which tickets to show: one board, or one team's area with everything under it.
#[derive(Clone, Debug, PartialEq)]
pub enum Board {
    Iteration(String),
    Area(String),
}

#[derive(Default)]
pub struct Items {
    /// Tickets are on show in place of sessions.
    pub on: bool,
    /// `None` until they've been fetched.
    pub list: Option<Vec<Item>>,
    pub project: Project,
    pub problem: Option<String>,
    pub selected: Option<u64>,
    pub query: String,
    pub typing: bool,
    /// Search the ones that are over too.
    pub closed: bool,
    found: Option<(String, bool, Vec<Item>)>,
    /// Azure DevOps is still looking.
    pub searching: bool,
    pub board: Option<Board>,
    pub details: HashMap<u64, Details>,
    pub problems: HashMap<u64, String>,
    pub scroll: usize,
    pub list_scroll: usize,
    pub follow: bool,
    /// Groups you've opened or closed by hand.
    turned: HashMap<String, bool>,
    /// What was drawn on each row of the list.
    pub drawn: Vec<Option<ListRow>>,
    pub links: Vec<(u16, std::ops::Range<u16>, String)>,
    /// How you're known, such as your email address.
    pub you: String,
    jobs: Option<Sender<ItemJob>>,
    asked: Option<Instant>,
    /// What to do once a change has gone through.
    after: Option<After>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ListRow {
    /// A name, how many are in it, and whether it's open. One that's always open has no key.
    Heading { name: String, count: usize, key: Option<String>, open: bool },
    Item(Box<Item>),
}

pub enum After {
    Start(Box<NewSession>, Option<String>),
    /// Its next step needs you to look at it first.
    Next(String),
}

pub struct ItemDialog {
    pub item: Item,
    pub edit: Edit,
    pub sending: bool,
    pub problem: Option<String>,
}

pub enum Edit {
    Status { at: usize, comment: String, typing: bool },
    Who { typed: String, at: usize },
    /// Moves the ticket to another board.
    Move { typed: String, at: usize },
    Comment(String),
    Start { claim: bool, session: bool, at: usize, change: Change, command: String, place: String },
    /// Someone changed it first.
    Moved { by: String, change: Change },
}

/// Which board to show. `None` is all of them.
pub struct BoardPick {
    pub typed: String,
    pub at: usize,
}

const REFRESH: Duration = Duration::from_secs(120);
/// With more than this going spare, they start closed up.
const MANY: usize = 15;
/// Shorter searches find too much to be worth asking for.
const SEARCH_FROM: usize = 3;

/// What you've typed, split into words to look for and ways of narrowing it down.
#[derive(Debug, Default, PartialEq)]
struct Query {
    words: Vec<String>,
    narrow: Vec<Narrow>,
}

#[derive(Debug, PartialEq)]
enum Narrow {
    Mine,
    Nobody,
    Who(String),
    Board(String),
    Kind(String),
    Status(String),
}

impl Query {
    fn read(typed: &str, project: &Project) -> Self {
        let mut q = Query::default();
        let status = |w: &str| {
            let known = project.statuses.values().flatten().any(|s| s.name.to_lowercase() == w);
            known || (project.statuses.is_empty() && ["new", "active", "resolved", "closed"].contains(&w))
        };
        for w in typed.to_lowercase().split_whitespace() {
            let narrow = match w {
                "mine" | "@me" => Narrow::Mine,
                "nobody" => Narrow::Nobody,
                "bug" | "story" | "task" | "feature" | "epic" => Narrow::Kind(w.into()),
                _ if w.starts_with('@') => Narrow::Who(w[1..].into()),
                _ if w.starts_with('#') => Narrow::Board(w[1..].into()),
                _ if status(w) => Narrow::Status(w.into()),
                _ => {
                    q.words.push(w.into());
                    continue;
                }
            };
            q.narrow.push(narrow);
        }
        q
    }

    fn text(&self) -> String {
        self.words.join(" ")
    }

    fn lets_in(&self, i: &Item) -> bool {
        self.narrow.iter().all(|n| match n {
            Narrow::Mine => i.yours,
            Narrow::Nobody => i.who.is_none(),
            Narrow::Who(w) => i.who.as_ref().is_some_and(|p| p.name.to_lowercase().split_whitespace().any(|n| n.starts_with(w.as_str())) || p.unique.to_lowercase().starts_with(w.as_str())),
            Narrow::Board(b) => last(&i.board).to_lowercase().contains(b.as_str()) || last(&i.area).to_lowercase().contains(b.as_str()),
            Narrow::Kind(k) => i.kind.to_lowercase().contains(k.as_str()),
            Narrow::Status(s) => i.status.name.to_lowercase() == *s,
        })
    }

    fn in_title(&self, i: &Item) -> bool {
        let title = i.title.to_lowercase();
        self.words.iter().all(|w| title.contains(w.as_str()) || i.id.to_string().starts_with(w.trim_start_matches('#')))
    }
}

fn last(path: &str) -> &str {
    path.rsplit('\\').next().unwrap_or(path)
}

/// A board's whole path, or its name.
pub fn is_board(path: &str, named: &str) -> bool {
    path == named || last(path).eq_ignore_ascii_case(named)
}

impl Board {
    fn has(&self, i: &Item) -> bool {
        match self {
            // The main one holds everything that isn't on a board yet, so the ones under it aren't part of it.
            Board::Iteration(b) => i.board == *b,
            Board::Area(a) => i.area == *a || i.area.strip_prefix(a.as_str()).is_some_and(|r| r.starts_with('\\')),
        }
    }
}

impl Items {
    pub fn known(&self, id: u64) -> Option<&Item> {
        let found = self.found.iter().flat_map(|f| &f.2);
        self.list.iter().flatten().chain(found).find(|i| i.id == id).or_else(|| self.details.get(&id).map(|d| &d.item))
    }

    pub fn current(&self) -> Option<&Item> {
        self.known(self.selected?)
    }

    /// An open ticket by the number coded knows it by.
    pub fn for_ticket(&self, ticket: &str) -> Option<&Item> {
        let id: u64 = ticket.parse().ok()?;
        self.list.iter().flatten().find(|i| i.id == id)
    }

    pub fn board_names(&self) -> Vec<String> {
        let mut all = self.project.boards.clone();
        all.extend(self.list.iter().flatten().map(|i| i.board.clone()).filter(|b| !b.is_empty()));
        all.sort();
        all.dedup();
        all
    }

    pub fn board_name(&self, path: &str) -> String {
        items::board_name(path, &self.board_names())
    }

    /// What the filter is set to, in words.
    pub fn showing(&self) -> String {
        match &self.board {
            None => "All".into(),
            Some(Board::Iteration(b)) => self.board_name(b),
            Some(Board::Area(a)) => last(a).into(),
        }
    }

    /// The boards you can pick from, with how many open tickets each has. The first is all of them.
    pub fn boards(&self, typed: &str) -> Vec<(Option<Board>, String, usize)> {
        let open = || self.list.iter().flatten();
        let mut all = vec![(None, "All".to_string(), open().count())];
        all.extend(items::boards(open(), |i| &i.board).into_iter().map(|(b, n)| (Some(Board::Iteration(b.clone())), self.board_name(&b), n)));
        let areas = items::boards(open(), |i| &i.area);
        // With only one, it's the whole project and says nothing.
        if areas.len() > 1 {
            all.extend(areas.into_iter().map(|(a, _)| {
                let b = Board::Area(a.clone());
                let n = open().filter(|i| b.has(i)).count();
                (Some(b), last(&a).to_string(), n)
            }));
        }
        // One that takes in everything is the same as all of them.
        let total = all[0].2;
        all.retain(|(b, _, n)| !matches!(b, Some(Board::Area(_))) || *n < total);
        let typed = typed.to_lowercase();
        all.retain(|(_, name, _)| name.to_lowercase().contains(&typed));
        all
    }

    /// Boards a ticket can move to.
    pub fn places(&self, typed: &str) -> Vec<(String, String)> {
        let typed = typed.to_lowercase();
        let all = self.board_names();
        let named = all.iter().map(|b| (b.clone(), items::board_name(b, &all)));
        named.filter(|(_, n)| n.to_lowercase().contains(&typed)).collect()
    }

    /// People with open tickets, and how many. You and nobody come first.
    pub fn people(&self, typed: &str) -> Vec<(Assign, String, usize)> {
        let mut all: BTreeMap<Person, usize> = BTreeMap::new();
        for p in self.list.iter().flatten().filter(|i| !i.yours).filter_map(|i| i.who.clone()) {
            *all.entry(p).or_default() += 1;
        }
        let yours = self.list.iter().flatten().filter(|i| i.yours).count();
        let mut out = vec![(Assign::You, "You".to_string(), yours), (Assign::Nobody, "Nobody".into(), 0)];
        out.extend(all.into_iter().map(|(p, n)| (Assign::To(p.clone()), p.name, n)));
        let t = typed.trim().to_lowercase();
        out.retain(|(_, n, _)| n.to_lowercase().split_whitespace().any(|w| w.starts_with(&t)) || n.to_lowercase().starts_with(&t));
        // Someone with nothing open can still be given it, by their address.
        if out.is_empty() && t.contains('@') && !t.contains(char::is_whitespace) {
            out.push((Assign::To(Person { name: typed.trim().into(), unique: typed.trim().into() }), typed.trim().into(), 0));
        }
        out
    }

    pub fn rows(&self) -> Vec<ListRow> {
        let q = Query::read(&self.query, &self.project);
        let on_board = |i: &&Item| self.board.as_ref().is_none_or(|b| b.has(i)) && q.lets_in(i);
        let open: Vec<&Item> = self.list.iter().flatten().filter(on_board).collect();
        let mut rows = Vec::new();
        let group = |rows: &mut Vec<ListRow>, name: &str, key: Option<String>, open: bool, items: Vec<&Item>| {
            if items.is_empty() {
                return;
            }
            let open = key.as_ref().and_then(|k| self.turned.get(k)).copied().unwrap_or(open);
            rows.push(ListRow::Heading { name: name.into(), count: items.len(), key, open });
            if open {
                rows.extend(items.into_iter().map(|i| ListRow::Item(Box::new(i.clone()))));
            }
        };
        if !q.words.is_empty() {
            let (named, _): (Vec<&Item>, Vec<&Item>) = open.iter().partition(|i| q.in_title(i));
            let found = self.found.iter().filter(|(text, closed, _)| *text == q.text() && *closed == self.closed).flat_map(|f| &f.2).filter(on_board);
            let (over, said): (Vec<&Item>, Vec<&Item>) = found.filter(|i| !named.iter().any(|n| n.id == i.id)).partition(|i| i.status.category >= Category::Closed);
            // The list may not have everything, so what was found can match by name too.
            let (more, said): (Vec<&Item>, Vec<&Item>) = said.into_iter().partition(|i| q.in_title(i));
            group(&mut rows, "In the title", None, true, named.into_iter().chain(more).collect());
            group(&mut rows, "In what it says", None, true, said);
            group(&mut rows, "Over", None, true, over);
            return rows;
        }
        let order = |all: &mut Vec<&Item>| all.sort_by_key(|i| (i.status.category, std::cmp::Reverse(i.changed)));
        let (mut yours, rest): (Vec<&Item>, Vec<&Item>) = open.into_iter().partition(|i| i.yours);
        let (mut free, mut others): (Vec<&Item>, Vec<&Item>) = rest.into_iter().partition(|i| i.who.is_none());
        order(&mut yours);
        order(&mut others);
        free.sort_by(|a, b| a.rank.total_cmp(&b.rank).then(b.changed.cmp(&a.changed)));
        group(&mut rows, "Yours", None, true, yours);
        let few = free.len() <= MANY || self.board.is_some() || !q.narrow.is_empty();
        let mut on_boards = items::boards(free.iter().copied(), |i| &i.board);
        // Boards with work going on first, and the main one last, as it's where everything else ends up.
        let doing = |b: &String| self.list.iter().flatten().filter(|i| i.board == *b && i.status.category == Category::Doing).count();
        on_boards.sort_by_key(|(b, _)| (!b.contains('\\'), std::cmp::Reverse(doing(b))));
        for (b, _) in on_boards {
            let on: Vec<&Item> = free.iter().filter(|i| i.board == b).copied().collect();
            let name = if self.board.is_some() { "Nobody on them".into() } else { format!("{}, nobody on them", self.board_name(&b)) };
            group(&mut rows, &name, Some(format!("free {b}")), few, on);
        }
        group(&mut rows, "Other people", Some("others".into()), true, others);
        rows
    }
}

impl App {
    pub(super) fn show_items(&mut self) {
        if self.prs.remote.is_none() {
            return self.say("Tickets need a repository whose origin is in Azure DevOps.");
        }
        self.leave_prs();
        (self.pipes.on, self.aws.on) = (false, false);
        (self.items.on, self.items.follow, self.focus) = (true, true, Focus::Main);
        if self.items.asked.is_none_or(|t| t.elapsed() > Duration::from_secs(30)) {
            self.refresh_items();
        }
        self.settle_item();
    }

    /// Opens the page of the ticket whose number this is.
    pub fn show_item(&mut self, id: u64) {
        self.show_items();
        if self.items.on {
            // Whatever is hiding it goes.
            let shown = |a: &App| a.items.rows().iter().any(|r| matches!(r, ListRow::Item(i) if i.id == id));
            if !shown(self) {
                (self.items.query, self.items.board) = (String::new(), None);
                self.items.turned.clear();
            }
            self.select_item(id);
        }
    }

    pub(super) fn refresh_items(&mut self) {
        if self.items.jobs.is_none() && self.diffs.is_some() {
            self.items.jobs = self.prs.remote.clone().map(|r| spawn_items(r, self.tx.clone()));
        }
        self.items.asked = Some(Instant::now());
        self.ask_items(ItemJob::List);
    }

    /// Fetches them if they haven't been lately, for other places that mention tickets.
    pub(super) fn want_items(&mut self) {
        if self.prs.remote.is_some() && self.items.asked.is_none_or(|t| t.elapsed() > REFRESH) {
            self.refresh_items();
        }
    }

    pub(super) fn forget_items(&mut self) {
        self.items = Items { board: self.items.board.take(), ..Items::default() };
    }

    fn ask_items(&self, job: ItemJob) {
        if let Some(j) = &self.items.jobs {
            let _ = j.send(job);
        }
    }

    pub(super) fn tick_items(&mut self) {
        if self.items.on && self.focused && self.items.asked.is_some_and(|t| t.elapsed() > REFRESH) {
            self.refresh_items();
            self.fetch_item();
        }
    }

    fn fetch_item(&self) {
        if let Some(id) = self.items.selected {
            self.ask_items(ItemJob::Details(id, self.items.list.clone().unwrap_or_default()));
        }
    }

    pub fn select_item(&mut self, id: u64) {
        let new = self.items.selected != Some(id);
        (self.items.selected, self.items.follow) = (Some(id), true);
        if new {
            self.items.scroll = 0;
        }
        self.fetch_item();
    }

    /// Makes sure the one that's selected is one you can see.
    pub(super) fn settle_item(&mut self) {
        let rows = self.items.rows();
        let mut ids = rows.iter().filter_map(|r| if let ListRow::Item(i) = r { Some(i.id) } else { None });
        let first = ids.next();
        if self.items.selected.is_none_or(|s| Some(s) != first && !ids.any(|i| i == s)) {
            match first {
                Some(id) => self.select_item(id),
                None => self.items.selected = None,
            }
        }
    }

    fn step_item(&mut self, by: isize) {
        let rows = self.items.rows();
        let ids: Vec<u64> = rows.iter().filter_map(|r| if let ListRow::Item(i) = r { Some(i.id) } else { None }).collect();
        let at = ids.iter().position(|i| Some(*i) == self.items.selected).unwrap_or(0);
        if let Some(id) = ids.get(at.saturating_add_signed(by).min(ids.len().saturating_sub(1))) {
            self.select_item(*id);
        }
    }

    pub(super) fn item_news(&mut self, news: ItemNews) {
        match news {
            ItemNews::List(Ok(list), project, you) => {
                (self.items.problem, self.items.project, self.items.you) = (None, project, you);
                self.items.list = Some(list);
                if let Some(Dialog::New(n)) = &mut self.dialog {
                    n.look_up(self.items.list.as_deref().unwrap_or_default());
                }
                self.renew_next();
                if self.items.on {
                    let had = self.items.selected.filter(|id| self.items.details.contains_key(id));
                    self.settle_item();
                    if had.is_none() {
                        self.fetch_item();
                    }
                }
            }
            ItemNews::List(Err(e), ..) => {
                if self.items.list.is_some() && self.items.on {
                    self.say(format!("Couldn't refresh tickets: {e}"));
                }
                self.items.problem = Some(e);
            }
            ItemNews::Details(id, Ok(d)) => {
                self.items.problems.remove(&id);
                self.note_item(d.item.clone());
                self.items.details.insert(id, *d);
            }
            ItemNews::Details(id, Err(e)) => drop(self.items.problems.insert(id, e)),
            ItemNews::Found(text, closed, found) => {
                let now = Query::read(&self.items.query, &self.items.project).text();
                if now != text || closed != self.items.closed {
                    return;
                }
                self.items.searching = false;
                match found {
                    Ok(list) => {
                        self.items.found = Some((text, closed, list));
                        if self.items.on {
                            self.settle_item();
                        }
                    }
                    Err(e) => self.say(format!("Couldn't search what tickets say: {e}")),
                }
            }
            ItemNews::Changed(id, change, result) => self.item_changed(id, change, result),
        }
    }

    /// Puts what a ticket is like now into the list.
    fn note_item(&mut self, now: Item) {
        let found = self.items.found.iter_mut().flat_map(|f| &mut f.2);
        found.filter(|i| i.id == now.id).for_each(|i| *i = now.clone());
        let Some(list) = &mut self.items.list else { return };
        let at = list.iter().position(|i| i.id == now.id);
        match at {
            Some(at) if now.status.category >= Category::Closed => drop(list.remove(at)),
            Some(at) => {
                // Only the list knows its place, and for sure whether it's yours.
                let same = now.who == list[at].who;
                let (rank, yours) = (list[at].rank, if same { list[at].yours } else { now.yours });
                list[at] = Item { rank: if now.rank == f64::MAX { rank } else { now.rank }, yours, ..now };
            }
            None if now.status.category < Category::Closed => list.push(now),
            None => {}
        }
    }

    fn item_changed(&mut self, id: u64, change: Change, result: Result<Outcome, String>) {
        match result {
            Err(e) => {
                if let Some(Dialog::Item(d)) = &mut self.dialog {
                    (d.sending, d.problem) = (false, Some(e));
                } else {
                    self.items.after = None;
                    self.say(format!("{id} wasn't changed: {e}"));
                }
            }
            Ok(Outcome::Moved(now, by)) => {
                let item = (*now).clone();
                self.note_item(*now);
                self.dialog = Some(Dialog::Item(ItemDialog { item, edit: Edit::Moved { by, change }, sending: false, problem: None }));
            }
            Ok(Outcome::Done(now)) => {
                let said = self.what_changed(&now, &change);
                let item = (*now).clone();
                self.note_item(*now);
                if let Some(d) = self.items.details.get_mut(&id) {
                    (d.item, d.changed_by) = (item, "you".into());
                }
                self.dialog = None;
                self.say(said);
                match self.items.after.take() {
                    Some(After::Start(n, command)) => {
                        self.items.on = false;
                        self.start_session(*n, command);
                    }
                    Some(After::Next(ticket)) => self.next_for(&ticket),
                    None if self.items.on => {
                        self.settle_item();
                        self.fetch_item();
                    }
                    None => {}
                }
            }
        }
    }

    fn what_changed(&self, i: &Item, c: &Change) -> String {
        let mut parts = vec![];
        match &c.who {
            Some(Assign::You) => parts.push("yours".to_string()),
            Some(Assign::Nobody) => parts.push("with nobody".into()),
            Some(Assign::To(p)) => parts.push(format!("with {}", p.name)),
            None => {}
        }
        if c.status.is_some() {
            parts.push(i.status.name.clone());
        }
        if c.board.is_some() {
            parts.push(format!("on {}", self.items.board_name(&i.board)));
        }
        let said = c.comment.as_ref().is_some_and(|t| !t.trim().is_empty());
        match (parts.is_empty(), said) {
            (true, _) => format!("Your comment is on {}.", i.id),
            (_, true) => format!("{} is {}, with your comment.", i.id, parts.join(", ")),
            _ => format!("{} is {}.", i.id, parts.join(", ")),
        }
    }

    /// Sends a change, for the dialog that's open to wait on.
    fn send_change(&mut self, item: Item, change: Change, anyway: bool) {
        let Some(r) = self.prs.remote.clone() else { return };
        if let Some(Dialog::Item(d)) = &mut self.dialog {
            (d.sending, d.problem) = (true, None);
        }
        // Tests have nothing to send it with.
        if self.diffs.is_none() {
            return;
        }
        let (tx, project, you) = (self.tx.clone(), self.items.project.clone(), self.items.you.clone());
        std::thread::spawn(move || {
            let done = items::change(&r, &project, &item, &change, &you, anyway).map_err(|e| format!("{e:#}"));
            let _ = tx.send(Msg::Items(ItemNews::Changed(item.id, change, done)));
        });
    }

    fn edit_item(&mut self, item: Item, edit: Edit) {
        self.items.after = None;
        self.dialog = Some(Dialog::Item(ItemDialog { item, edit, sending: false, problem: None }));
    }

    /// The statuses a ticket can have.
    pub fn statuses(&self, i: &Item) -> Vec<items::Status> {
        let known = self.items.project.statuses.get(&i.kind).cloned().unwrap_or_default();
        if !known.is_empty() {
            return known;
        }
        // Without the project's own, the ones other tickets of this type have.
        let mut all = vec![];
        for s in self.items.list.iter().flatten().filter(|o| o.kind == i.kind).map(|o| &o.status) {
            if !all.contains(s) {
                all.push(s.clone());
            }
        }
        all.sort_by_key(|s| s.category);
        all
    }

    /// Asks for a new status, starting on `want` if there's one like that.
    pub(super) fn edit_status(&mut self, item: Item, want: Option<Category>) {
        let all = self.statuses(&item);
        let at = want.and_then(|w| all.iter().position(|s| s.category == w)).or_else(|| all.iter().position(|s| s.name == item.status.name)).unwrap_or(0);
        self.edit_item(item, Edit::Status { at, comment: String::new(), typing: false });
    }

    /// What marks a ticket as being worked on by you, leaving out anything that's so already.
    pub(super) fn claim(&self, i: &Item) -> Change {
        let board = set::get().text(Id::StartBoard);
        let place = self.items.board_names().into_iter().find(|b| is_board(b, &board));
        Change {
            who: (!i.yours).then_some(Assign::You),
            status: self.items.project.first(&i.kind, Category::Doing).filter(|_| i.status.category != Category::Doing),
            board: place.filter(|b| !board.is_empty() && *b != i.board),
            comment: None,
        }
    }

    fn start_work(&mut self, item: Item) {
        let ticket = item.id.to_string();
        let change = self.claim(&item);
        let next = self.next_step(&ticket);
        let (after, command, place) = match next.act {
            Act::Start(kind) if next.unset.is_none() => {
                let mut n = NewSession::new(&self.worktrees);
                (n.kind, n.ticket, n.description, n.places, n.place) = (kind, ticket, item.title.clone(), next.places, next.place);
                let place = match &n.places[n.place] {
                    Place::Existing(p) => self.short(p),
                    Place::NewWorktree => "a new worktree".into(),
                    Place::Main => "the main folder".into(),
                };
                (Some(After::Start(Box::new(n), Some(next.command.clone()))), next.command, place)
            }
            Act::Start(_) => (None, String::new(), String::new()),
            // It's under way, so what comes next isn't always a new session.
            _ => (Some(After::Next(ticket)), String::new(), String::new()),
        };
        let (claim, session) = (change != Change::default(), after.is_some());
        self.edit_item(item, Edit::Start { claim, session, at: usize::from(!claim), change, command, place });
        self.items.after = after;
    }

    /// The next step for a ticket, with its session on show behind it.
    fn next_for(&mut self, ticket: &str) {
        self.items.on = false;
        self.show_ticket(ticket.into());
        self.show_next();
    }

    pub(super) fn items_key(&mut self, k: KeyEvent) {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        if self.items.typing {
            match k.code {
                KeyCode::Enter => self.items.typing = false,
                KeyCode::Esc => {
                    (self.items.typing, self.items.closed) = (false, false);
                    self.items.query.clear();
                    self.items_typed();
                }
                KeyCode::Up => self.step_item(-1),
                KeyCode::Down => self.step_item(1),
                KeyCode::Tab => {
                    self.items.closed = !self.items.closed;
                    self.items_typed();
                }
                KeyCode::Backspace => {
                    self.items.query.pop();
                    self.items_typed();
                }
                KeyCode::Char('u') if ctrl => {
                    self.items.query.clear();
                    self.items_typed();
                }
                KeyCode::Char(c) if !ctrl => {
                    self.items.query.push(c);
                    self.items_typed();
                }
                _ => {}
            }
            return;
        }
        let page = self.areas.main.height.max(2) as usize - 1;
        match k.code {
            KeyCode::Up | KeyCode::Char('k' | '[') => return self.step_item(-1),
            KeyCode::Down | KeyCode::Char('j' | ']') => return self.step_item(1),
            KeyCode::PageUp => return self.items.scroll = self.items.scroll.saturating_sub(page),
            KeyCode::PageDown | KeyCode::Char(' ') => return self.items.scroll += page,
            KeyCode::Char('/') => return self.items.typing = true,
            KeyCode::Char('B') => return self.dialog = Some(Dialog::Board(BoardPick { typed: String::new(), at: 0 })),
            KeyCode::Char('x') => return self.turn_all_items(),
            KeyCode::Char('R') => {
                self.refresh_items();
                self.fetch_item();
                return self.say("Refreshing");
            }
            KeyCode::Esc if !self.items.query.is_empty() => {
                self.items.query.clear();
                self.items.closed = false;
                return self.items_typed();
            }
            KeyCode::Esc => return self.items.on = false,
            _ => {}
        }
        let Some(i) = self.items.current().cloned() else { return };
        match k.code {
            KeyCode::Char('s') => self.start_work(i),
            KeyCode::Char('t') => self.edit_status(i, None),
            KeyCode::Char('a') => self.edit_item(i, Edit::Who { typed: String::new(), at: 0 }),
            KeyCode::Char('b') => self.edit_item(i, Edit::Move { typed: String::new(), at: 0 }),
            KeyCode::Char('c') => self.edit_item(i, Edit::Comment(String::new())),
            KeyCode::Char('w') => {
                if let Some(r) = &self.prs.remote {
                    alerts::open_web(&r.work_item_address(i.id));
                }
            }
            KeyCode::Char('i') if self.ticket_sessions(&i.id.to_string()).is_empty() => self.say("It has no sessions here yet. s starts one."),
            KeyCode::Char('i') => {
                self.items.on = false;
                self.show_ticket(i.id.to_string());
            }
            KeyCode::Char('N') => self.next_for_item(i),
            KeyCode::Enter => match self.ticket_sessions(&i.id.to_string()).first().map(|s| s.id.clone()) {
                Some(id) => self.select(id, true),
                None => self.start_work(i),
            },
            _ => {}
        }
    }

    fn next_for_item(&mut self, i: Item) {
        let ticket = i.id.to_string();
        // The same as starting work, if there's nothing here yet.
        if self.ticket_sessions(&ticket).is_empty() && !matches!(self.stage(&ticket), Some(Stage::SignOff | Stage::Pr(_) | Stage::Merged)) {
            return self.start_work(i);
        }
        self.next_for(&ticket);
    }

    /// Opens every group, or closes the ones that can be if they're all open.
    fn turn_all_items(&mut self) {
        let keys: Vec<(String, bool)> = self.items.rows().into_iter().filter_map(|r| if let ListRow::Heading { key: Some(k), open, .. } = r { Some((k, open)) } else { None }).collect();
        let to = keys.iter().any(|(_, open)| !open);
        self.items.turned.extend(keys.into_iter().map(|(k, _)| (k, to)));
        self.settle_item();
        self.items.follow = true;
    }

    fn items_typed(&mut self) {
        let text = Query::read(&self.items.query, &self.items.project).text();
        let known = self.items.found.as_ref().is_some_and(|(t, c, _)| *t == text && *c == self.items.closed);
        self.items.searching = !known && text.chars().count() >= SEARCH_FROM && self.items.jobs.is_some();
        if self.items.searching {
            self.ask_items(ItemJob::Search(text, self.items.closed));
        }
        self.settle_item();
    }

    pub(super) fn items_paste(&mut self, text: &str) {
        if self.items.typing {
            self.items.query.extend(text.chars().filter(|c| !c.is_control()));
            self.items_typed();
        }
    }

    pub(super) fn board_key(&mut self, k: KeyEvent) {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let Some(Dialog::Board(p)) = &mut self.dialog else { return };
        let all = self.items.boards(&p.typed);
        match k.code {
            KeyCode::Up => p.at = p.at.saturating_sub(1),
            KeyCode::Down => p.at = (p.at + 1).min(all.len().saturating_sub(1)),
            KeyCode::Backspace => (_, p.at) = (p.typed.pop(), 0),
            KeyCode::Char(c) if !ctrl => {
                p.typed.push(c);
                p.at = 0;
            }
            KeyCode::Enter => {
                if let Some((b, ..)) = all.into_iter().nth(p.at) {
                    self.dialog = None;
                    self.items.board = b;
                    self.items.list_scroll = 0;
                    self.save_boards();
                    self.settle_item();
                }
            }
            _ => {}
        }
    }

    /// Keys in a dialog about one ticket.
    pub(super) fn item_key(&mut self, k: KeyEvent) {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let esc = k.code == KeyCode::Esc || (ctrl && k.code == KeyCode::Char('c'));
        let Some(Dialog::Item(d)) = &mut self.dialog else { return };
        // It's on its way, so there's no taking it back.
        if d.sending {
            return;
        }
        let item = d.item.clone();
        let typed = |t: &mut String| match k.code {
            KeyCode::Backspace => t.pop().is_some(),
            KeyCode::Char('u') if ctrl => {
                t.clear();
                true
            }
            KeyCode::Char(c) if !ctrl => {
                t.push(c);
                true
            }
            _ => false,
        };
        let mut change = Change::default();
        match &mut d.edit {
            Edit::Status { comment, typing, .. } if *typing => {
                match k.code {
                    KeyCode::Enter | KeyCode::Tab => *typing = false,
                    KeyCode::Esc => (*typing, *comment) = (false, String::new()),
                    _ => drop(typed(comment)),
                }
                return;
            }
            _ if esc => {
                self.dialog = None;
                self.items.after = None;
                return;
            }
            Edit::Status { at, comment, typing } => {
                let (at, comment) = match k.code {
                    KeyCode::Tab => return *typing = true,
                    KeyCode::Up | KeyCode::Char('k') => return *at = at.saturating_sub(1),
                    KeyCode::Down | KeyCode::Char('j') => {
                        *at += 1;
                        let (at, most) = (*at, self.statuses(&item).len().saturating_sub(1));
                        if let Some(Dialog::Item(ItemDialog { edit: Edit::Status { at: a, .. }, .. })) = &mut self.dialog {
                            *a = at.min(most);
                        }
                        return;
                    }
                    KeyCode::Enter => (*at, comment.clone()),
                    _ => return,
                };
                let to = self.statuses(&item).get(at).map(|s| s.name.clone()).filter(|s| *s != item.status.name);
                (change.status, change.comment) = (to, Some(comment).filter(|c| !c.trim().is_empty()));
            }
            Edit::Who { typed: t, at } => {
                let all = self.items.people(t);
                match k.code {
                    KeyCode::Up => return *at = at.saturating_sub(1),
                    KeyCode::Down => return *at = (*at + 1).min(all.len().saturating_sub(1)),
                    KeyCode::Enter => {
                        let Some((who, ..)) = all.into_iter().nth(*at) else { return };
                        let same = match &who {
                            Assign::You => item.yours,
                            Assign::Nobody => item.who.is_none(),
                            Assign::To(p) => item.who.as_ref() == Some(p),
                        };
                        change.who = (!same).then_some(who);
                    }
                    _ => {
                        if typed(t) {
                            *at = 0;
                        }
                        return;
                    }
                }
            }
            Edit::Move { typed: t, at } => {
                let all = self.items.places(t);
                match k.code {
                    KeyCode::Up => return *at = at.saturating_sub(1),
                    KeyCode::Down => return *at = (*at + 1).min(all.len().saturating_sub(1)),
                    KeyCode::Enter => {
                        let Some((path, _)) = all.into_iter().nth(*at) else { return };
                        change.board = Some(path).filter(|p| *p != item.board);
                    }
                    _ => {
                        if typed(t) {
                            *at = 0;
                        }
                        return;
                    }
                }
            }
            Edit::Comment(t) => match k.code {
                KeyCode::Enter if !t.trim().is_empty() => change.comment = Some(t.clone()),
                _ => {
                    typed(t);
                    return;
                }
            },
            Edit::Start { claim, session, at, change: c, .. } => match k.code {
                KeyCode::Up | KeyCode::Char('k') => return *at = 0,
                KeyCode::Down | KeyCode::Char('j') => return *at = 1,
                KeyCode::Char(' ') if *at == 0 => return *claim = !*claim && *c != Change::default(),
                KeyCode::Char(' ') => return *session = !*session && self.items.after.is_some(),
                KeyCode::Enter => {
                    if *claim {
                        change = c.clone();
                    }
                    if !*session {
                        self.items.after = None;
                    }
                }
                _ => return,
            },
            Edit::Moved { change, .. } => {
                let change = change.clone();
                match k.code {
                    KeyCode::Char('y') => self.send_change(item, change, true),
                    KeyCode::Enter | KeyCode::Char('n') => {
                        self.dialog = None;
                        self.items.after = None;
                        self.fetch_item();
                    }
                    _ => {}
                }
                return;
            }
        }
        if change != Change::default() {
            return self.send_change(item, change, false);
        }
        // Nothing to tell Azure DevOps, but there may be a session to start.
        self.dialog = None;
        match self.items.after.take() {
            Some(After::Start(n, command)) => {
                self.items.on = false;
                self.start_session(*n, command);
            }
            Some(After::Next(ticket)) => self.next_for(&ticket),
            None => {}
        }
    }

    /// Starts a session, marking its ticket as yours first if you asked for that.
    pub(super) fn start_new(&mut self, n: NewSession) {
        let claim = n.item.clone().filter(|_| n.claim).map(|i| (self.claim(&i), i));
        match claim {
            Some((change, item)) if change != Change::default() => {
                self.edit_item(item.clone(), Edit::Start { claim: true, session: true, at: 0, change: change.clone(), command: String::new(), place: String::new() });
                self.items.after = Some(After::Start(Box::new(n), None));
                self.send_change(item, change, false);
            }
            _ => self.start_session(n, None),
        }
    }

    pub(super) fn items_mouse(&mut self, m: MouseEvent) {
        let at = (m.column, m.row).into();
        let wheel: isize = match m.kind {
            MouseEventKind::ScrollUp => -3,
            MouseEventKind::ScrollDown => 3,
            _ => 0,
        };
        let click = m.kind == MouseEventKind::Down(MouseButton::Left);
        let Areas { sessions, main, .. } = self.areas;
        if sessions.contains(at) {
            self.items.list_scroll = self.items.list_scroll.saturating_add_signed(wheel);
            if !click {
                return;
            }
            self.items.typing = false;
            match self.items.drawn.get((m.row - sessions.y) as usize).cloned().flatten() {
                Some(ListRow::Item(i)) => self.select_item(i.id),
                Some(ListRow::Heading { key: Some(k), open, .. }) => {
                    self.items.turned.insert(k, !open);
                    self.settle_item();
                }
                _ => {}
            }
        } else if main.contains(at) {
            self.items.scroll = self.items.scroll.saturating_add_signed(wheel);
            if click {
                let (x, y) = (m.column - main.x, m.row - main.y);
                let to = self.items.links.iter().find(|(row, cols, _)| *row == y && cols.contains(&x)).map(|l| l.2.clone());
                match to {
                    Some(t) if t.starts_with("pr:") => {
                        let id = t[3..].parse().ok();
                        if self.prs.list.iter().flatten().any(|p| Some(p.id) == id) {
                            self.items.on = false;
                            self.show_prs();
                            self.select_pr(id);
                        } else if let (Some(r), Some(id)) = (&self.prs.remote, id) {
                            alerts::open_web(&r.address(id));
                        }
                    }
                    Some(t) if t.starts_with("item:") => {
                        if let Ok(id) = t[5..].parse() {
                            self.show_item(id);
                        }
                    }
                    Some(t) if paths::is_web(&t) => alerts::open_web(&t),
                    _ => {}
                }
            }
        }
    }

    /// The board you last picked in each repository.
    fn save_boards(&self) {
        let Some(f) = Self::layout_file().filter(|_| self.diffs.is_some()).map(|f| f.with_file_name("boards.json")) else { return };
        let mut all = std::fs::read(&f).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()).filter(|v| v.is_object()).unwrap_or(serde_json::json!({}));
        all[self.root.to_string_lossy().as_ref()] = match &self.items.board {
            None => serde_json::Value::Null,
            Some(Board::Iteration(b)) => serde_json::json!({"board": b}),
            Some(Board::Area(a)) => serde_json::json!({"area": a}),
        };
        let _ = f.parent().map(std::fs::create_dir_all);
        let _ = std::fs::write(f, all.to_string());
    }

    pub fn load_boards(&mut self) {
        let saved = Self::layout_file().and_then(|f| std::fs::read(f.with_file_name("boards.json")).ok());
        let all = saved.and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()).unwrap_or_default();
        let v = &all[self.root.to_string_lossy().as_ref()];
        let text = |k: &str| v[k].as_str().map(String::from);
        self.items.board = text("board").map(Board::Iteration).or(text("area").map(Board::Area));
    }
}

fn spawn_items(r: Remote, tx: Sender<Msg>) -> Sender<ItemJob> {
    let (ask, rx) = channel::<ItemJob>();
    std::thread::spawn(move || {
        let said = |e: anyhow::Error| format!("{e:#}");
        let (mut project, mut you, mut rank) = (None::<Project>, String::new(), 0);
        while let Ok(job) = rx.recv() {
            // Going quickly down the list, or typing, only needs the last one.
            let (mut list, mut open, mut search) = (false, None, None);
            for job in std::iter::once(job).chain(rx.try_iter()) {
                match job {
                    ItemJob::List => list = true,
                    ItemJob::Details(id, known) => open = Some((id, known)),
                    ItemJob::Search(text, closed) => search = Some((text, closed)),
                }
            }
            // Its statuses and boards hardly ever change.
            if project.as_ref().is_none_or(|p| p.statuses.is_empty()) {
                project = Some(items::project(&r));
            }
            let p = project.clone().unwrap_or_default();
            if you.is_empty() {
                you = crate::prs::az(&["account", "show"]).map(|a| crate::prs::text(&a["user"]["name"])).unwrap_or_default();
            }
            if list {
                let all = items::open(&r, &p, &mut rank).map_err(said);
                // Better than a guess, as this is what Azure DevOps goes by.
                if let Some(w) = all.iter().flatten().find(|i| i.yours).and_then(|i| i.who.as_ref()) {
                    you = w.unique.clone();
                }
                if tx.send(Msg::Items(ItemNews::List(all, p.clone(), you.clone()))).is_err() {
                    return;
                }
            }
            std::thread::scope(|s| {
                if let Some((text, closed)) = &search {
                    s.spawn(|| tx.send(Msg::Items(ItemNews::Found(text.clone(), *closed, items::search(&r, &p, text, *closed, &you).map_err(said)))));
                }
                if let Some((id, known)) = &open {
                    let found = items::details(&r, &p, *id, &you, known).map(Box::new).map_err(said);
                    let _ = tx.send(Msg::Items(ItemNews::Details(*id, found)));
                }
            });
        }
    });
    ask
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::items::Status;

    fn item(id: u64, title: &str, status: &str, who: Option<&str>, board: &str) -> Item {
        let category = match status {
            "New" => Category::ToDo,
            "Active" => Category::Doing,
            "Resolved" => Category::Resolved,
            _ => Category::Closed,
        };
        let who = who.map(|n| Person { name: n.into(), unique: format!("{}@x.test", n.to_lowercase()) });
        Item { id, title: title.into(), kind: if title.contains("wrong") { "Bug" } else { "User Story" }.into(), status: Status { name: status.into(), category }, yours: who.as_ref().is_some_and(|w| w.name == "Ed"), who, board: format!("P\\{board}"), area: "P".into(), changed: id as i64, rank: id as f64 }
    }

    fn items() -> Items {
        let list = vec![item(214, "Gift cards", "Active", Some("Ed"), "Now"), item(198, "Stock alerts", "Resolved", Some("Ed"), "Now"), item(226, "Loyalty points", "Active", Some("Priya"), "Now"), item(219, "Refund emails", "New", None, "Next"), item(240, "Total wrong", "New", None, "Next"), item(221, "Export", "New", None, "Later")];
        Items { list: Some(list), ..Items::default() }
    }

    fn show(i: &Items) -> Vec<String> {
        i.rows().iter().map(|r| match r {
            ListRow::Heading { name, count, open, .. } => format!("{} {name} {count}", if *open { "-" } else { "+" }),
            ListRow::Item(i) => i.id.to_string(),
        }).collect()
    }

    #[test]
    fn yours_come_first_then_what_nobody_has() {
        let mut i = items();
        assert_eq!(show(&i), ["- Yours 2", "214", "198", "- Next, nobody on them 2", "219", "240", "- Later, nobody on them 1", "221", "- Other people 1", "226"]);
        i.turned.insert("free P\\Next".into(), false);
        assert_eq!(show(&i)[3..5], ["+ Next, nobody on them 2", "- Later, nobody on them 1"]);
        // A long backlog starts closed up, but not once you've asked for it.
        i.turned.clear();
        i.list.as_mut().unwrap().extend((300..320).map(|n| item(n, "More", "New", None, "Later")));
        assert!(show(&i).contains(&"+ Later, nobody on them 21".to_string()));
        i.board = Some(Board::Iteration("P\\Later".into()));
        assert_eq!(show(&i)[..2], ["- Nobody on them 21", "221"]);
    }

    #[test]
    fn filters_by_board() {
        let mut i = items();
        let names: Vec<(String, usize)> = i.boards("").into_iter().map(|(_, n, c)| (n, c)).collect();
        assert_eq!(names, [("All".to_string(), 6), ("Now".into(), 3), ("Next".into(), 2), ("Later".into(), 1)]);
        i.board = i.boards("nex")[0].0.clone();
        assert_eq!((show(&i), i.showing().as_str()), (vec!["- Nobody on them 2".to_string(), "219".into(), "240".into()], "Next"));
        // Teams with areas of their own get those too, with what's under them.
        i.list.as_mut().unwrap()[0].area = "P\\Web".into();
        i.list.as_mut().unwrap()[2].area = "P\\Web\\Basket".into();
        let web = i.boards("web").remove(0);
        assert_eq!((web.0.clone(), web.2), (Some(Board::Area("P\\Web".into())), 2));
        i.board = web.0;
        assert_eq!(show(&i), ["- Yours 1", "214", "- Other people 1", "226"]);
    }

    #[test]
    fn searches_by_word_and_narrows() {
        let mut i = items();
        let mut find = |q: &str| {
            i.query = q.into();
            show(&i).into_iter().filter(|r| r.parse::<u64>().is_ok()).collect::<Vec<_>>().join(" ")
        };
        assert_eq!(find("refund"), "219");
        assert_eq!(find("21"), "214 219");
        assert_eq!(find("mine resolved"), "198");
        assert_eq!(find("nobody bug"), "240");
        assert_eq!(find("@pri"), "226");
        assert_eq!(find("#next"), "219 240");
        assert_eq!(find("nobody #later exp"), "221");
        // What Azure DevOps found in the words of others comes after.
        i.query = "refund".into();
        i.found = Some(("refund".into(), false, vec![item(214, "Gift cards", "Active", Some("Ed"), "Now"), item(219, "Refund emails", "New", None, "Next"), item(100, "Old refund", "Closed", None, "Now")]));
        assert_eq!(show(&i), ["- In the title 1", "219", "- In what it says 1", "214", "- Over 1", "100"]);
        i.closed = true;
        assert_eq!(show(&i), ["- In the title 1", "219"]);
    }

    #[test]
    fn people_can_be_given_a_ticket() {
        let i = items();
        let names = |t: &str| i.people(t).into_iter().map(|p| p.1).collect::<Vec<_>>();
        assert_eq!(names(""), ["You", "Nobody", "Priya"]);
        assert_eq!(names("pr"), ["Priya"]);
        assert_eq!(names("tom"), Vec::<String>::new());
        assert_eq!(i.people("tom@x.test")[0].0, Assign::To(Person { name: "tom@x.test".into(), unique: "tom@x.test".into() }));
    }
}
