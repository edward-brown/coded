//! What can be changed about coded, and where it's kept.
//!
//! Yours are in `~/.config/coded/settings.toml`. A repository can have its own in `.coded.toml`, which
//! everyone working on it gets. Yours win. To add a setting, add it to `Id` and `ALL`, then use it.
use crate::envs::{self, Config, Group, Kind, Own, Part as EnvPart};
use anyhow::{Context, Result, bail};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;
use toml_edit::{Array, DocumentMut, InlineTable, Item, Table, TableLike, value};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Id {
    Alerts,
    Questions,
    Chrome,
    StartIn,
    Options,
    CommentEnter,
    OpenChanges,
    Markdown,
    Quit,
    Track,
    Format,
    Folder,
    PlanFile,
    ResearchFile,
    PhaseWord,
    DoneWord,
    NextPlan,
    NextBuild,
    NextPhase,
    NextPr,
    Azure,
    Review,
    Approvals,
    StartBoard,
    Aws,
    Region,
    LiveErrors,
    DiffColours,
    Spinner,
    Prefix,
    DoubleShift,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Section {
    General,
    Types,
    Tickets,
    Next,
    Azure,
    Aws,
    Look,
    Keys,
}

impl Section {
    pub const ALL: [Section; 8] = [Section::General, Section::Types, Section::Tickets, Section::Next, Section::Azure, Section::Aws, Section::Look, Section::Keys];

    pub fn name(self) -> &'static str {
        match self {
            Section::General => "General",
            Section::Types => "Session types",
            Section::Tickets => "Tickets and plans",
            Section::Next => "Next steps",
            Section::Azure => "Azure DevOps",
            Section::Aws => "AWS",
            Section::Look => "Look",
            Section::Keys => "Keys",
        }
    }
}

#[derive(Clone, Copy)]
pub enum How {
    Switch,
    Choice(&'static [&'static str]),
    /// Says what's wrong with it, if anything.
    Text(fn(&str) -> Result<()>),
}

/// Who can set it.
#[derive(Clone, Copy, PartialEq)]
pub enum Who {
    /// Only you, as it's about how you work or what Claude is allowed to do.
    Me,
    /// A repository can too.
    Anyone,
    /// A repository can once you've agreed, as it decides what Claude is told.
    IfAgreed,
}

pub struct Spec {
    pub id: Id,
    /// Its table and name in the file.
    pub key: (&'static str, &'static str),
    pub section: Section,
    pub group: &'static str,
    pub label: &'static str,
    pub help: &'static str,
    /// More words that find it.
    pub words: &'static str,
    pub how: How,
    pub who: Who,
    default: &'static str,
}

const ON: &str = "on";
const OFF: &str = "off";
pub const NEW_WORKTREE: &str = "a new worktree";
pub const MAIN_FOLDER: &str = "the main folder";
pub const SENDS: &str = "sends it straight away";
pub const KEEPS: &str = "keeps it for later";
pub const ALL_ON_BRANCH: &str = "all on the branch";
pub const NOT_COMMITTED: &str = "not committed";
pub const SINCE_REPLY: &str = "since you replied";
pub const PREVIEW: &str = "a preview";
pub const SOURCE: &str = "its source";
pub const IF_OPEN: &str = "if a session is open";
pub const ALWAYS: &str = "always";
pub const NEVER: &str = "never";
pub const NUMBER: &str = "214";
pub const LETTERS: &str = "ABC-123";
pub const EITHER: &str = "214 or ABC-123";
pub const GREEN_RED: &str = "green and red";
pub const BLUE_ORANGE: &str = "blue and orange";

macro_rules! spec {
    ($id:ident, $key:expr, $section:ident, $group:expr, $label:expr, $help:expr, $words:expr, $how:expr, $who:ident, $default:expr) => {
        Spec { id: Id::$id, key: $key, section: Section::$section, group: $group, label: $label, help: $help, words: $words, how: $how, who: Who::$who, default: $default }
    };
}

