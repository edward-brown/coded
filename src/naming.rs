//! Names sessions "[ticket] - [short description] - [type]" from the command they ran.
//!
//! Only what coded shows changes. The session keeps its own name in Claude Code and Rider.
use crate::repo::Worktree;
use crate::settings::{self, Id, Type};
use std::collections::HashMap;

/// A session's type. The first three are the stages a ticket goes through.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Research,
    Plan,
    Implement,
    /// One you've added, counted from 0.
    Extra(u8),
}

impl Kind {
    fn at(i: usize) -> Kind {
        match i {
            0 => Kind::Research,
            1 => Kind::Plan,
            2 => Kind::Implement,
            _ => Kind::Extra((i - settings::STAGES) as u8),
        }
    }

    /// The ones with a command to run.
    pub fn all() -> Vec<Kind> {
        let s = settings::get();
        s.types().iter().enumerate().filter(|(_, t)| !t.commands.is_empty()).map(|(i, _)| Self::at(i)).collect()
    }

    /// `None` if it has been taken away since.
    fn look_up<T>(self, get: impl FnOnce(&Type) -> T) -> Option<T> {
        let i = match self {
            Kind::Research => 0,
            Kind::Plan => 1,
            Kind::Implement => 2,
            Kind::Extra(i) => settings::STAGES + i as usize,
        };
        settings::get().types().get(i).map(get)
    }

    /// What a new session of this type runs, without the slash.
    pub fn command(self) -> Option<String> {
        self.look_up(|t| t.commands.first().cloned())?
    }

    pub fn label(self) -> String {
        self.look_up(|t| t.name.clone()).unwrap_or_default()
    }

    pub fn colour(self) -> Option<u32> {
        self.look_up(|t| settings::colour(&t.colour))?
    }

    pub fn from_command(name: &str) -> Option<Kind> {
        let name = name.trim().trim_start_matches('/');
        settings::get().types().iter().position(|t| t.commands.iter().any(|c| c == name)).map(Self::at)
    }
}

/// Ticket number to short description, from folders such as docs/work/214-gift-cards-at-checkout.
pub fn work_folders(worktrees: &[Worktree]) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let folder = settings::get().text(Id::Folder);
    for w in worktrees {
        for e in std::fs::read_dir(w.path.join(&folder)).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if let Some((ticket, rest)) = split(&name, true)
                && let Some(rest) = rest.strip_prefix('-').filter(|r| !r.is_empty())
            {
                map.entry(ticket).or_insert_with(|| words(rest));
            }
        }
    }
    map
}

/// The worktree a ticket already has: by folder name, by branch, or by a work folder only it holds.
pub fn worktree_for<'a>(ticket: &str, worktrees: &'a [Worktree]) -> Option<&'a Worktree> {
    let (root, rest) = worktrees.split_first()?;
    let has = |s: &str| leading_ticket(s).as_deref() == Some(ticket);
    let folder = settings::get().text(Id::Folder);
    let holds = |w: &Worktree| {
        let entries = std::fs::read_dir(w.path.join(&folder)).into_iter().flatten().flatten();
        entries.into_iter().any(|e| has(&e.file_name().to_string_lossy()))
    };
    let folder = rest.iter().find(|w| w.path.file_name().is_some_and(|n| has(&n.to_string_lossy())));
    let branch = || rest.iter().find(|w| w.branch.rsplit('/').next().is_some_and(has));
    let work = || if holds(root) { None } else { rest.iter().find(|w| holds(w)) };
    folder.or_else(branch).or_else(work)
}

pub struct Clues<'a> {
    pub kind: Option<Kind>,
    /// What was typed after the skill's name.
    pub args: &'a str,
    pub branch: &'a str,
    pub worktree: &'a str,
    /// The session's own name.
    pub title: &'a str,
}

#[derive(Debug, Default, PartialEq)]
pub struct Name {
    pub title: String,
    /// Empty if it has none.
    pub ticket: String,
    /// What the ticket is about, as far as this session knows.
    pub about: String,
}

