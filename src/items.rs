//! Tickets in Azure DevOps, which calls them work items, through the `az` command line.
//!
//! Reading happens in the background. The only thing here that writes is `change`, once you confirm it.
use crate::pipes::get;
use crate::prs::{Comment, Remote, az, list, text};
use crate::sessions::parse_time;
use crate::viewer::clean;
use anyhow::{Result, anyhow};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};

/// What a status means, whatever a project calls it. In the order they're listed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Category {
    Doing,
    Resolved,
    ToDo,
    Closed,
    Removed,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Status {
    pub name: String,
    pub category: Category,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Person {
    pub name: String,
    /// Usually an email address. This is what they're assigned by.
    pub unique: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub id: u64,
    pub title: String,
    pub kind: String,
    pub status: Status,
    pub who: Option<Person>,
    pub yours: bool,
    /// Its iteration, such as `Paperback\Up next`. Teams use these as backlogs, boards or sprints.
    pub board: String,
    pub area: String,
    pub changed: i64,
    /// Where it comes in the backlog, if that's known.
    pub rank: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    /// Such as "Parent".
    pub what: String,
    pub id: u64,
    /// It's a pull request rather than a ticket.
    pub pr: bool,
    pub item: Option<Item>,
}

#[derive(Clone, Debug)]
pub struct Details {
    /// The ticket as it was when these were fetched.
    pub item: Item,
    pub changed_by: String,
    pub priority: Option<i64>,
    /// These are Markdown, whatever they were written in.
    pub description: String,
    pub steps: String,
    pub criteria: String,
    pub links: Vec<Link>,
    pub comments: Vec<Comment>,
    pub comments_problem: Option<String>,
}

/// What the project has: each type's statuses, and its boards.
#[derive(Clone, Debug, Default)]
pub struct Project {
    pub statuses: HashMap<String, Vec<Status>>,
    pub boards: Vec<String>,
}

/// What to change about a ticket. Anything that's `None` stays as it is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Change {
    pub status: Option<String>,
    pub who: Option<Assign>,
    pub board: Option<String>,
    pub comment: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Assign {
    You,
    Nobody,
    To(Person),
}

pub enum Outcome {
    Done(Box<Item>),
    /// Someone changed it since you looked, so nothing was written. This is how it is now, and who did it.
    Moved(Box<Item>, String),
}

/// If the project's own statuses can't be read.
fn guess(status: &str) -> Category {
    match status.to_lowercase().as_str() {
        "closed" | "done" | "completed" | "complete" => Category::Closed,
        "removed" | "cut" => Category::Removed,
        "resolved" => Category::Resolved,
        "new" | "to do" | "proposed" | "approved" | "open" => Category::ToDo,
        _ => Category::Doing,
    }
}

impl Project {
    fn category(&self, kind: &str, status: &str) -> Category {
        let all = self.statuses.get(kind);
        all.and_then(|s| s.iter().find(|s| s.name == status)).map_or_else(|| guess(status), |s| s.category)
    }

    /// Statuses that mean it's over, for every type.
    fn over(&self) -> Vec<String> {
        let mut all: Vec<String> = self.statuses.values().flatten().filter(|s| s.category >= Category::Closed).map(|s| s.name.clone()).collect();
        if all.is_empty() {
            all = ["Closed", "Done", "Completed", "Removed"].map(String::from).to_vec();
        }
        all.sort();
        all.dedup();
        all
    }

    /// The first status of a kind that means this.
    pub fn first(&self, kind: &str, want: Category) -> Option<String> {
        self.statuses.get(kind)?.iter().find(|s| s.category == want).map(|s| s.name.clone())
    }
}

pub fn project(r: &Remote) -> Project {
    std::thread::scope(|s| {
        let boards = s.spawn(|| az(&["boards", "iteration", "project", "list", "--org", &r.org, "--project", &r.project, "--depth", "4"]));
        let types = get(r, "wit/workitemtypes?api-version=7.1");
        // Neither is worth failing over. The tickets themselves say most of it.
        Project {
            statuses: types.map(|v| read_types(&v)).unwrap_or_default(),
            boards: boards.join().ok().and_then(Result::ok).map(|v| read_boards(&v)).unwrap_or_default(),
        }
    })
}

fn read_types(v: &Value) -> HashMap<String, Vec<Status>> {
    let status = |s: &Value| {
        let category = match s["category"].as_str()? {
            "Proposed" => Category::ToDo,
            "Resolved" => Category::Resolved,
            "Completed" => Category::Closed,
            "Removed" => Category::Removed,
            _ => Category::Doing,
        };
        Some(Status { name: s["name"].as_str()?.into(), category })
    };
    list(&v["value"]).filter_map(|t| Some((t["name"].as_str()?.to_string(), list(&t["states"]).filter_map(status).collect()))).collect()
}

fn read_boards(v: &Value) -> Vec<String> {
    fn walk(v: &Value, above: &str, all: &mut Vec<String>) {
        let Some(name) = v["name"].as_str() else { return };
        let path = if above.is_empty() { name.to_string() } else { format!("{above}\\{name}") };
        all.push(path.clone());
        for c in list(&v["children"]) {
            walk(c, &path, all);
        }
    }
    let mut all = vec![];
    walk(v, "", &mut all);
    all
}

const FIELDS: &str = "[System.Id], [System.Title], [System.WorkItemType], [System.State], [System.AssignedTo], [System.IterationPath], [System.AreaPath], [System.ChangedDate]";
/// Where a backlog's order is kept depends on how the project was set up, and asking for the wrong one fails.
const RANKS: [Option<&str>; 3] = [Some("Microsoft.VSTS.Common.StackRank"), Some("Microsoft.VSTS.Common.BacklogPriority"), None];

/// Words for the inside of a quoted string in a query.
fn quoted(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

fn query(r: &Remote, wiql: &str) -> Result<Value> {
    az(&["boards", "query", "--org", &r.org, "--project", &r.project, "--wiql", wiql])
}

fn ids(v: &Value) -> Vec<u64> {
    list(v).filter_map(|i| i["id"].as_u64()).collect()
}

/// Every ticket that isn't over. `az` stops at a thousand, so the ones that changed last come first.
/// `rank` remembers which of `RANKS` works.
pub fn open(r: &Remote, p: &Project, rank: &mut usize) -> Result<Vec<Item>> {
    let over: Vec<String> = p.over().iter().map(|s| quoted(s)).collect();
    let which = format!("[System.TeamProject] = {} AND [System.State] NOT IN ({})", quoted(&r.project), over.join(", "));
    let ask = |rank: Option<&str>| {
        let more = rank.map_or(String::new(), |f| format!(", [{f}]"));
        query(r, &format!("SELECT {FIELDS}{more} FROM WorkItems WHERE {which} ORDER BY [System.ChangedDate] DESC"))
    };
    let (all, mine) = std::thread::scope(|s| {
        let mine = s.spawn(|| query(r, &format!("SELECT [System.Id] FROM WorkItems WHERE {which} AND [System.AssignedTo] = @Me")));
        let mut all = ask(RANKS[*rank]);
        while let (Err(e), Some(field)) = (&all, RANKS[*rank]) {
            if !e.to_string().contains(field) {
                break;
            }
            *rank += 1;
            all = ask(RANKS[*rank]);
        }
        (all, mine.join().unwrap_or_else(|_| Err(anyhow!("az stopped"))))
    });
    let mine = ids(&mine?);
    Ok(list(&all?).filter_map(|v| read(v, p, &|id, _| mine.contains(&id))).collect())
}

/// Tickets that say these words anywhere, over or not.
pub fn search(r: &Remote, p: &Project, words: &str, closed: bool, you: &str) -> Result<Vec<Item>> {
    let w = quoted(words);
    let mut which = format!("[System.TeamProject] = {} AND ([System.Title] CONTAINS {w} OR [System.Description] CONTAINS WORDS {w} OR [System.History] CONTAINS WORDS {w})", quoted(&r.project));
    if !closed {
        let over: Vec<String> = p.over().iter().map(|s| quoted(s)).collect();
        which += &format!(" AND [System.State] NOT IN ({})", over.join(", "));
    }
    let v = query(r, &format!("SELECT {FIELDS} FROM WorkItems WHERE {which} ORDER BY [System.ChangedDate] DESC"))?;
    Ok(list(&v).take(200).filter_map(|v| read(v, p, &|_, who| is_you(who, you))).collect())
}

fn is_you(who: &str, you: &str) -> bool {
    !you.is_empty() && who.eq_ignore_ascii_case(you)
}

fn person(v: &Value) -> Option<Person> {
    let name = v["displayName"].as_str().or(v.as_str()).filter(|n| !n.is_empty())?;
    Some(Person { name: clean(name), unique: v["uniqueName"].as_str().unwrap_or(name).into() })
}

fn read(v: &Value, p: &Project, yours: &dyn Fn(u64, &str) -> bool) -> Option<Item> {
    let f = &v["fields"];
    let id = v["id"].as_u64()?;
    let (kind, status) = (text(&f["System.WorkItemType"]), text(&f["System.State"]));
    let who = person(&f["System.AssignedTo"]);
    let rank = RANKS.iter().flatten().find_map(|r| f[*r].as_f64());
    Some(Item {
        id,
        title: clean(&text(&f["System.Title"])),
        status: Status { category: p.category(&kind, &status), name: status },
        kind,
        yours: yours(id, who.as_ref().map_or("", |w| &w.unique)),
        who,
        board: text(&f["System.IterationPath"]),
        area: text(&f["System.AreaPath"]),
        changed: f["System.ChangedDate"].as_str().and_then(parse_time).unwrap_or(0),
        rank: rank.unwrap_or(f64::MAX),
    })
}

fn show(r: &Remote, id: u64) -> Result<Value> {
    az(&["boards", "work-item", "show", "--org", &r.org, "--id", &id.to_string(), "--expand", "all"])
}

/// Everything about one. `known` has others, to name the ones it links to.
pub fn details(r: &Remote, p: &Project, id: u64, you: &str, known: &[Item]) -> Result<Details> {
    let (v, comments) = std::thread::scope(|s| {
        let comments = s.spawn(|| get(r, &format!("wit/workItems/{id}/comments?$top=100&order=desc&api-version=7.1-preview.4")));
        (show(r, id), comments.join().unwrap_or_else(|_| Err(anyhow!("az stopped"))))
    });
    let v = v?;
    let yours = |_, who: &str| is_you(who, you);
    let item = read(&v, p, &yours).ok_or_else(|| anyhow!("Azure DevOps sent something unexpected"))?;
    let mut links = read_links(&v);
    let find = |id, from: &[Item]| from.iter().find(|i| i.id == id).cloned();
    links.iter_mut().filter(|l| !l.pr).for_each(|l| l.item = find(l.id, known));
    let missing: Vec<String> = links.iter().filter(|l| !l.pr && l.item.is_none()).take(50).map(|l| l.id.to_string()).collect();
    if !missing.is_empty()
        && let Ok(v) = query(r, &format!("SELECT {FIELDS} FROM WorkItems WHERE [System.Id] IN ({})", missing.join(", ")))
    {
        let found: Vec<Item> = list(&v).filter_map(|v| read(v, p, &yours)).collect();
        links.iter_mut().filter(|l| l.item.is_none()).for_each(|l| l.item = find(l.id, &found));
    }
    let (comments, comments_problem) = match comments {
        Ok(v) => (read_comments(&v), None),
        Err(e) => (vec![], Some(format!("{e:#}"))),
    };
    let f = &v["fields"];
    let long = |name: &str| {
        let t = text(&f[name]);
        // Older ones are HTML, and a ticket can have some of each.
        if v["multilineFieldsFormat"][name].as_str().is_some_and(|f| f.eq_ignore_ascii_case("markdown")) { plain_code(&t) } else { from_html(&t) }
    };
    Ok(Details {
        changed_by: person(&f["System.ChangedBy"]).map_or(String::new(), |p| if yours(id, &p.unique) { "you".into() } else { p.name }),
        priority: f["Microsoft.VSTS.Common.Priority"].as_i64(),
        description: long("System.Description"),
        steps: long("Microsoft.VSTS.TCM.ReproSteps"),
        criteria: long("Microsoft.VSTS.Common.AcceptanceCriteria"),
        item,
        links,
        comments,
        comments_problem,
    })
}

fn read_links(v: &Value) -> Vec<Link> {
    let read = |l: &Value| {
        let (url, name) = (l["url"].as_str()?, l["attributes"]["name"].as_str().unwrap_or("Related"));
        if l["rel"].as_str()?.starts_with("System.LinkTypes") {
            return Some(Link { what: name.into(), id: url.rsplit('/').next()?.parse().ok()?, pr: false, item: None });
        }
        let pr = url.strip_prefix("vstfs:///Git/PullRequestId/")?;
        Some(Link { what: "Pull request".into(), id: pr.to_lowercase().rsplit(['/', '%']).next()?.trim_start_matches("2f").parse().ok()?, pr: true, item: None })
    };
    let mut all: Vec<Link> = list(&v["relations"]).filter_map(read).collect();
    let order = |l: &Link| match l.what.as_str() {
        "Parent" => 0,
        "Child" => 1,
        _ if l.pr => 3,
        _ => 2,
    };
    all.sort_by_key(|l| (order(l), l.what.clone(), l.id));
    all
}

fn read_comments(v: &Value) -> Vec<Comment> {
    let read = |c: &Value| {
        let t = text(&c["text"]);
        let t = if c["format"].as_str().is_some_and(|f| f.eq_ignore_ascii_case("markdown")) { plain_code(&t) } else { from_html(&t) };
        Some(Comment { author: person(&c["createdBy"])?.name, when: c["createdDate"].as_str().and_then(parse_time).unwrap_or(0), text: t }).filter(|c| !c.text.is_empty())
    };
    let mut all: Vec<Comment> = list(&v["comments"]).filter(|c| c["isDeleted"] != true).filter_map(read).collect();
    all.sort_by_key(|c| c.when);
    all
}

/// Looks at it again first, and stops if someone has moved it since you saw it. Pass `anyway` to go ahead.
pub fn change(r: &Remote, p: &Project, seen: &Item, c: &Change, you: &str, anyway: bool) -> Result<Outcome> {
    let yours = |_, who: &str| is_you(who, you);
    let unexpected = || anyhow!("Azure DevOps sent something unexpected");
    if !anyway {
        let v = show(r, seen.id)?;
        let now = read(&v, p, &yours).ok_or_else(unexpected)?;
        let who = |i: &Item| i.who.as_ref().map(|w| w.unique.to_lowercase());
        if now.status.name != seen.status.name || who(&now) != who(seen) || now.board != seen.board {
            let by = person(&v["fields"]["System.ChangedBy"]).map_or("Someone".into(), |p| if yours(0, &p.unique) { "You".into() } else { p.name });
            return Ok(Outcome::Moved(Box::new(now), by));
        }
    }
    let args = arguments(r, seen.id, c);
    let v = az(&args.iter().map(String::as_str).collect::<Vec<_>>())?;
    let mut now = read(&v, p, &yours).ok_or_else(unexpected)?;
    now.yours |= c.who == Some(Assign::You);
    if now.rank == f64::MAX {
        now.rank = seen.rank;
    }
    Ok(Outcome::Done(Box::new(now)))
}

fn arguments(r: &Remote, id: u64, c: &Change) -> Vec<String> {
    let mut args: Vec<String> = ["boards", "work-item", "update", "--org", &r.org, "--id", &id.to_string()].map(String::from).to_vec();
    // Joined with "=", so a value that starts with a dash can't be taken for an option.
    let mut add = |name: &str, v: &str| args.push(format!("--{name}={v}"));
    if let Some(s) = &c.status {
        add("state", s);
    }
    match &c.who {
        Some(Assign::You) => add("assigned-to", "me"),
        Some(Assign::Nobody) => add("assigned-to", ""),
        Some(Assign::To(p)) => add("assigned-to", &p.unique),
        None => {}
    }
    if let Some(b) = &c.board {
        add("iteration", b);
    }
    if let Some(t) = c.comment.as_ref().map(|t| t.trim()).filter(|t| !t.is_empty()) {
        // Kept as HTML, so what you typed has to be made safe to show up as you typed it.
        let safe = t.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('\n', "<br>");
        add("discussion", &format!("<div>{safe}</div>"));
    }
    args
}

/// The last part of a board's path, with the one before it if two end the same way.
pub fn board_name(path: &str, all: &[String]) -> String {
    let last = |p: &str| p.rsplit('\\').next().unwrap_or(p).to_string();
    let name = last(path);
    if all.iter().any(|o| o != path && last(o) == name) {
        let mut parts: Vec<&str> = path.rsplit('\\').take(2).collect();
        parts.reverse();
        return parts.join(" / ");
    }
    name
}

/// How many tickets there are on each board, the busiest first.
pub fn boards<'a>(items: impl Iterator<Item = &'a Item>, of: fn(&Item) -> &String) -> Vec<(String, usize)> {
    let mut all: BTreeMap<String, usize> = BTreeMap::new();
    for i in items {
        *all.entry(of(i).clone()).or_default() += 1;
    }
    let mut all: Vec<(String, usize)> = all.into_iter().filter(|(b, _)| !b.is_empty()).collect();
    all.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    all
}

/// "&lt;b&gt;" is "<b>".
fn entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out += &rest[..i];
        rest = &rest[i..];
        let end = rest.find(';').filter(|e| *e <= 8);
        let known = end.and_then(|e| {
            let c = match &rest[1..e] {
                "lt" => '<',
                "gt" => '>',
                "amp" => '&',
                "quot" => '"',
                "apos" => '\'',
                "nbsp" => ' ',
                n => {
                    let n = n.strip_prefix('#')?;
                    let code = n.strip_prefix(['x', 'X']).map_or_else(|| n.parse().ok(), |h| u32::from_str_radix(h, 16).ok())?;
                    char::from_u32(code)?
                }
            };
            Some((c, e))
        });
        match known {
            Some((c, e)) => {
                out.push(c);
                rest = &rest[e + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out + rest
}

/// Some tools save Markdown with "<" as "&lt;". That reads the same, except inside code.
fn plain_code(markdown: &str) -> String {
    let parts = markdown.split('`').enumerate();
    parts.map(|(i, t)| if i % 2 == 1 { entities(t) } else { t.to_string() }).collect::<Vec<_>>().join("`")
}

/// The Markdown for what Azure DevOps' own editor writes. Anything it doesn't know is left out, but never its words.
fn from_html(html: &str) -> String {
    let mut out = String::new();
    let mut lists: Vec<Option<usize>> = vec![];
    let mut links: Vec<String> = vec![];
    let mut code = false;
    let new_line = |out: &mut String, blank: bool| {
        while out.ends_with(' ') {
            out.pop();
        }
        let have = out.chars().rev().take_while(|c| *c == '\n').count();
        let want = if out.is_empty() { 0 } else if blank { 2 } else { 1 };
        (have..want).for_each(|_| out.push('\n'));
    };
    let mut rest = html;
    while !rest.is_empty() {
        // A "<" by itself is one that somebody typed.
        let is_tag = |i: usize| rest[i + 1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '/' || c == '!') && rest[i..].contains('>');
        let words = rest.match_indices('<').map(|(i, _)| i).find(|i| is_tag(*i)).unwrap_or(rest.len());
        if words > 0 {
            let said = entities(&rest[..words]);
            if code {
                out += &said;
            } else {
                for (i, w) in said.split_whitespace().enumerate() {
                    if (i > 0 || said.starts_with(char::is_whitespace)) && !out.ends_with(['\n', ' ']) && !out.is_empty() {
                        out.push(' ');
                    }
                    // Words that would mean something in Markdown are only words here.
                    for c in w.chars() {
                        if "\\<*_`[]".contains(c) {
                            out.push('\\');
                        }
                        out.push(c);
                    }
                }
                if said.ends_with(char::is_whitespace) && !out.ends_with(['\n', ' ']) {
                    out.push(' ');
                }
            }
            rest = &rest[words..];
            continue;
        }
        let Some(end) = rest.find('>') else { break };
        let tag = &rest[1..end];
        rest = &rest[end + 1..];
        let (closing, tag) = tag.strip_prefix('/').map_or((false, tag), |t| (true, t));
        let name = tag.split(|c: char| !c.is_ascii_alphanumeric()).next().unwrap_or("").to_lowercase();
        match (name.as_str(), closing) {
            ("br", _) => new_line(&mut out, false),
            ("p" | "div", _) => new_line(&mut out, name == "p" && lists.is_empty()),
            ("ul" | "ol", false) => {
                new_line(&mut out, lists.is_empty());
                lists.push((name == "ol").then_some(0));
            }
            ("ul" | "ol", true) => {
                lists.pop();
                new_line(&mut out, lists.is_empty());
            }
            ("li", false) => {
                new_line(&mut out, false);
                out += &"   ".repeat(lists.len().saturating_sub(1));
                match lists.last_mut() {
                    Some(Some(n)) => {
                        *n += 1;
                        out += &format!("{n}. ");
                    }
                    _ => out += "- ",
                }
            }
            ("h1" | "h2" | "h3" | "h4" | "h5" | "h6", false) => {
                new_line(&mut out, true);
                out += "### ";
            }
            ("h1" | "h2" | "h3" | "h4" | "h5" | "h6", true) => new_line(&mut out, true),
            ("pre", _) => {
                new_line(&mut out, !closing);
                out += "```\n";
                code = !closing;
            }
            ("code", _) if !code => out.push('`'),
            // Bold with nothing in it is common, and would leave stars about.
            ("b" | "strong", false) if !rest.starts_with("</") && !rest.starts_with("<br") => out += "**",
            ("b" | "strong", true) if out.matches("**").count() % 2 == 1 => {
                let space = out.ends_with(' ');
                out.truncate(out.trim_end_matches(' ').len());
                out += if space { "** " } else { "**" };
            }
            ("a", false) => {
                let to = tag.split_once("href=\"").and_then(|(_, t)| t.split_once('"')).map_or("", |(t, _)| t);
                links.push(entities(to));
                out.push('[');
            }
            ("a", true) => {
                let to = links.pop().unwrap_or_default();
                out += &format!("]({to})");
            }
            ("img", _) => out += "(picture)",
            ("td" | "th", true) => out += "  ",
            ("tr", _) => new_line(&mut out, false),
            _ => {}
        }
    }
    keep_lines(out.trim())
}

/// In Markdown a new line by itself is only a space, unless two spaces come before it.
fn keep_lines(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let mut fenced = false;
    let mut out = String::new();
    for (i, l) in lines.iter().enumerate() {
        fenced ^= l.starts_with("```");
        out += l;
        let Some(next) = lines.get(i + 1) else { break };
        let listed = next.trim_start().starts_with("- ") || next.trim_start().split_once(". ").is_some_and(|(n, _)| n.parse::<usize>().is_ok());
        if !fenced && !l.is_empty() && !next.is_empty() && !listed && !l.starts_with("```") && !next.starts_with("```") {
            out += "  ";
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn remote() -> Remote {
        Remote { org: "https://dev.azure.com/acme".into(), project: "Paperback".into(), repo: "Paperback".into() }
    }

    #[test]
    fn reads_what_azure_editor_writes() {
        let html = "<div>Email the&nbsp;customer.<br></div><div><br></div><div><b>Why</b></div><ul><li>They ask <a href=\"https://x.test/a?b=1&amp;c=2\">us</a></li><li>1 &lt; 2<ol><li>one</li><li>two</li></ol></li></ul><p>End <strong>now</strong> please</p><pre>a  b\n c</pre>";
        assert_eq!(from_html(html), "Email the customer.  \n**Why**\n\n- They ask [us](https://x.test/a?b=1&c=2)\n- 1 \\< 2\n   1. one\n   2. two\n\nEnd **now** please\n\n```\na  b\n c\n```");
        assert_eq!(from_html("<div><b><br></b></div>Just <unknown attr='1'>words"), "Just words");
        assert_eq!(from_html("a < b, <3 and <oops"), "a \\< b, \\<3 and \\<oops");
        assert_eq!(from_html("<div>snake_case &lt;T&gt; [x]</div>"), "snake\\_case \\<T> \\[x\\]");
        assert_eq!(plain_code("a &lt; `b &lt; c`\n```\n&amp;\n```"), "a &lt; `b < c`\n```\n&\n```");
        assert_eq!(entities("&quot;a&quot; &amp;&amp; b & c &#39;d&#x27; &nope;"), "\"a\" && b & c 'd' &nope;");
    }

    #[test]
    fn a_change_only_sends_what_you_changed() {
        let args = |c: Change| arguments(&remote(), 219, &c)[7..].join(" ");
        assert_eq!(args(Change::default()), "");
        assert_eq!(args(Change { status: Some("Active".into()), who: Some(Assign::You), board: Some("Paperback\\Now".into()), comment: None }), "--state=Active --assigned-to=me --iteration=Paperback\\Now");
        // az reads a file for a value that starts with "@".
        assert_eq!(args(Change { who: Some(Assign::Nobody), comment: Some("@priya is <b> ok?\nyes & no".into()), ..Change::default() }), "--assigned-to= --discussion=<div>@priya is &lt;b&gt; ok?<br>yes &amp; no</div>");
        assert_eq!(args(Change { comment: Some("  ".into()), ..Change::default() }), "");
    }

    #[test]
    fn knows_what_a_projects_own_statuses_mean() {
        let v = json!({"value": [{"name": "Bug", "states": [{"name": "Triage", "category": "Proposed"}, {"name": "Fixing", "category": "InProgress"}, {"name": "Shipped", "category": "Completed"}, {"name": "Cut", "category": "Removed"}]}]});
        let p = Project { statuses: read_types(&v), boards: vec![] };
        assert_eq!((p.category("Bug", "Shipped"), p.category("Task", "Closed"), p.category("Task", "Odd")), (Category::Closed, Category::Closed, Category::Doing));
        assert_eq!((p.over(), p.first("Bug", Category::Doing).as_deref()), (vec!["Cut".to_string(), "Shipped".into()], Some("Fixing")));
        assert_eq!(Project::default().over().len(), 4);
    }

    #[test]
    fn names_boards_by_their_last_part_unless_two_are_the_same() {
        let v = json!({"name": "Paperback", "children": [{"name": "Now"}, {"name": "Web", "children": [{"name": "Later"}]}, {"name": "Shop", "children": [{"name": "Later"}]}]});
        let all = read_boards(&v);
        assert_eq!(all, ["Paperback", "Paperback\\Now", "Paperback\\Web", "Paperback\\Web\\Later", "Paperback\\Shop", "Paperback\\Shop\\Later"]);
        assert_eq!((board_name(&all[1], &all).as_str(), board_name(&all[3], &all).as_str(), board_name("Paperback", &all).as_str()), ("Now", "Web / Later", "Paperback"));
    }

    #[test]
    fn reads_links_and_comments() {
        let v = json!({"relations": [
            {"rel": "ArtifactLink", "url": "vstfs:///Git/PullRequestId/aa%2Fbb%2F412", "attributes": {"name": "Pull Request"}},
            {"rel": "ArtifactLink", "url": "vstfs:///Git/Ref/aa%2Fbb%2FGBmain", "attributes": {"name": "Branch"}},
            {"rel": "System.LinkTypes.Related", "url": "https://x/_apis/wit/workItems/226", "attributes": {"name": "Related"}},
            {"rel": "System.LinkTypes.Hierarchy-Reverse", "url": "https://x/_apis/wit/workItems/200", "attributes": {"name": "Parent"}},
            {"rel": "AttachedFile", "url": "https://x/a.png", "attributes": {"name": "a.png"}}]});
        let l: Vec<(String, u64, bool)> = read_links(&v).into_iter().map(|l| (l.what, l.id, l.pr)).collect();
        assert_eq!(l, [("Parent".to_string(), 200, false), ("Related".into(), 226, false), ("Pull request".into(), 412, true)]);
        let c = json!({"comments": [{"text": "<div>Second</div>", "createdBy": {"displayName": "Sam"}, "createdDate": "2026-12-22T10:00:00Z"}, {"text": "First `&amp;` *last*", "format": "markdown", "createdBy": {"displayName": "Priya"}, "createdDate": "2026-12-21T10:00:00Z"}, {"text": "", "createdBy": {"displayName": "Tom"}}]});
        let c: Vec<String> = read_comments(&c).into_iter().map(|c| format!("{}: {}", c.author, c.text)).collect();
        assert_eq!(c, ["Priya: First `&` *last*", "Sam: Second"]);
    }
}