pub const ALL: [Spec; 31] = [
    spec!(Alerts, ("general", "notifications"), General, "When Claude needs you", "Notifications", "Tells you when a session finishes or asks something, unless you're looking at it.", "alerts desktop sound", How::Switch, Me, ON),
    spec!(Questions, ("general", "mark_questions"), General, "When Claude needs you", "Mark sessions ending in a question", "Lists them under Happening now with the question, for a day or until you reply.", "asked reply waiting", How::Switch, Me, ON),
    spec!(Chrome, ("general", "chrome"), General, "Starting sessions", "Let Claude use Chrome", "Claude can open and control your browser when you ask. It takes up some of each session's context.", "browser", How::Switch, Me, ON),
    spec!(StartIn, ("general", "start_in"), General, "Starting sessions", "Start in", "Where a new session goes, unless its ticket already has a worktree.", "folder new session", How::Choice(&[NEW_WORKTREE, MAIN_FOLDER]), Me, NEW_WORKTREE),
    spec!(Options, ("general", "claude_options"), General, "Starting sessions", "Extra options for claude", "Given to every claude that coded starts, such as --model opus.", "arguments flags model", How::Text(options_ok), Me, ""),
    spec!(CommentEnter, ("general", "comment_enter"), General, "Reviewing", "Enter on a comment", "Tab does the other one.", "send keep review", How::Choice(&[SENDS, KEEPS]), Me, SENDS),
    spec!(OpenChanges, ("general", "open_changes"), General, "Reviewing", "Open Changes on", "What you see first. u switches between them.", "diff scope branch uncommitted", How::Choice(&[ALL_ON_BRANCH, NOT_COMMITTED, SINCE_REPLY]), Me, ALL_ON_BRANCH),
    spec!(Markdown, ("general", "markdown"), General, "Files", "Open Markdown as", "p switches while you're reading.", "md source", How::Choice(&[PREVIEW, SOURCE]), Me, PREVIEW),
    spec!(Quit, ("general", "ask_before_quitting"), General, "Quitting", "Ask before quitting", "Quitting closes the sessions coded has open. You can pick them up again.", "exit confirm", How::Choice(&[IF_OPEN, ALWAYS, NEVER]), Me, IF_OPEN),
    spec!(Track, ("tickets", "track"), Tickets, "", "Track tickets", "Groups sessions by ticket, and shows how far each one has got.", "group", How::Switch, Anyone, ON),
    spec!(Format, ("tickets", "looks_like"), Tickets, "Finding them", "A ticket looks like", "Looked for in what you typed, then the branch, the worktree and the title.", "number pattern jira id", How::Choice(&[NUMBER, LETTERS, EITHER]), Anyone, NUMBER),
    spec!(Folder, ("tickets", "folder"), Tickets, "Finding them", "Folder", "Holds a folder for each ticket, such as 214-gift-cards. Its name says what the ticket is about.", "docs work path", How::Text(folder_ok), Anyone, "docs/work"),
    spec!(PlanFile, ("tickets", "plan"), Tickets, "Finding them", "Plan file", "The plan inside a ticket's folder. Its phases say how far the ticket has got.", "plan.md", How::Text(file_ok), Anyone, "plan.md"),
    spec!(ResearchFile, ("tickets", "research"), Tickets, "Finding them", "Research file", "A ticket with this but no plan is shown as researched.", "research.md", How::Text(file_ok), Anyone, "research.md"),
    spec!(PhaseWord, ("tickets", "phase_word"), Tickets, "Reading the plan", "A phase is called", "The word that starts each phase's heading, as in \"### Phase 1: Name\".", "heading step milestone", How::Text(word_ok), Anyone, "Phase"),
    spec!(DoneWord, ("tickets", "approved_word"), Tickets, "Reading the plan", "Signed off when Status says", "The plan's Status row or line has to start with this before it's ready to build.", "approved sign-off", How::Text(word_ok), Anyone, "Approved"),
    spec!(NextPlan, ("next", "plan"), Next, "What N does when a ticket is", "new, or researched", "Runs in a new session. You always see it before it runs.", "command plan", How::Text(template_ok), IfAgreed, ""),
    spec!(NextBuild, ("next", "build"), Next, "What N does when a ticket is", "ready to build", "Runs in a new session, which starts from the plan and nothing else.", "command implement", How::Text(template_ok), IfAgreed, ""),
    spec!(NextPhase, ("next", "phase"), Next, "What N does when a ticket is", "between phases", "Sent to the session that's building it.", "message continue", How::Text(template_ok), IfAgreed, "Phase {done} looks good. Start phase {next}"),
    spec!(NextPr, ("next", "pull_request"), Next, "What N does when a ticket is", "built", "Runs in the session that built it.", "command pull request pr", How::Text(template_ok), IfAgreed, "/cs-pr"),
    spec!(Azure, ("pull_requests", "azure_devops"), Azure, "", "Use Azure DevOps", "Shows tickets, pull requests and pipelines, if that's where the repository is. It uses the az command.", "prs pipelines tickets tabs github", How::Switch, Anyone, ON),
    spec!(Review, ("pull_requests", "review"), Azure, "Pull requests", "Review one with", "What Claude runs when you press r on a pull request.", "command skill", How::Text(template_ok), IfAgreed, "/cs-pr-review {pr}"),
    spec!(Approvals, ("pull_requests", "approval_notifications"), Azure, "Pipelines", "Tell me when one needs approval", "A notification, once you've opened Pipelines. You always confirm before coded approves anything.", "alerts deploy", How::Switch, Me, ON),
    spec!(StartBoard, ("tickets", "start_work_board"), Azure, "Tickets", "Starting work moves it to", "A board or backlog by name, such as Now. Empty leaves it where it is. You see it before it happens.", "backlog iteration sprint assign", How::Text(any_ok), Anyone, ""),
    spec!(Aws, ("aws", "show_tab"), Aws, "", "Use AWS", "Shows your environments, once you've said what they're made of below. It uses the aws command, and only looks.", "amazon cloud environments tab", How::Switch, Anyone, ON),
    spec!(Region, ("aws", "region"), Aws, "", "Region", "Such as eu-west-2. Empty uses the one that goes with your profile.", "amazon", How::Text(region_ok), Anyone, ""),
    spec!(LiveErrors, ("aws", "live_errors_to_claude"), Aws, "", "Let Claude see live errors", "Off stops c in the logs of an environment marked live. Emails, addresses and keys are always hidden, but names may not be.", "privacy logs", How::Switch, Me, OFF),
    spec!(DiffColours, ("look", "changes"), Look, "", "Changes", "Blue and orange are easier to tell apart if you're colour-blind.", "colours diff added removed", How::Choice(&[GREEN_RED, BLUE_ORANGE]), Me, GREEN_RED),
    spec!(Spinner, ("look", "spinner"), Look, "", "Spinner", "Turns beside a session while Claude works. Off shows a still dot.", "animation movement", How::Switch, Me, ON),
    spec!(Prefix, ("keys", "first_key"), Keys, "", "First key", "Pressed before the other keys. Twice sends it on to Claude.", "ctrl shortcut prefix tmux", How::Choice(&["Ctrl-G", "Ctrl-A", "Ctrl-B", "Ctrl-K", "Ctrl-T", "Ctrl-X"]), Me, "Ctrl-G"),
    spec!(DoubleShift, ("keys", "double_shift"), Keys, "", "Double Shift for the anything menu", "From the next start. Characters you type with Option or a dead key may stop working.", "tap rider", How::Switch, Me, OFF),
];

impl Id {
    pub fn spec(self) -> &'static Spec {
        // In the same order, which a test checks.
        &ALL[self as usize]
    }
}

fn region_ok(s: &str) -> Result<()> {
    if !s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') || s.starts_with('-') {
        bail!("it has to be a region, such as eu-west-2");
    }
    Ok(())
}

fn any_ok(_: &str) -> Result<()> {
    Ok(())
}

fn options_ok(s: &str) -> Result<()> {
    let words = split_options(s).context("a quote isn't closed")?;
    if words.iter().any(|w| w == "--") {
        bail!("-- isn't an option");
    }
    if let Some(first) = words.first().filter(|w| !w.starts_with('-')) {
        bail!("options start with a dash, and \"{first}\" doesn't");
    }
    Ok(())
}

fn folder_ok(s: &str) -> Result<()> {
    if s.is_empty() || Path::new(s).components().any(|c| !matches!(c, std::path::Component::Normal(_))) || s.contains([':', '\\']) {
        bail!("it has to be a folder inside the repository, such as docs/work");
    }
    Ok(())
}

fn file_ok(s: &str) -> Result<()> {
    if s.contains('/') || folder_ok(s).is_err() {
        bail!("it has to be a file name, such as plan.md");
    }
    Ok(())
}

fn word_ok(s: &str) -> Result<()> {
    if s.is_empty() || !s.starts_with(char::is_alphanumeric) {
        bail!("it has to be a word");
    }
    Ok(())
}

fn template_ok(s: &str) -> Result<()> {
    for part in s.split('{').skip(1) {
        let name = part.split_once('}').map_or("", |(n, _)| n);
        if !["ticket", "title", "done", "next", "pr"].contains(&name) {
            bail!("use {{ticket}}, {{title}}, {{done}}, {{next}} or {{pr}} inside the brackets");
        }
    }
    Ok(())
}

/// Puts each value in place of its name.
pub fn fill_in(template: &str, values: &[(&str, &str)]) -> String {
    let mut out = String::new();
    let mut rest = template;
    // In one pass, so a title with brackets in it can't be taken for a name.
    while let Some((before, after)) = rest.split_once('{') {
        out += before;
        let (name, end) = after.split_once('}').unwrap_or((after, ""));
        out += values.iter().find(|(n, _)| *n == name).map_or("", |(_, v)| v);
        rest = end;
    }
    (out + rest).trim().into()
}

/// Splits options as a shell would, minding quotes. `None` if one isn't closed.
pub fn split_options(s: &str) -> Option<Vec<String>> {
    let (mut words, mut word, mut quote) = (vec![], None::<String>, None);
    for c in s.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => word.get_or_insert_default().push(c),
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            None if c.is_whitespace() => words.extend(word.take()),
            None => word.get_or_insert_default().push(c),
        }
    }
    words.extend(word);
    quote.is_none().then_some(words)
}

/// Sessions named and coloured by the command they ran.
#[derive(Clone, Debug, PartialEq)]
pub struct Type {
    /// Its name in the file.
    pub key: String,
    pub name: String,
    pub colour: String,
    /// Without the slash. The first one is what a new session runs.
    pub commands: Vec<String>,
}