pub fn name(c: &Clues, folders: &HashMap<String, String>) -> Name {
    let ticket = first_ticket(c.args)
        .or_else(|| c.branch.rsplit('/').next().and_then(leading_ticket))
        .or_else(|| leading_ticket(c.worktree))
        // "sha-256 is slow" isn't about a ticket, so letters in a title have to be capitals.
        .or_else(|| split(c.title, false).map(|(t, _)| t));
    let ticket = ticket.as_deref();
    let from_folder = ticket.and_then(|t| folders.get(t)).cloned();
    let from_title = || {
        // A title that is just the command again says nothing.
        (!c.title.starts_with('/')).then(|| describe(c.title, ticket)).filter(|d| !d.is_empty())
    };
    let from_worktree = || {
        Some(words(split(c.worktree, true)?.1)).filter(|d| !d.is_empty())
    };
    let ticket_only = ticket.unwrap_or("").to_string();
    let Some(kind) = c.kind else {
        // Its own name is about the session, which may be only part of the ticket.
        let about = from_folder.or_else(from_worktree).filter(|_| ticket.is_some()).unwrap_or_default();
        return Name { title: c.title.into(), ticket: ticket_only, about };
    };
    let description = from_folder.or_else(from_title).or_else(from_worktree);
    let label = kind.label();
    let title = [ticket, description.as_deref(), Some(label.as_str()).filter(|l| !l.is_empty())].into_iter().flatten().collect::<Vec<_>>().join(" - ");
    Name { title, ticket: ticket_only, about: description.unwrap_or_default() }
}

fn is_number(s: &str) -> bool {
    (2..=7).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit())
}

/// Whether tickets can be numbers, and whether they can be like "ABC-123". Neither if they're turned off.
fn formats() -> (bool, bool) {
    let s = settings::get();
    if !s.on(Id::Track) {
        return (false, false);
    }
    let f = s.text(Id::Format);
    (f != settings::LETTERS, f != settings::NUMBER)
}

/// Words that often come before a number without being a project's letters.
const NOT_PROJECTS: [&str; 9] = ["WORKTREE", "PR", "PHASE", "STEP", "RELEASE", "VERSION", "SPRINT", "V", "WIP"];

/// How much of the start of `s` is a ticket such as "ABC-123".
fn lettered(s: &str, any_case: bool) -> Option<usize> {
    let (project, rest) = s.split_once('-')?;
    let ok = (1..=10).contains(&project.len())
        && project.starts_with(|c: char| c.is_ascii_alphabetic())
        && project.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || (any_case && c.is_ascii_lowercase()))
        && !NOT_PROJECTS.contains(&project.to_uppercase().as_str());
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    (ok && (1..=7).contains(&digits)).then_some(project.len() + 1 + digits)
}

/// The ticket at the start, and what follows it. Letters come back as capitals.
fn split(s: &str, any_case: bool) -> Option<(String, &str)> {
    let (numbers, letters) = formats();
    let s = s.trim_start_matches('#');
    let digits = s.bytes().take_while(u8::is_ascii_digit).count();
    let end = lettered(s, any_case).filter(|_| letters).or((numbers && is_number(&s[..digits])).then_some(digits))?;
    (!s[end..].starts_with(char::is_alphanumeric)).then(|| (s[..end].to_uppercase(), &s[end..]))
}

/// The first one in what you typed. Numbers need two digits or more, so "phase 2" isn't taken for a ticket.
pub fn first_ticket(s: &str) -> Option<String> {
    let (numbers, letters) = formats();
    let mut words = s.split(|c: char| !c.is_alphanumeric() && c != '-').filter(|w| !w.is_empty()).enumerate();
    let found = words.find_map(|(i, w)| lettered(w, i == 0).filter(|end| *end == w.len()).map(|_| w.to_uppercase()));
    found.filter(|_| letters).or_else(|| s.split(|c: char| !c.is_alphanumeric()).find(|w| numbers && is_number(w)).map(String::from))
}

