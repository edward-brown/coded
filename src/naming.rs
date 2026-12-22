//! Names sessions "[ticket] - [short description] - [type]" from the skill they ran.
//!
//! Only what coded shows changes. The session keeps its own name in Claude Code and Rider.
use crate::repo::Worktree;
use std::collections::HashMap;

/// To name and colour sessions for another skill, add it here and to `ALL`. Colours are in `ui.rs`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Research,
    Plan,
    Implement,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Research, Kind::Plan, Kind::Implement];

    pub fn skill(self) -> &'static str {
        match self {
            Kind::Research => "cs-research",
            Kind::Plan => "cs-plan",
            Kind::Implement => "cs-implement",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Kind::Research => "Research",
            Kind::Plan => "Plan",
            Kind::Implement => "Implement",
        }
    }

    pub fn from_skill(name: &str) -> Option<Kind> {
        let name = name.trim().trim_start_matches('/');
        Self::ALL.into_iter().find(|k| k.skill() == name)
    }
}

/// Ticket number to short description, from folders such as docs/work/214-gift-cards-at-checkout.
pub fn work_folders(worktrees: &[Worktree]) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for w in worktrees {
        for e in std::fs::read_dir(w.path.join("docs/work")).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if let Some((ticket, rest)) = name.split_once('-')
                && is_ticket(ticket)
                && !rest.is_empty()
            {
                map.entry(ticket.into()).or_insert_with(|| words(rest));
            }
        }
    }
    map
}

/// The worktree a ticket already has: by folder name, by branch, or by a work folder only it holds.
pub fn worktree_for<'a>(ticket: &str, worktrees: &'a [Worktree]) -> Option<&'a Worktree> {
    let (root, rest) = worktrees.split_first()?;
    let has = |s: &str| leading_ticket(s) == Some(ticket);
    let holds = |w: &Worktree| {
        let entries = std::fs::read_dir(w.path.join("docs/work")).into_iter().flatten().flatten();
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
        .or_else(|| leading_ticket(c.title));
    let from_folder = ticket.and_then(|t| folders.get(t)).cloned();
    let from_title = || {
        // A title that is just the command again says nothing.
        (!c.title.starts_with('/')).then(|| describe(c.title, ticket)).filter(|d| !d.is_empty())
    };
    let from_worktree = || {
        leading_ticket(c.worktree)?;
        Some(words(c.worktree.split_once('-')?.1)).filter(|d| !d.is_empty())
    };
    let ticket_only = ticket.unwrap_or("").to_string();
    let Some(kind) = c.kind else {
        // Its own name is about the session, which may be only part of the ticket.
        let about = from_folder.or_else(from_worktree).filter(|_| ticket.is_some()).unwrap_or_default();
        return Name { title: c.title.into(), ticket: ticket_only, about };
    };
    let description = from_folder.or_else(from_title).or_else(from_worktree);
    let title = [ticket, description.as_deref(), Some(kind.label())].into_iter().flatten().collect::<Vec<_>>().join(" - ");
    Name { title, ticket: ticket_only, about: description.unwrap_or_default() }
}

fn is_ticket(s: &str) -> bool {
    (2..=7).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit())
}

/// The first whole number of two digits or more, so "phase 2" isn't taken for a ticket.
fn first_ticket(s: &str) -> Option<&str> {
    s.split(|c: char| !c.is_alphanumeric()).find(|w| is_ticket(w))
}

pub fn leading_ticket(s: &str) -> Option<&str> {
    let n = s.trim_start_matches('#');
    let end = n.find(|c: char| !c.is_ascii_digit()).unwrap_or(n.len());
    let next = n[end..].chars().next();
    (is_ticket(&n[..end]) && !next.is_some_and(char::is_alphanumeric)).then_some(&n[..end])
}

/// Takes the ticket off the front of a title and the type off its end.
fn describe(title: &str, ticket: Option<&str>) -> String {
    let edge = |c: char| c.is_whitespace() || "-:#–—".contains(c);
    let mut s = title.trim_matches(edge);
    if let Some(rest) = ticket.and_then(|t| s.strip_prefix(t)) {
        s = rest.trim_matches(edge);
    }
    if let Some((rest, last)) = s.rsplit_once(edge)
        && ["research", "plan", "planning", "implement", "implementation"].contains(&last.to_lowercase().as_str())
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
        assert_eq!(Kind::from_skill("/cs-plan"), Some(Kind::Plan));
        assert_eq!(Kind::from_skill("cs-pr"), None);
    }
}