/// Kept apart from the colours that mean something: amber is asking, blue is working, green and red are good and bad.
pub const COLOURS: [(&str, u32); 8] = [
    ("purple", 0xc9a6f5),
    ("cyan", 0x5fd7e0),
    ("pink", 0xff9fb2),
    ("yellow", 0xe5d58a),
    ("lime", 0xc3dd7c),
    ("violet", 0xa9b1f0),
    ("sand", 0xd9bfa3),
    ("grey", 0xb9bec9),
];

pub fn colour(name: &str) -> Option<u32> {
    let own = name.strip_prefix('#').filter(|h| h.len() == 6 && h.is_ascii()).and_then(|h| u32::from_str_radix(h, 16).ok());
    own.or_else(|| COLOURS.iter().find(|(n, _)| *n == name).map(|(_, c)| *c))
}

fn command_ok(c: &str) -> bool {
    !c.is_empty() && c.chars().all(|c| c.is_alphanumeric() || "-_:.".contains(c))
}

/// The first three are always there, as they're the stages a ticket goes through.
pub const STAGES: usize = 3;
const MOST_TYPES: usize = 30;

fn first_types() -> Vec<Type> {
    let t = |key: &str, name: &str, colour: &str, command: &str| Type { key: key.into(), name: name.into(), colour: colour.into(), commands: vec![command.into()] };
    vec![t("research", "Research", "purple", "cs-research"), t("plan", "Plan", "cyan", "cs-plan"), t("implement", "Implement", "pink", "cs-implement")]
}

/// Part of a type, as one file has it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Part {
    Name,
    Colour,
    Commands,
}

/// What one file says.
#[derive(Clone, Default)]
struct Layer {
    file: Option<PathBuf>,
    changed: Option<SystemTime>,
    values: HashMap<Id, String>,
    types: Vec<(String, Vec<(Part, String)>)>,
    /// What environments are made of. Only a repository's file has this, as another one's would be different.
    aws: Config,
    /// Which AWS profile to use, by repository. Only yours has these.
    profiles: HashMap<String, String>,
    /// Why it couldn't be read. Nothing is saved to it until that's put right.
    broken: Option<String>,
    problems: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum From {
    Default,
    Mine,
    Repo,
    /// The repository sets it, but you haven't agreed.
    NotAgreed,
    /// Set for this run, by this option.
    Option(&'static str),
}

#[derive(Clone, Default)]
pub struct Settings {
    mine: Layer,
    repo: Layer,
    forced: HashMap<Id, (&'static str, &'static str)>,
    types: Vec<Type>,
    /// What you said to the repository's commands, and what they were.
    agreed: Option<(bool, String)>,
    agreed_file: Option<PathBuf>,
    root: PathBuf,
}

impl Settings {
    /// With nothing changed, kept only in memory.
    fn plain() -> Self {
        Self { types: first_types(), ..Self::default() }
    }

    pub fn load(mine: Option<PathBuf>, root: &Path, agreed: Option<PathBuf>) -> Self {
        let mut s = Self::plain();
        s.mine.file = mine;
        s.repo.file = Some(root.join(".coded.toml"));
        (s.agreed_file, s.root) = (agreed, root.into());
        s.read_again();
        s
    }

    fn read_again(&mut self) {
        self.mine = Layer::read(self.mine.file.take());
        self.repo = Layer::read(self.repo.file.take());
        for (id, _) in self.repo.values.clone() {
            if id.spec().who == Who::Me {
                self.repo.values.remove(&id);
                self.repo.problems.push(format!("ignored {}.{}, as only you can set it", id.spec().key.0, id.spec().key.1));
            }
        }
        let said = self.agreed_file.as_ref().and_then(|f| std::fs::read(f).ok());
        let said = said.and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok());
        self.agreed = said.and_then(|v| {
            let v = &v[self.root.to_string_lossy().as_ref()];
            Some((v["yes"].as_bool()?, v["to"].as_str()?.to_string()))
        });
        self.work_out_types();
    }

    /// Reads the files again if either has changed, and says whether it did.
    pub fn refresh(&mut self) -> bool {
        let same = |l: &Layer| l.changed == l.file.as_deref().and_then(modified);
        if same(&self.mine) && same(&self.repo) {
            return false;
        }
        self.read_again();
        true
    }

    fn work_out_types(&mut self) {
        let mut all = first_types();
        for (key, parts) in self.repo.types.iter().chain(&self.mine.types) {
            let at = all.iter().position(|t| t.key == *key).unwrap_or_else(|| {
                all.push(Type { key: key.clone(), name: capital(key), colour: "grey".into(), commands: vec![] });
                all.len() - 1
            });
            for (part, v) in parts {
                match part {
                    Part::Name => all[at].name = v.clone(),
                    Part::Colour => all[at].colour = v.clone(),
                    Part::Commands => all[at].commands = v.split_whitespace().map(String::from).collect(),
                }
            }
        }
        all.truncate(MOST_TYPES);
        self.types = all;
    }

    pub fn types(&self) -> &[Type] {
        &self.types
    }

    pub fn text(&self, id: Id) -> String {
        if let Some((v, _)) = self.forced.get(&id) {
            return v.to_string();
        }
        self.mine.values.get(&id).or_else(|| self.from_repo(id)).cloned().unwrap_or_else(|| self.usual(id))
    }

    /// What it would be if you hadn't set it.
    pub fn without_mine(&self, id: Id) -> String {
        self.from_repo(id).cloned().unwrap_or_else(|| self.usual(id))
    }

    pub fn on(&self, id: Id) -> bool {
        self.text(id) == ON
    }

    pub fn is(&self, id: Id, what: &str) -> bool {
        self.text(id) == what
    }

    pub fn usual(&self, id: Id) -> String {
        // These follow the session types until you say otherwise.
        let command = |t: usize| self.types[t].commands.first().map_or(String::new(), |c| format!("/{c} {{ticket}}"));
        match id {
            Id::NextPlan => command(1),
            Id::NextBuild => command(2),
            _ => id.spec().default.into(),
        }
    }

    fn from_repo(&self, id: Id) -> Option<&String> {
        self.repo.values.get(&id).filter(|_| id.spec().who != Who::IfAgreed || self.has_agreed())
    }

    pub fn from(&self, id: Id) -> From {
        if let Some((_, option)) = self.forced.get(&id) {
            From::Option(option)
        } else if self.mine.values.contains_key(&id) {
            From::Mine
        } else if self.from_repo(id).is_some() {
            From::Repo
        } else if self.repo.values.contains_key(&id) {
            From::NotAgreed
        } else {
            From::Default
        }
    }

    pub fn type_from(&self, t: usize) -> From {
        let has = |l: &Layer| self.types.get(t).is_some_and(|t| l.types.iter().any(|(k, _)| *k == t.key));
        if has(&self.mine) { From::Mine } else if has(&self.repo) { From::Repo } else { From::Default }
    }

    /// What an environment is made of.
    pub fn aws(&self) -> &Config {
        &self.repo.aws
    }

    /// The AWS profile you picked for this repository.
    pub fn profile(&self) -> Option<&str> {
        self.mine.profiles.get(self.root.to_string_lossy().as_ref()).map(String::as_str)
    }

    pub fn set_profile(&mut self, to: &str) -> Result<()> {
        if to.is_empty() || to.starts_with('-') || to.chars().any(char::is_control) {
            bail!("{to} can't be a profile");
        }
        let root = self.root.to_string_lossy().into_owned();
        self.edit(false, |doc| put(doc, &["aws", "profiles", &root], Some(value(to))))?;
        if self.edit_in_memory(false) {
            self.mine.profiles.insert(root, to.into());
        }
        Ok(())
    }

    /// Changes, adds or takes out one part of an environment, keeping its place in the list.
    pub fn set_part(&mut self, at: Option<usize>, to: Option<EnvPart>) -> Result<()> {
        if let Some(p) = &to {
            envs::title_ok(&p.name)?;
            envs::pattern_ok(&p.names)?;
            if !p.logs.is_empty() {
                envs::pattern_ok(&p.logs)?;
            }
            envs::only_ok(&p.only)?;
            if ["name", "leave_out"].contains(&p.name.as_str()) {
                bail!("\"{}\" means something else in the file, so call it something different", p.name);
            }
            if self.aws().parts.iter().enumerate().any(|(i, o)| Some(i) != at && o.name.eq_ignore_ascii_case(&p.name)) {
                bail!("there's already one called {}", p.name);
            }
        }
        let old = at.and_then(|i| self.aws().parts.get(i)).map(|p| p.name.clone());
        let new = to.map(|p| (p.name.clone(), part_item(&p)));
        let renamed = old.clone().zip(new.as_ref().map(|n| n.0.clone())).filter(|(a, b)| a != b);
        self.edit(true, |doc| {
            replace(doc, "parts", old.as_deref(), new);
            // What was set by hand goes by the part's name.
            if let (Some((from, to)), Some(all)) = (renamed, doc.get_mut("aws").and_then(|a| a.get_mut("envs")).and_then(Item::as_table_like_mut)) {
                for (_, e) in all.iter_mut() {
                    if let Some(e) = e.as_table_like_mut()
                        && let Some(v) = e.remove(&from)
                    {
                        e.insert(&to, v);
                    }
                }
            }
        })
    }

    pub fn set_group(&mut self, at: Option<usize>, to: Option<Group>) -> Result<()> {
        if let Some(g) = &to {
            envs::title_ok(&g.name)?;
            envs::groups_ok(&g.envs)?;
            if self.aws().groups.iter().enumerate().any(|(i, o)| Some(i) != at && o.name.eq_ignore_ascii_case(&g.name)) {
                bail!("there's already one called {}", g.name);
            }
        }
        let old = at.and_then(|i| self.aws().groups.get(i)).map(|g| g.name.clone());
        let new = to.map(|g| (g.name.clone(), group_item(&g)));
        self.edit(true, |doc| replace(doc, "groups", old.as_deref(), new))
    }

    /// What's set by hand for one environment. If that's nothing, it's taken out.
    pub fn set_own(&mut self, to: Own) -> Result<()> {
        if let Some(n) = &to.name {
            envs::title_ok(n)?;
        }
        for name in to.parts.iter().filter_map(|p| p.1.as_ref()) {
            envs::thing_ok(name)?;
        }
        let old = self.aws().own.iter().find(|o| o.key.eq_ignore_ascii_case(&to.key)).map(|o| o.key.clone());
        let nothing = Own { key: to.key.clone(), ..Own::default() } == to;
        let mut t = Table::new();
        if let Some(n) = &to.name {
            t.insert("name", value(n));
        }
        for (part, name) in &to.parts {
            t.insert(part, name.as_ref().map_or(value(false), value));
        }
        if to.skip {
            t.insert("leave_out", value(true));
        }
        let new = (!nothing).then(|| (old.clone().unwrap_or(to.key), Item::Table(t)));
        self.edit(true, |doc| replace(doc, "envs", old.as_deref(), new))
    }

    /// Everything at once, for a repository that has none.
    pub fn set_aws(&mut self, parts: &[EnvPart], groups: &[Group]) -> Result<()> {
        self.edit(true, |doc| {
            for p in parts {
                replace(doc, "parts", None, Some((p.name.clone(), part_item(p))));
            }
            for g in groups {
                replace(doc, "groups", None, Some((g.name.clone(), group_item(g))));
            }
        })
    }

    /// How many of yours are different from the defaults.
    pub fn changed(&self, s: Section) -> usize {
        match s {
            Section::Types => (0..self.types.len()).filter(|t| self.type_from(*t) == From::Mine).count(),
            _ => ALL.iter().filter(|x| x.section == s && self.mine.values.contains_key(&x.id)).count(),
        }
    }

    /// For this run only, from an option on the command line.
    pub fn force(&mut self, id: Id, on: bool, option: &'static str) {
        self.forced.insert(id, (if on { ON } else { OFF }, option));
    }

    /// The commands the repository would have Claude run, which need your agreement.
    pub fn asks(&self) -> Vec<(Id, &str)> {
        let set = ALL.iter().filter(|s| s.who == Who::IfAgreed);
        set.filter_map(|s| Some((s.id, self.repo.values.get(&s.id)?.as_str()))).collect()
    }

    fn asked_for(&self) -> String {
        self.asks().iter().map(|(id, v)| format!("{}.{} = {v}\n", id.spec().key.0, id.spec().key.1)).collect()
    }

    fn has_agreed(&self) -> bool {
        self.agreed.as_ref().is_some_and(|(yes, to)| *yes && *to == self.asked_for())
    }

    /// The repository has commands you haven't said yes or no to.
    pub fn needs_answer(&self) -> bool {
        let to = self.asked_for();
        !to.is_empty() && self.agreed.as_ref().is_none_or(|(_, t)| *t != to)
    }

    pub fn answer(&mut self, yes: bool) -> Result<()> {
        self.agreed = Some((yes, self.asked_for()));
        let Some(f) = &self.agreed_file else { return Ok(()) };
        let mut all = std::fs::read(f).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()).filter(|v| v.is_object()).unwrap_or(serde_json::json!({}));
        all[self.root.to_string_lossy().as_ref()] = serde_json::json!({"yes": yes, "to": self.asked_for()});
        write(f, &all.to_string())
    }