pub fn leading_ticket(s: &str) -> Option<String> {
    split(s, true).map(|(t, _)| t)
}

/// What a key adds to the ticket you're typing, if it can be part of one.
pub fn ticket_char(typed: &str, c: char) -> Option<char> {
    let (_, letters) = formats();
    let most = if letters { 18 } else { 7 };
    let ok = c.is_ascii_digit() || (letters && (c.is_ascii_alphabetic() || (c == '-' && !typed.is_empty())));
    (ok && typed.len() < most).then(|| c.to_ascii_uppercase())
}

/// Takes the ticket off the front of a title and the type off its end.
fn describe(title: &str, ticket: Option<&str>) -> String {
    let edge = |c: char| c.is_whitespace() || "-:#–—".contains(c);
    let mut s = title.trim_matches(edge);
    if let Some(rest) = ticket.and_then(|t| s.strip_prefix(t)) {
        s = rest.trim_matches(edge);
    }
    let kind = |last: &str| settings::get().types().iter().any(|t| t.name.to_lowercase() == last) || ["planning", "implementation"].contains(&last);
    if let Some((rest, last)) = s.rsplit_once(edge)
        && kind(&last.to_lowercase())
    {
        s = rest.trim_matches(edge);
    }
    s.into()
}

/// "faster-api-search" becomes "Faster API search".
fn words(slug: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    for w in slug.split(['-', '_']).filter(|w| !w.is_empty()) {
        out.push(match w {
            "eva" => "Eva".into(),
            "api" | "aws" | "csv" | "cve" | "hr" | "isms" | "mcp" | "pdf" | "pr" | "sql" | "ui" => w.to_uppercase(),
            _ if out.is_empty() => {
                let mut c = w.chars();
                c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
            }
            _ => w.into(),
        });
    }
    out.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(kind: Kind, args: &str, branch: &str, worktree: &str, title: &str) -> String {
        let folders = [("214".to_string(), words("gift-cards-at-checkout"))].into();
        name(&Clues { kind: Some(kind), args, branch, worktree, title }, &folders).title
    }

    #[test]
    fn uses_the_work_folder_so_every_session_on_a_ticket_matches() {
        let want = "214 - Gift cards at checkout - Research";
        assert_eq!(named(Kind::Research, "214 focus on refunds", "main", "App", "Some generated title"), want);
        assert_eq!(named(Kind::Research, "AB#214", "main", "App", "x"), want);
        assert_eq!(named(Kind::Research, "https://dev.azure.com/o/p/_workitems/edit/214", "", "", "x"), want);
    }

    #[test]
    fn files_other_sessions_under_their_ticket_but_keeps_their_names() {
        let folders = HashMap::new();
        let get = |branch, worktree, title| name(&Clues { kind: None, args: "", branch, worktree, title }, &folders);
        let want = Name { title: "Fix the tests".into(), ticket: "214".into(), about: "Gift cards".into() };
        assert_eq!(get("x", "214-gift-cards", "Fix the tests"), want);
        assert_eq!(get("main", "App", "Fix the tests"), Name { title: "Fix the tests".into(), ..Name::default() });
    }

    #[test]
    fn finds_the_ticket_on_the_branch_when_it_was_not_typed() {
        assert_eq!(named(Kind::Implement, "", "feature/214-giftCards", "x", "y"), "214 - Gift cards at checkout - Implement");
        assert_eq!(named(Kind::Implement, "phase 2", "main", "214-gift", "y"), "214 - Gift cards at checkout - Implement");
    }

    #[test]
    fn falls_back_to_the_title_then_the_worktree() {
        assert_eq!(named(Kind::Implement, "231", "", "", "231 - Faster search implementation"), "231 - Faster search - Implement");
        assert_eq!(named(Kind::Plan, "231", "", "", "231 - Faster search - Plan"), "231 - Faster search - Plan");
        assert_eq!(named(Kind::Plan, "198", "", "198-email-receipts", "/cs-plan 198"), "198 - Email receipts - Plan");
        assert_eq!(named(Kind::Plan, "900", "", "App", "/cs-plan 900"), "900 - Plan");
        assert_eq!(named(Kind::Research, "should we use Redis", "main", "App", "Redis options"), "Redis options - Research");
    }

    #[test]
    fn writes_folder_names_as_words() {
        assert_eq!(words("faster-api-search"), "Faster API search");
        assert_eq!(words("sql_backups"), "SQL backups");
        assert_eq!(words("état-du-jour"), "État du jour");
    }

    #[test]
    fn finds_the_worktree_a_ticket_has() {
        let dir = std::env::temp_dir().join(format!("coded-names-{}", std::process::id()));
        let tree = |name: &str, branch: &str| Worktree { path: dir.join(name), branch: branch.into() };
        let all = [tree("App", "main"), tree("214-gift", "x"), tree("odd", "feature/231-search"), tree("spike", "1d781f82")];
        std::fs::create_dir_all(dir.join("spike/docs/work/198-emails")).unwrap();
        let get = |t: &str| worktree_for(t, &all).map(|w| w.path.file_name().unwrap().to_string_lossy().into_owned());
        assert_eq!(get("214").as_deref(), Some("214-gift"));
        assert_eq!(get("231").as_deref(), Some("odd"));
        assert_eq!(get("198").as_deref(), Some("spike"));
        assert_eq!(get("21"), None);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn knows_the_three_skills() {
        assert_eq!(Kind::from_command("/cs-plan"), Some(Kind::Plan));
        assert_eq!(Kind::from_command("cs-pr"), None);
    }

    fn with(changes: &[(Id, &str)]) {
        let mut s = (*settings::get()).clone();
        for (id, v) in changes {
            s.set(*id, Some(v), false).unwrap();
        }
        settings::put_in_use(s);
    }

    #[test]
    fn finds_tickets_with_letters() {
        with(&[(Id::Format, settings::LETTERS)]);
        let named = |args, branch, worktree, title| {
            let n = name(&Clues { kind: Some(Kind::Plan), args, branch, worktree, title }, &HashMap::new());
            (n.ticket, n.title)
        };
        let both = |t: &str, n: &str| (t.to_string(), n.to_string());
        assert_eq!(named("abc-123 soon", "main", "App", "/cs-plan"), both("ABC-123", "ABC-123 - Plan"));
        assert_eq!(named("https://x.test/browse/ABC-123?a=1", "", "", "/"), both("ABC-123", "ABC-123 - Plan"));
        assert_eq!(named("", "feature/abc-12-giftCards", "abc-12-gift-cards", "/"), both("ABC-12", "ABC-12 - Gift cards - Plan"));
        assert_eq!(named("", "main", "App", "ABC-9: Emails"), both("ABC-9", "ABC-9 - Emails - Plan"));
        // None of these are tickets.
        for (args, branch, worktree, title) in [("use utf-8", "main", "App", "x"), ("", "worktree-214-gift", "pr-412", "sha-256 is slow"), ("214", "214-gift", "214-gift", "214")] {
            assert_eq!(named(args, branch, worktree, title).0, "", "{args} {branch}");
        }
        with(&[(Id::Format, settings::EITHER)]);
        assert_eq!((leading_ticket("214-gift").as_deref(), leading_ticket("abc-1").as_deref()), (Some("214"), Some("ABC-1")));
        with(&[(Id::Track, "off")]);
        assert_eq!((leading_ticket("214-gift"), first_ticket("214")), (None, None));
    }

    #[test]
    fn types_you_add_are_named_too() {
        let mut s = (*settings::get()).clone();
        let at = s.add_type("Review", false).unwrap();
        s.set_type(at, settings::Part::Commands, "code-review", false).unwrap();
        settings::put_in_use(s);
        let kind = Kind::from_command("/code-review").unwrap();
        assert_eq!((kind, kind.label().as_str(), Kind::all().len()), (Kind::Extra(0), "Review", 4));
        assert_eq!(named(kind, "231", "", "", "Search review"), "231 - Search - Review");
    }
}