    /// Anything in the files that couldn't be used.
    pub fn problem(&self) -> Option<String> {
        [&self.mine, &self.repo].into_iter().find_map(|l| {
            let name = l.file.as_ref()?.file_name()?.to_string_lossy().into_owned();
            l.broken.as_ref().or(l.problems.first()).map(|p| format!("{name}: {p}"))
        })
    }

    pub fn mine_file(&self) -> Option<&Path> {
        self.mine.file.as_deref()
    }

    /// Changes a setting, or takes it out. Only this one is touched, so your comments and layout stay.
    pub fn set(&mut self, id: Id, to: Option<&str>, in_repo: bool) -> Result<()> {
        let spec = id.spec();
        if let Some(v) = to {
            check(spec, v)?;
        }
        if in_repo && spec.who == Who::Me {
            bail!("Only you can set this one, so it isn't kept with the repository");
        }
        // Agreeing to the rest first, so that changing one here doesn't quietly agree to someone else's.
        if in_repo && spec.who == Who::IfAgreed && self.needs_answer() {
            bail!("Say yes or no to the repository's own commands first");
        }
        let refused = !self.asks().is_empty() && !self.has_agreed();
        let (table, name) = spec.key;
        let item = to.map(|v| match spec.how {
            How::Switch => value(v == ON),
            _ => value(v),
        });
        self.edit(in_repo, |doc| put(doc, &[table, name], item))?;
        if to.is_none() || self.edit_in_memory(in_repo) {
            let layer = if in_repo { &mut self.repo } else { &mut self.mine };
            match to {
                Some(v) => layer.values.insert(id, v.into()),
                None => layer.values.remove(&id),
            };
        }
        // You wrote it, so there's nothing to ask you.
        if in_repo && spec.who == Who::IfAgreed && !refused {
            self.answer(true)?;
        }
        Ok(())
    }

    fn edit_in_memory(&self, in_repo: bool) -> bool {
        if in_repo { self.repo.file.is_none() } else { self.mine.file.is_none() }
    }

    pub fn set_type(&mut self, t: usize, part: Part, to: &str, in_repo: bool) -> Result<()> {
        let to = to.trim();
        match part {
            Part::Name if to.is_empty() => bail!("It needs a name"),
            Part::Colour if colour(to).is_none() => bail!("{to} isn't a colour"),
            _ => {}
        }
        let commands: Vec<String> = to.split([' ', ',']).map(|c| c.trim_start_matches('/')).filter(|c| !c.is_empty()).map(String::from).collect();
        if part == Part::Commands {
            if let Some(bad) = commands.iter().find(|c| !command_ok(c)) {
                bail!("/{bad} can't be a command. They look like /plan");
            }
            if let Some((c, other)) = commands.iter().find_map(|c| Some((c, self.types.iter().enumerate().find(|(i, o)| *i != t && o.commands.contains(c))?.1))) {
                bail!("/{c} already belongs to {}", other.name);
            }
        }
        let key = self.types.get(t).context("There's no such type")?.key.clone();
        let (name, item) = match part {
            Part::Name => ("name", value(to)),
            Part::Colour => ("colour", value(to)),
            Part::Commands => ("commands", value(commands.iter().map(String::as_str).collect::<Array>())),
        };
        self.edit(in_repo, |doc| put(doc, &["types", &key, name], Some(item)))?;
        if self.edit_in_memory(in_repo) {
            let v = if part == Part::Commands { commands.join(" ") } else { to.to_string() };
            let layer = if in_repo { &mut self.repo } else { &mut self.mine };
            let at = layer.types.iter().position(|(k, _)| *k == key).unwrap_or_else(|| {
                layer.types.push((key, vec![]));
                layer.types.len() - 1
            });
            layer.types[at].1.retain(|(p, _)| *p != part);
            layer.types[at].1.push((part, v));
        }
        self.work_out_types();
        Ok(())
    }

    /// Adds one and says where it is.
    pub fn add_type(&mut self, name: &str, in_repo: bool) -> Result<usize> {
        let name = name.trim();
        let slug: String = name.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
        let slug = slug.trim_matches('-').to_string();
        if slug.is_empty() {
            bail!("It needs a name");
        }
        if self.types.iter().any(|t| t.key == slug || t.name.eq_ignore_ascii_case(name)) {
            bail!("There's already one called {name}");
        }
        if self.types.len() >= MOST_TYPES {
            bail!("That's as many as there can be");
        }
        let free = COLOURS.iter().find(|(c, _)| !self.types.iter().any(|t| t.colour == *c)).map_or("grey", |c| c.0);
        self.types.push(Type { key: slug.clone(), name: name.into(), colour: free.into(), commands: vec![] });
        let at = self.types.len() - 1;
        self.set_type(at, Part::Name, name, in_repo)?;
        let at = self.types.iter().position(|t| t.key == slug).context("It couldn't be added")?;
        self.set_type(at, Part::Colour, free, in_repo)?;
        self.types.iter().position(|t| t.key == slug).context("It couldn't be added")
    }

    /// Puts a type back as it was, which for one you added means it goes.
    pub fn reset_type(&mut self, t: usize, in_repo: bool) -> Result<()> {
        let Some(key) = self.types.get(t).map(|t| t.key.clone()) else { return Ok(()) };
        self.edit(in_repo, |doc| put(doc, &["types", &key], None))?;
        let layer = if in_repo { &mut self.repo } else { &mut self.mine };
        layer.types.retain(|(k, _)| *k != key);
        self.work_out_types();
        Ok(())
    }

    fn edit(&mut self, in_repo: bool, change: impl FnOnce(&mut DocumentMut)) -> Result<()> {
        let layer = if in_repo { &mut self.repo } else { &mut self.mine };
        let Some(file) = layer.file.clone() else { return Ok(()) };
        let text = match std::fs::read_to_string(&file) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => bail!("Couldn't read {}: {e}", file.display()),
        };
        let mut doc: DocumentMut = text.parse().ok().with_context(|| format!("{} has a mistake in it, so nothing was saved. Put that right first", file.display()))?;
        change(&mut doc);
        write(&file, &doc.to_string())?;
        self.read_again();
        Ok(())
    }
}

fn check(spec: &Spec, v: &str) -> Result<()> {
    if v.chars().any(char::is_control) {
        bail!("it has to be on one line");
    }
    match spec.how {
        How::Switch if v != ON && v != OFF => bail!("it has to be true or false"),
        How::Choice(all) if !all.contains(&v) => bail!("it has to be one of: {}", all.join(", ")),
        How::Text(ok) => ok(v),
        _ => Ok(()),
    }
}

fn put(doc: &mut DocumentMut, path: &[&str], item: Option<Item>) {
    let (name, tables) = path.split_last().expect("a setting has a name");
    let mut at: &mut dyn toml_edit::TableLike = doc.as_table_mut();
    for (i, t) in tables.iter().enumerate() {
        if item.is_none() && at.get(t).is_none() {
            return;
        }
        let next = at.entry(t).or_insert_with(|| {
            let mut new = Table::new();
            // "[types]" says nothing by itself.
            new.set_implicit(i + 1 < tables.len());
            Item::Table(new)
        });
        if !next.is_table_like() {
            *next = Item::Table(Table::new());
        }
        at = next.as_table_like_mut().expect("it was just made one");
    }
    match item {
        // Keeps a comment that's beside the old value.
        Some(mut new) => {
            if let (Some(old), Some(v)) = (at.get(name).and_then(Item::as_value), new.as_value_mut()) {
                *v.decor_mut() = old.decor().clone();
            }
            at.insert(name, new);
        }
        None => {
            at.remove(name);
        }
    }
}

fn inline(all: &[(&str, toml_edit::Value)]) -> Item {
    let mut t = InlineTable::new();
    for (k, v) in all {
        t.insert(*k, v.clone());
    }
    value(t)
}

fn part_item(p: &EnvPart) -> Item {
    let mut all = vec![(p.kind.key(), p.names.as_str().into())];
    if !p.logs.is_empty() {
        all.push(("logs", p.logs.as_str().into()));
    }
    if !p.only.is_empty() {
        let mut only = InlineTable::new();
        for (field, is) in envs::fields(&p.only) {
            only.insert(field, is.into());
        }
        all.push(("only", toml_edit::Value::InlineTable(only)));
    }
    inline(&all)
}

fn group_item(g: &Group) -> Item {
    let mut all = vec![("envs", toml_edit::Value::Array(envs::alternatives(&g.envs).collect()))];
    if g.live {
        all.push(("live", true.into()));
    }
    inline(&all)
}

/// Puts one thing in place of another in a table under `[aws]`, without moving it. The order means something.
fn replace(doc: &mut DocumentMut, table: &str, old: Option<&str>, new: Option<(String, Item)>) {
    if new.is_none() && doc.get("aws").and_then(|a| a.get(table)).is_none() {
        return;
    }
    let aws = doc.entry("aws").or_insert_with(|| {
        let mut t = Table::new();
        t.set_implicit(true);
        Item::Table(t)
    });
    let Some(aws) = aws.as_table_like_mut() else { return };
    let all = aws.entry(table).or_insert_with(|| Item::Table(Table::new()));
    let Some(t) = all.as_table_like_mut() else { return };
    let before: Vec<(String, Item)> = t.iter().map(|(k, v)| (k.to_string(), v.clone())).collect();
    let keys: Vec<toml_edit::Key> = before.iter().filter_map(|(k, _)| t.key(k).cloned()).collect();
    let mut new = new;
    let mut after = vec![];
    for ((k, v), key) in before.iter().cloned().zip(keys) {
        if Some(k.as_str()) != old {
            after.push((key, v));
        } else if let Some((name, item)) = new.take() {
            // Comments above it stay.
            after.push((toml_edit::Key::new(name).with_leaf_decor(key.leaf_decor().clone()), item));
        }
    }
    after.extend(new.map(|(name, item)| (toml_edit::Key::new(name), item)));
    let sub = !after.is_empty() && after.iter().all(|(_, v)| v.is_table());
    let refill = |t: &mut dyn TableLike| {
        before.iter().for_each(|(k, _)| drop(t.remove(k)));
        for (k, v) in after {
            t.entry_format(&k).or_insert(v);
        }
    };
    match all {
        Item::Table(t) => {
            refill(t);
            // "[aws.envs]" says nothing by itself.
            t.set_implicit(sub);
        }
        other => {
            if let Some(t) = other.as_table_like_mut() {
                refill(t);
            }
        }
    }
}

fn modified(f: &Path) -> Option<SystemTime> {
    std::fs::metadata(f).ok()?.modified().ok()
}

/// In one go, so nobody reads half of it. Follows a link, for settings kept in a dotfiles repository.
fn write(file: &Path, text: &str) -> Result<()> {
    let file = file.canonicalize().unwrap_or(file.into());
    let failed = || format!("Couldn't save {}", file.display());
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder).with_context(failed)?;
    }
    let part = file.with_extension(format!("{}.part", std::process::id()));
    std::fs::write(&part, text).with_context(failed)?;
    if let Ok(m) = std::fs::metadata(&file) {
        let _ = std::fs::set_permissions(&part, m.permissions());
    }
    std::fs::rename(&part, &file).with_context(failed)
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

impl Layer {
    fn read(file: Option<PathBuf>) -> Self {
        let mut l = Layer { changed: file.as_deref().and_then(modified), file, ..Self::default() };
        let Some(text) = l.file.as_ref().and_then(|f| std::fs::read_to_string(f).ok()) else { return l };
        match text.parse::<DocumentMut>() {
            Ok(doc) => l.take(&doc),
            Err(e) => {
                let line = e.span().map_or(1, |s| text[..s.start.min(text.len())].matches('\n').count() + 1);
                l.broken = Some(format!("there's a mistake on line {line}, so none of it is used"));
            }
        }
        l
    }

    fn take(&mut self, doc: &DocumentMut) {
        for spec in &ALL {
            let (table, name) = spec.key;
            let Some(v) = doc.get(table).and_then(|t| t.get(name)) else { continue };
            let said = match spec.how {
                How::Switch => v.as_bool().map(|b| if b { ON } else { OFF }.to_string()),
                _ => v.as_str().map(|s| s.trim().to_string()),
            };
            let ok = said.context("it's the wrong sort of value").and_then(|s| check(spec, &s).map(|_| s));
            match ok {
                Ok(s) => drop(self.values.insert(spec.id, s)),
                Err(e) => self.problems.push(format!("{table}.{name} isn't used: {e}")),
            }
        }
        for (key, t) in doc.get("types").and_then(Item::as_table_like).into_iter().flat_map(|t| t.iter()) {
            let mut parts = vec![];
            let text = |k: &str| t.get(k).and_then(Item::as_str).map(|s| s.trim().to_string());
            if let Some(n) = text("name").filter(|n| !n.is_empty() && !n.chars().any(char::is_control)) {
                parts.push((Part::Name, n));
            }
            match text("colour") {
                Some(c) if colour(&c).is_some() => parts.push((Part::Colour, c)),
                Some(c) => self.problems.push(format!("types.{key} has no colour called {c}")),
                None => {}
            }
            if let Some(all) = t.get("commands").and_then(Item::as_array) {
                let all: Vec<&str> = all.iter().filter_map(|c| c.as_str()).map(|c| c.trim_start_matches('/')).collect();
                if let Some(bad) = all.iter().find(|c| !command_ok(c)) {
                    self.problems.push(format!("types.{key} has a command that can't be one: {bad}"));
                }
                parts.push((Part::Commands, all.into_iter().filter(|c| command_ok(c)).collect::<Vec<_>>().join(" ")));
            }
            self.types.push((key.into(), parts));
        }
        if let Some(aws) = doc.get("aws").and_then(Item::as_table_like) {
            self.take_aws(aws);
        }
    }

    fn take_aws(&mut self, aws: &dyn TableLike) {
        let under = |t: &str| aws.get(t).and_then(Item::as_table_like).into_iter().flat_map(|t| t.iter());
        for (root, name) in under("profiles") {
            if let Some(n) = name.as_str().filter(|n| !n.is_empty() && !n.starts_with('-')) {
                self.profiles.insert(root.into(), n.into());
            }
        }
        for (name, t) in under("parts") {
            let text = |k: &str| t.get(k).and_then(Item::as_str).map(|s| s.trim().to_string());
            let found = Kind::ALL.into_iter().find_map(|k| Some((k, text(k.key())?)));
            let logs = text("logs").unwrap_or_default();
            // Anything that isn't text is kept as it is, so it's refused rather than left out: it's there to hold lines back.
            let only = t.get("only").map_or(String::new(), |o| match o.as_table_like() {
                Some(t) => t.iter().map(|(f, v)| format!("{f}={}", v.as_str().unwrap_or(""))).collect::<Vec<_>>().join(", "),
                None => "?".into(),
            });
            let part = found.context("it needs one of beanstalk, ecs, lambda or database").and_then(|(kind, names)| {
                envs::title_ok(name)?;
                envs::pattern_ok(&names)?;
                if !logs.is_empty() {
                    envs::pattern_ok(&logs)?;
                }
                envs::only_ok(&only)?;
                Ok(EnvPart { name: name.into(), kind, names, logs, only })
            });
            match part {
                Ok(p) => self.aws.parts.push(p),
                Err(e) => self.problems.push(format!("aws.parts.{name} isn't used: {e}")),
            }
        }
        for (name, t) in under("groups") {
            let envs = t.get("envs").map(|e| match e.as_array() {
                Some(a) => a.iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(", "),
                None => e.as_str().unwrap_or("").to_string(),
            });
            let envs = envs.unwrap_or_default();
            // Better to take one for live than to miss that it is.
            let live = t.get("live").is_some_and(|l| l.as_bool() != Some(false));
            match envs::groups_ok(&envs).and_then(|_| envs::title_ok(name)) {
                Ok(()) => self.aws.groups.push(Group { name: name.into(), envs, live }),
                Err(e) => self.problems.push(format!("aws.groups.{name} isn't used: {e}")),
            }
        }
        for (key, t) in under("envs") {
            let Some(t) = t.as_table_like() else { continue };
            let mut own = Own { key: key.into(), ..Own::default() };
            for (k, v) in t.iter() {
                match (k, v.as_str(), v.as_bool()) {
                    ("name", Some(n), _) if envs::title_ok(n).is_ok() => own.name = Some(n.trim().into()),
                    ("leave_out", _, Some(b)) => own.skip = b,
                    (_, Some(n), _) if envs::thing_ok(n).is_ok() => own.parts.push((k.into(), Some(n.into()))),
                    (_, _, Some(false)) => own.parts.push((k.into(), None)),
                    _ => self.problems.push(format!("aws.envs.{key}.{k} isn't used")),
                }
            }
            self.aws.own.push(own);
        }
    }
}

#[cfg(not(test))]
static NOW: std::sync::LazyLock<std::sync::RwLock<Arc<Settings>>> = std::sync::LazyLock::new(|| std::sync::RwLock::new(Arc::new(Settings::plain())));
// Each test runs in its own thread, and mustn't change what the others see.
#[cfg(test)]
thread_local!(static NOW: std::cell::RefCell<Arc<Settings>> = std::cell::RefCell::new(Arc::new(Settings::plain())));

/// The settings as they are now, from any thread.
pub fn get() -> Arc<Settings> {
    #[cfg(not(test))]
    return NOW.read().unwrap_or_else(|e| e.into_inner()).clone();
    #[cfg(test)]
    NOW.with(|n| n.borrow().clone())
}

pub fn put_in_use(s: Settings) {
    #[cfg(not(test))]
    {
        *NOW.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(s);
    }
    #[cfg(test)]
    NOW.with(|n| *n.borrow_mut() = Arc::new(s));
}

/// The key that comes before the others, such as "Ctrl-G".
pub fn prefix() -> String {
    get().text(Id::Prefix)
}

/// Reads yours and the repository's.
pub fn load(root: &Path) -> Settings {
    let home = |var: &str, or: &str| std::env::var_os(var).filter(|v| !v.is_empty()).map(PathBuf::from).or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(or)));
    let mine = home("XDG_CONFIG_HOME", ".config").map(|d| d.join("coded/settings.toml"));
    let agreed = home("XDG_STATE_HOME", ".local/state").map(|d| d.join("coded/agreed.json"));
    Settings::load(mine, root, agreed)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn folder(name: &str) -> Folder {
        let dir = std::env::temp_dir().join(format!("coded-settings-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("repo")).unwrap();
        Folder(dir)
    }

    fn load(f: &Folder) -> Settings {
        Settings::load(Some(f.0.join("config/settings.toml")), &f.0.join("repo"), Some(f.0.join("state/agreed.json")))
    }

    #[test]
    fn every_setting_is_described_once_and_has_a_default_that_works() {
        let mut keys = std::collections::HashSet::new();
        for (i, s) in ALL.iter().enumerate() {
            assert_eq!(s.id as usize, i, "{} is out of order", s.label);
            assert!(keys.insert(s.key));
            check(s, &Settings::plain().usual(s.id)).unwrap();
        }
    }

    #[test]
    fn the_settings_page_in_the_docs_lists_every_setting() {
        let page = include_str!("../docs/settings.md");
        for s in &ALL {
            let label = if s.section == Section::Next { format!("when a ticket is {}", s.label) } else { s.label.into() };
            assert!(page.contains(&format!("| `{}` | {label} |", s.key.1)), "docs/settings.md doesn't have {}", s.label);
        }
    }

    #[test]
    fn saves_one_setting_and_leaves_the_rest_of_the_file_alone() {
        let f = folder("save");
        let mut s = load(&f);
        assert_eq!((s.text(Id::Folder).as_str(), s.from(Id::Folder)), ("docs/work", From::Default));
        s.set(Id::Folder, Some("docs/tickets"), false).unwrap();
        let file = f.0.join("config/settings.toml");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "[tickets]\nfolder = \"docs/tickets\"\n");
        std::fs::write(&file, "# Mine\n[tickets]\nfolder = \"a\" # why\nlater = 1\n").unwrap();
        s.set(Id::Folder, Some("b"), false).unwrap();
        s.set(Id::Chrome, Some("off"), false).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "# Mine\n[tickets]\nfolder = \"b\" # why\nlater = 1\n\n[general]\nchrome = false\n");
        s.set(Id::Folder, None, false).unwrap();
        assert_eq!((load(&f).text(Id::Folder).as_str(), load(&f).on(Id::Chrome)), ("docs/work", false));
        // A file with a mistake isn't written over.
        std::fs::write(&file, "[tickets\nfolder = 1").unwrap();
        assert!(s.set(Id::Chrome, Some("on"), false).is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "[tickets\nfolder = 1");
        assert!(load(&f).problem().unwrap().contains("line 1"));
    }

    #[test]
    fn keeps_what_environments_are_made_of_in_order() {
        let f = folder("aws");
        let shared = f.0.join("repo/.coded.toml");
        std::fs::write(&shared, "# Ours\n[aws]\nregion = \"eu-west-2\"\n\n[aws.parts]\n# The site\nWeb = { beanstalk = \"shop-{env}-web\" }\nReports = { beanstalk = \"shop-{env}-reports\", logs = \"shop-{env}\", only = { Account = \"{tenant}\", App = \"Reports\" } }\nBad = { beanstalk = \"--oops\" }\n\n[aws.groups]\nTest = { envs = [\"test*\", \"qa\"] }\nCustomers = { envs = [\"*\"], live = true }\n\n[aws.envs.test1]\nname = \"Ours\"\nReports = false\n").unwrap();
        let mut s = load(&f);
        assert_eq!(s.aws().parts.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Web", "Reports"]);
        assert!(s.problem().unwrap().contains("aws.parts.Bad"));
        assert_eq!((s.aws().groups[0].envs.as_str(), s.aws().groups[1].live), ("test*, qa", true));
        assert_eq!(s.aws().own[0], Own { key: "test1".into(), name: Some("Ours".into()), parts: vec![("Reports".into(), None)], skip: false });
        // A new name keeps its place and the comment, and what was set by hand follows it.
        let web = EnvPart { name: "Site".into(), ..s.aws().parts[0].clone() };
        s.set_part(Some(0), Some(web)).unwrap();
        let reports = EnvPart { name: "Sales reports".into(), ..s.aws().parts[1].clone() };
        s.set_part(Some(1), Some(reports.clone())).unwrap();
        s.set_own(Own { key: "quay".into(), skip: true, ..Own::default() }).unwrap();
        s.set_own(Own { key: "test1".into(), ..s.aws().own[0].clone() }).unwrap();
        let text = std::fs::read_to_string(&shared).unwrap();
        assert_eq!(text, "# Ours\n[aws]\nregion = \"eu-west-2\"\n\n[aws.parts]\n# The site\nSite = { beanstalk = \"shop-{env}-web\" }\n\"Sales reports\" = { beanstalk = \"shop-{env}-reports\", logs = \"shop-{env}\", only = { Account = \"{tenant}\", App = \"Reports\" } }\nBad = { beanstalk = \"--oops\" }\n\n[aws.groups]\nTest = { envs = [\"test*\", \"qa\"] }\nCustomers = { envs = [\"*\"], live = true }\n\n[aws.envs.test1]\nname = \"Ours\"\n\"Sales reports\" = false\n\n[aws.envs.quay]\nleave_out = true\n");
        assert!(s.set_part(None, Some(reports)).is_err(), "there's one called that");
        s.set_own(Own { key: "quay".into(), ..Own::default() }).unwrap();
        s.set_part(Some(0), None).unwrap();
        s.set_group(Some(0), None).unwrap();
        assert_eq!((s.aws().own.len(), s.aws().parts.len(), s.aws().groups.len()), (1, 1, 1));
        // The profile is yours, and only for this repository.
        s.set_profile("shop-readonly").unwrap();
        assert_eq!(load(&f).profile(), Some("shop-readonly"));
        assert!(!std::fs::read_to_string(&shared).unwrap().contains("readonly"));
        std::fs::write(&shared, format!("[aws.profiles]\n\"{}\" = \"shop-admin\"\n", f.0.join("repo").display())).unwrap();
        assert_eq!(load(&f).profile(), Some("shop-readonly"));
        let other = f.0.join("other");
        assert_eq!(Settings::load(Some(f.0.join("config/settings.toml")), &other, None).profile(), None);
    }

    #[test]
    fn a_new_repository_gets_a_tidy_file() {
        let f = folder("aws-new");
        let mut s = load(&f);
        let c = envs::tests::config();
        s.set_aws(&c.parts[..2], &c.groups[1..]).unwrap();
        let text = std::fs::read_to_string(f.0.join("repo/.coded.toml")).unwrap();
        assert_eq!(text, "[aws.parts]\nWeb = { beanstalk = \"shop-{env}-web\" }\nReports = { beanstalk = \"shop-{env}-reports\" }\n\n[aws.groups]\nDemo = { envs = [\"demo*\"] }\nCustomers = { envs = [\"*\"], live = true }\n");
        assert_eq!(s.aws().parts, c.parts[..2]);
    }

    #[test]
    fn a_repository_can_set_some_things_but_only_run_commands_you_agree_to() {
        let f = folder("repo");
        let shared = f.0.join("repo/.coded.toml");
        std::fs::write(&shared, "[tickets]\nfolder = \"docs/tickets\"\n[general]\nclaude_options = \"--dangerously-skip-permissions\"\nchrome = false\n[next]\nbuild = \"/build {ticket}\"\n").unwrap();
        let mut s = load(&f);
        assert_eq!((s.text(Id::Folder).as_str(), s.from(Id::Folder)), ("docs/tickets", From::Repo));
        // Never these.
        assert_eq!((s.text(Id::Options).as_str(), s.on(Id::Chrome)), ("", true));
        // Not until you agree.
        assert_eq!((s.text(Id::NextBuild).as_str(), s.from(Id::NextBuild), s.needs_answer()), ("/cs-implement {ticket}", From::NotAgreed, true));
        assert!(s.set(Id::NextPr, Some("/pr"), true).is_err());
        s.answer(true).unwrap();
        assert_eq!((load(&f).text(Id::NextBuild).as_str(), load(&f).needs_answer()), ("/build {ticket}", false));
        // Someone changes it.
        std::fs::write(&shared, "[next]\nbuild = \"do something else\"\n").unwrap();
        assert_eq!((load(&f).text(Id::NextBuild).as_str(), load(&f).needs_answer()), ("/cs-implement {ticket}", true));
        let mut s = load(&f);
        s.answer(false).unwrap();
        assert_eq!((load(&f).from(Id::NextBuild), load(&f).needs_answer()), (From::NotAgreed, false));
        // One you write yourself doesn't agree to theirs.
        s.set(Id::NextPr, Some("/pr"), true).unwrap();
        assert_eq!((load(&f).from(Id::NextBuild), load(&f).needs_answer()), (From::NotAgreed, true));
        // Yours win.
        s.set(Id::NextBuild, Some("/mine {ticket}"), false).unwrap();
        assert_eq!(load(&f).text(Id::NextBuild), "/mine {ticket}");
        assert!(s.set(Id::Options, Some("--model opus"), true).is_err());
    }

    #[test]
    fn your_own_commands_in_the_repository_need_no_agreeing() {
        let f = folder("own");
        let mut s = load(&f);
        s.set(Id::NextPr, Some("/pr"), true).unwrap();
        s.set(Id::Review, Some("/review {pr}"), true).unwrap();
        assert_eq!((load(&f).text(Id::NextPr).as_str(), load(&f).text(Id::Review).as_str(), load(&f).needs_answer()), ("/pr", "/review {pr}", false));
    }

    #[test]
    fn session_types_can_be_changed_added_and_removed() {
        let f = folder("types");
        let mut s = load(&f);
        s.set_type(1, Part::Commands, "/plan, cs-plan", false).unwrap();
        assert_eq!((s.types()[1].commands.join(" ").as_str(), s.text(Id::NextPlan).as_str()), ("plan cs-plan", "/plan {ticket}"));
        let at = s.add_type("Code review", false).unwrap();
        s.set_type(at, Part::Commands, "code-review", false).unwrap();
        assert!(s.set_type(at, Part::Commands, "/plan", false).unwrap_err().to_string().contains("belongs to Plan"));
        assert!(s.set_type(at, Part::Commands, "rm -rf /;", false).is_err());
        assert!(s.add_type("plan", false).is_err());
        let again = load(&f);
        assert_eq!((again.types().len(), again.types()[3].name.as_str(), again.types()[3].colour.as_str()), (4, "Code review", "yellow"));
        assert!(!std::fs::read_to_string(f.0.join("config/settings.toml")).unwrap().contains("[types]\n"));
        s.reset_type(at, false).unwrap();
        s.reset_type(1, false).unwrap();
        assert_eq!(load(&f).types(), first_types());
        // A type with no commands has no next step.
        s.set_type(2, Part::Commands, "", false).unwrap();
        assert_eq!(load(&f).text(Id::NextBuild), "");
    }

    #[test]
    fn refuses_values_that_would_break_things() {
        let mut s = Settings::plain();
        for (id, bad) in [(Id::Folder, "../elsewhere"), (Id::Folder, "/etc"), (Id::Folder, ""), (Id::PlanFile, "a/b.md"), (Id::NextPr, "/pr {tikcet}"), (Id::Options, "--x \"open"), (Id::Options, "-- hi"), (Id::Format, "x"), (Id::NextPr, "a\nb")] {
            assert!(s.set(id, Some(bad), false).is_err(), "{bad}");
        }
        s.set(Id::Folder, Some("tickets"), false).unwrap();
        assert_eq!(s.text(Id::Folder), "tickets");
        s.force(Id::Alerts, false, "--no-alerts");
        assert_eq!((s.on(Id::Alerts), s.from(Id::Alerts)), (false, From::Option("--no-alerts")));
    }

    #[test]
    fn notices_when_a_file_changes() {
        let f = folder("notice");
        let mut s = load(&f);
        assert!(!s.refresh());
        std::fs::write(f.0.join("repo/.coded.toml"), "[tickets]\ntrack = false\n").unwrap();
        assert!(s.refresh() && !s.on(Id::Track) && !s.refresh());
    }

    #[test]
    fn splits_options_and_fills_in_names() {
        assert_eq!(split_options("--a 'b c'  --d=\"e f\" ''").unwrap(), ["--a", "b c", "--d=e f", ""]);
        assert_eq!(fill_in("{title} for {ticket}{nope}!", &[("title", "A {ticket}"), ("ticket", "214")]), "A {ticket} for 214!");
    }
}
