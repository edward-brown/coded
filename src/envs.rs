//! Working out which things in AWS make up which environment, from their names.
//!
//! A repository says what an environment is made of in `.coded.toml`, as patterns such as `shop-{env}-web`.
//! Nothing here talks to AWS.
use anyhow::{Result, bail};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    Beanstalk,
    Ecs,
    Lambda,
    Database,
}

impl Kind {
    pub const ALL: [Kind; 4] = [Kind::Beanstalk, Kind::Ecs, Kind::Lambda, Kind::Database];

    /// Its name in the file.
    pub fn key(self) -> &'static str {
        match self {
            Kind::Beanstalk => "beanstalk",
            Kind::Ecs => "ecs",
            Kind::Lambda => "lambda",
            Kind::Database => "database",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Kind::Beanstalk => "Beanstalk",
            Kind::Ecs => "ECS service",
            Kind::Lambda => "Lambda",
            Kind::Database => "Database",
        }
    }

    /// What to call a part whose pattern says nothing about it.
    fn plain(self) -> &'static str {
        match self {
            Kind::Beanstalk => "Web",
            Kind::Ecs => "Service",
            Kind::Lambda => "Function",
            Kind::Database => "Database",
        }
    }
}

/// One of the things an environment is made of.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub name: String,
    pub kind: Kind,
    /// One or more patterns, with commas between.
    pub names: String,
    /// Its log group, if that can't be told from the thing itself.
    pub logs: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub name: String,
    /// Such as `test*`, with commas between.
    pub envs: String,
    /// Real customers use these.
    pub live: bool,
}

/// What's been said about one environment by hand.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Own {
    pub key: String,
    pub name: Option<String>,
    /// By the part's name. `None` means it hasn't got one.
    pub parts: Vec<(String, Option<String>)>,
    /// Leave it out altogether.
    pub skip: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Config {
    pub parts: Vec<Part>,
    pub groups: Vec<Group>,
    pub own: Vec<Own>,
}

/// From best to worst.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum State {
    Good,
    /// AWS doesn't say.
    Unknown,
    /// It's being changed.
    Busy,
    Warn,
    Bad,
}

/// Something in AWS.
#[derive(Clone, Debug, PartialEq)]
pub struct Thing {
    pub kind: Kind,
    pub name: String,
    pub state: State,
    /// What there is to say about its state.
    pub said: String,
    /// As AWS has it. For Beanstalk, the version label.
    pub label: String,
    /// A Beanstalk environment's id, an ECS service's cluster, or whether a database is a "cluster" or an "instance".
    pub id: String,
    pub changed: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Slot {
    /// Counted from 0 in the things that were sorted.
    Thing(usize),
    /// Nothing in AWS fits.
    Missing,
    /// It isn't meant to have one.
    NotHad,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Env {
    pub key: String,
    /// The same, with capitals as AWS has them, which matter to log groups.
    pub written: String,
    pub name: String,
    pub group: Option<usize>,
    pub live: bool,
    /// In the same order as the parts.
    pub parts: Vec<Slot>,
}

impl Env {
    pub fn missing(&self) -> bool {
        self.parts.contains(&Slot::Missing)
    }

    pub fn things<'a>(&'a self, all: &'a [Thing]) -> impl Iterator<Item = &'a Thing> {
        self.parts.iter().filter_map(|s| if let Slot::Thing(i) = s { all.get(*i) } else { None })
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sorted {
    pub envs: Vec<Env>,
    /// Things that don't belong to any of them.
    pub loose: Vec<usize>,
}

const ENV: &str = "{env}";

pub fn alternatives(all: &str) -> impl Iterator<Item = &str> {
    all.split(',').map(str::trim).filter(|p| !p.is_empty())
}

/// AWS names, and patterns for them. This also keeps them from being taken for options.
fn name_ok(s: &str) -> bool {
    !s.starts_with('-') && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_./#:".contains(c))
}

pub fn thing_ok(s: &str) -> Result<()> {
    if s.is_empty() || !name_ok(s) {
        bail!("\"{s}\" can't be a name in AWS");
    }
    Ok(())
}

pub fn pattern_ok(all: &str) -> Result<()> {
    if alternatives(all).next().is_none() {
        bail!("it needs a pattern, such as shop-{{env}}-web");
    }
    for p in alternatives(all) {
        if p.matches(ENV).count() > 1 {
            bail!("{{env}} can only be in it once");
        }
        if !name_ok(&p.replace(ENV, "x")) || p.is_empty() {
            bail!("use letters, numbers, dashes and {{env}}, such as shop-{{env}}-web");
        }
    }
    Ok(())
}

pub fn groups_ok(all: &str) -> Result<()> {
    if alternatives(all).next().is_none() || !alternatives(all).all(|p| name_ok(&p.replace('*', "x"))) {
        bail!("use names such as test1, or test* for any that start with test");
    }
    Ok(())
}

pub fn title_ok(s: &str) -> Result<()> {
    if s.trim().is_empty() || s.chars().any(char::is_control) {
        bail!("it needs a name");
    }
    Ok(())
}

/// Which environment a name is for, and how much of it the pattern spells out.
fn fits(pattern: &str, name: &str) -> Option<(String, usize)> {
    let (before, after) = pattern.split_once(ENV)?;
    let (n, b, a) = (name.to_lowercase(), before.to_lowercase(), after.to_lowercase());
    let env = n.strip_prefix(b.as_str())?.strip_suffix(a.as_str())?;
    (!env.is_empty()).then(|| (env.to_string(), before.len() + after.len()))
}

fn as_written(c: &Config, key: &str, parts: &[Slot], things: &[Thing]) -> String {
    let same = |(at, s): (usize, &Slot)| {
        let Slot::Thing(i) = s else { return None };
        let name = &things[*i].name;
        let from = name.to_lowercase().find(key).filter(|_| alternatives(&c.parts[at].names).any(|p| fits(p, name).is_some_and(|f| f.0 == key)))?;
        name.get(from..from + key.len()).map(String::from)
    };
    parts.iter().enumerate().find_map(same).unwrap_or_else(|| own(c, key).map_or(key, |o| &o.key).to_string())
}

/// Puts an environment into a pattern. Its log group, usually.
pub fn fill(pattern: &str, env: &str) -> String {
    pattern.replace(ENV, env)
}

/// Whether a name fits something like `test*`.
fn glob(pattern: &str, name: &str) -> bool {
    let (p, n) = (pattern.to_lowercase(), name.to_lowercase());
    let mut pieces = p.split('*');
    let Some(mut rest) = n.strip_prefix(pieces.next().unwrap_or("")) else { return false };
    let mut pieces: Vec<&str> = pieces.collect();
    let Some(last) = pieces.pop() else { return rest.is_empty() };
    for piece in pieces {
        let Some(at) = rest.find(piece) else { return false };
        rest = &rest[at + piece.len()..];
    }
    rest.ends_with(last)
}

/// "castle-street" as "Castle Street", and "test1" as "Test 1".
pub fn title(key: &str) -> String {
    let word = |w: &str| {
        let end = w.trim_end_matches(|c: char| c.is_ascii_digit());
        let mut c = end.chars();
        let start = c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default();
        [start.as_str(), &w[end.len()..]].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" ")
    };
    key.split(['-', '_', '.', '/']).filter(|w| !w.is_empty()).map(word).collect::<Vec<_>>().join(" ")
}

/// Compares names or versions, with the numbers in them as numbers.
pub fn natural(a: &str, b: &str) -> Ordering {
    let pieces = |s: &str| -> Vec<(u64, String)> {
        let mut out: Vec<(u64, String)> = vec![];
        let mut digits = false;
        for c in s.to_lowercase().chars() {
            if c.is_ascii_digit() != digits || out.is_empty() {
                digits = c.is_ascii_digit();
                out.push((0, String::new()));
            }
            out.last_mut().unwrap().1.push(c);
        }
        out.into_iter().map(|(_, s)| s.parse().map_or((u64::MAX, s), |n| (n, String::new()))).collect()
    };
    pieces(a).cmp(&pieces(b))
}

pub fn sort_out(c: &Config, things: &[Thing]) -> Sorted {
    let part = |name: &str| c.parts.iter().position(|p| p.name.eq_ignore_ascii_case(name));
    let mut taken: HashSet<usize> = HashSet::new();
    let mut envs: BTreeMap<String, Vec<Option<Slot>>> = BTreeMap::new();
    let blank = || vec![None; c.parts.len()];
    for own in &c.own {
        let slots = envs.entry(own.key.to_lowercase()).or_insert_with(blank);
        for (name, to) in &own.parts {
            let Some(p) = part(name) else { continue };
            slots[p] = Some(match to {
                None => Slot::NotHad,
                Some(to) => match things.iter().position(|t| t.kind == c.parts[p].kind && t.name.eq_ignore_ascii_case(to)) {
                    Some(i) => {
                        taken.insert(i);
                        Slot::Thing(i)
                    }
                    None => Slot::Missing,
                },
            });
        }
    }
    let mut from_patterns: Vec<(usize, String, usize)> = vec![];
    for (i, t) in things.iter().enumerate().filter(|(i, _)| !taken.contains(i)) {
        let tries = c.parts.iter().enumerate().filter(|(_, p)| p.kind == t.kind);
        let tries = tries.flat_map(|(at, p)| alternatives(&p.names).filter_map(move |a| fits(a, &t.name).map(|(env, n)| (n, at, env))));
        // "shop-a-reports" fits both shop-{env} and shop-{env}-reports. The one that says more is right.
        if let Some((_, at, env)) = tries.max_by_key(|(n, at, _)| (*n, std::cmp::Reverse(*at))) {
            from_patterns.push((i, env, at));
        }
    }
    let mut had: HashMap<String, BTreeSet<usize>> = HashMap::new();
    for (_, env, at) in &from_patterns {
        had.entry(env.clone()).or_default().insert(*at);
    }
    // One lone thing isn't an environment, unless it's the main part. "shop-shared" fits shop-{env} by accident.
    let real = |env: &str| envs_named(c, env) || had.get(env).is_some_and(|p| p.len() > 1 || p.contains(&0));
    let mut loose: Vec<usize> = vec![];
    let mut fitted: Vec<(usize, String, usize)> = vec![];
    let mut placed: HashSet<usize> = taken.clone();
    for (i, env, at) in from_patterns {
        if real(&env) {
            fitted.push((i, env, at));
        }
    }
    for (i, env, at) in fitted {
        let slot = &mut envs.entry(env).or_insert_with(blank)[at];
        if slot.is_none() {
            *slot = Some(Slot::Thing(i));
            placed.insert(i);
        }
    }
    // One with nothing to fill in is shared by them all.
    for (at, p) in c.parts.iter().enumerate() {
        let shared = alternatives(&p.names).filter(|a| !a.contains(ENV)).find_map(|a| things.iter().position(|t| t.kind == p.kind && t.name.eq_ignore_ascii_case(a)));
        if let Some(i) = shared {
            placed.insert(i);
            envs.values_mut().filter(|s| s[at].is_none()).for_each(|s| s[at] = Some(Slot::Thing(i)));
        }
    }
    let skipped = |i: usize| envs.iter().any(|(k, s)| own(c, k).is_some_and(|o| o.skip) && s.contains(&Some(Slot::Thing(i))));
    loose.extend((0..things.len()).filter(|i| !placed.contains(i) && !skipped(*i)));
    let mut all: Vec<Env> = envs
        .into_iter()
        .filter(|(k, s)| !own(c, k).is_some_and(|o| o.skip) && s.iter().any(|s| matches!(s, Some(Slot::Thing(_)))))
        .map(|(key, slots)| {
            let group = c.groups.iter().position(|g| alternatives(&g.envs).any(|p| glob(p, &key)));
            let parts: Vec<Slot> = slots.into_iter().map(|s| s.unwrap_or(Slot::Missing)).collect();
            Env {
                written: as_written(c, &key, &parts, things),
                name: own(c, &key).and_then(|o| o.name.clone()).unwrap_or_else(|| title(&key)),
                group,
                live: group.is_some_and(|g| c.groups[g].live),
                parts,
                key,
            }
        })
        .collect();
    all.sort_by(|a, b| a.group.unwrap_or(usize::MAX).cmp(&b.group.unwrap_or(usize::MAX)).then_with(|| natural(&a.name, &b.name)));
    Sorted { envs: all, loose }
}

fn own<'a>(c: &'a Config, key: &str) -> Option<&'a Own> {
    c.own.iter().find(|o| o.key.eq_ignore_ascii_case(key))
}

fn envs_named(c: &Config, key: &str) -> bool {
    own(c, key).is_some()
}

/// What an environment runs, and the commit it was built from, out of a label such as `4.12.0-<commit>-1`.
pub fn version(label: &str) -> (String, Option<String>) {
    let is_commit = |w: &str| w.len() == 40 && w.bytes().all(|b| b.is_ascii_hexdigit());
    let commit = label.split(['-', '_', '.', '+', '/']).find(|w| is_commit(w));
    let shown = match commit {
        Some(c) => match label.split_once(c).map_or("", |(before, _)| before.trim_end_matches(['-', '_', '.', '+', '/'])) {
            "" => c[..8].to_string(),
            before => before.to_string(),
        },
        None => label.to_string(),
    };
    (shown, commit.map(String::from))
}

/// Patterns that would explain the names that are there.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Suggested {
    pub parts: Vec<(Part, usize)>,
    pub groups: Vec<(Group, usize)>,
}

const MOST_PARTS: usize = 10;

/// A pattern is good if what it leaves over turns up again and again. "bridge" is in shop-bridge-web,
/// shop-bridge-reports and a database called shop-bridge, so it's an environment. "bridge-web" is only in one.
pub fn suggest(things: &[Thing]) -> Suggested {
    let mut patterns: BTreeMap<(Kind, String), BTreeMap<String, usize>> = BTreeMap::new();
    for (i, t) in things.iter().enumerate() {
        let n = t.name.to_lowercase();
        if !name_ok(&n) {
            continue;
        }
        let mut cuts = vec![0];
        cuts.extend(n.char_indices().filter(|(_, c)| "-_./".contains(*c)).flat_map(|(at, _)| [at, at + 1]));
        cuts.push(n.len());
        for (x, from) in cuts.iter().enumerate().step_by(2) {
            for to in cuts[x + 1..].iter().step_by(2) {
                if from < to {
                    let p = format!("{}{ENV}{}", &n[..*from], &n[*to..]);
                    patterns.entry((t.kind, p)).or_default().insert(n[*from..*to].to_string(), i);
                }
            }
        }
    }
    patterns.retain(|_, envs| envs.len() > 1);
    let mut kinds: HashMap<&str, BTreeSet<Kind>> = HashMap::new();
    let mut times: HashMap<&str, usize> = HashMap::new();
    for ((kind, _), envs) in &patterns {
        for e in envs.keys() {
            kinds.entry(e).or_default().insert(*kind);
            *times.entry(e).or_default() += 1;
        }
    }
    let score = |envs: &BTreeMap<String, usize>, left: &HashSet<usize>| -> usize {
        let each = envs.iter().filter(|(_, i)| left.contains(i)).map(|(e, _)| {
            // As often as it turns up, but no more often than there are environments here to compare it with.
            let often = times[e.as_str()].min(envs.len());
            kinds[e.as_str()].len() * often * often
        });
        each.sum()
    };
    let mut left: HashSet<usize> = (0..things.len()).collect();
    let mut known: BTreeSet<String> = BTreeSet::new();
    let mut parts: Vec<(Part, usize)> = vec![];
    while parts.len() < MOST_PARTS {
        let fresh = |envs: &BTreeMap<String, usize>| envs.iter().filter(|(_, i)| left.contains(i)).map(|(e, _)| e.clone()).collect::<Vec<_>>();
        let good = patterns.iter().filter(|(_, envs)| {
            let fresh = fresh(envs);
            // After the first, it has to be about mostly the same environments.
            fresh.len() > 1 && (known.is_empty() || fresh.iter().filter(|e| known.contains(*e)).count() * 2 >= fresh.len().max(known.len() / 2))
        });
        // Between equals, the one that says more.
        let Some(((kind, p), envs)) = good.max_by_key(|((_, p), envs)| (score(envs, &left), p.len())) else { break };
        let fresh = fresh(envs);
        for e in &fresh {
            left.remove(&envs[e]);
        }
        parts.push((Part { name: String::new(), kind: *kind, names: p.clone(), logs: String::new() }, fresh.len()));
        known.extend(fresh);
    }
    name_parts(&mut parts);
    parts.sort_by_key(|(p, n)| (p.kind, std::cmp::Reverse(*n), p.names.clone()));
    Suggested { groups: suggest_groups(&parts, things), parts }
}

/// Calls each part by what's different about its pattern.
fn name_parts(parts: &mut [(Part, usize)]) {
    let words = |p: &str| -> Vec<String> { p.replace(ENV, "-").split(['-', '_', '.', '/']).filter(|w| !w.is_empty()).map(String::from).collect() };
    let all: Vec<Vec<String>> = parts.iter().map(|(p, _)| words(&p.names)).collect();
    let several = parts.len() > 1;
    let mut used: Vec<String> = vec![];
    for (i, (p, _)) in parts.iter_mut().enumerate() {
        let own: Vec<String> = all[i].iter().filter(|w| !several || !all.iter().all(|a| a.contains(w))).map(|w| title(w)).collect();
        let base = if own.is_empty() { p.kind.plain().to_string() } else { own.join(" ") };
        let mut name = base.clone();
        let mut n = 2;
        while used.contains(&name) {
            name = format!("{base} {n}");
            n += 1;
        }
        used.push(name.clone());
        p.name = name;
    }
}

fn suggest_groups(parts: &[(Part, usize)], things: &[Thing]) -> Vec<(Group, usize)> {
    const NOT_LIVE: [(&str, &str); 9] = [("dev", "Development"), ("local", "Local"), ("test", "Test"), ("qa", "QA"), ("uat", "UAT"), ("stag", "Staging"), ("demo", "Demo"), ("sandbox", "Sandbox"), ("train", "Training")];
    let c = Config { parts: parts.iter().map(|p| p.0.clone()).collect(), ..Config::default() };
    let envs = sort_out(&c, things).envs;
    let mut groups = vec![];
    let mut rest = envs.len();
    for (start, name) in NOT_LIVE {
        let n = envs.iter().filter(|e| e.key.starts_with(start)).count();
        if n > 0 {
            groups.push((Group { name: name.into(), envs: format!("{start}*"), live: false }, n));
            rest -= n;
        }
    }
    if rest > 0 {
        groups.push((Group { name: if groups.is_empty() { "Environments" } else { "Everything else" }.into(), envs: "*".into(), live: false }, rest));
    }
    groups
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn thing(kind: Kind, name: &str) -> Thing {
        Thing { kind, name: name.into(), state: State::Good, said: String::new(), label: String::new(), id: String::new(), changed: 0 }
    }

    /// The bookshop's: 12 shops, two tests that share a database, and a demo.
    pub fn shops() -> Vec<Thing> {
        let shops = ["bridge", "castle-street", "corner", "fern-quill", "harbour", "lantern", "mill-lane", "northside", "old-station", "page-turners", "quay", "reading-room"];
        let mut all = vec![];
        for s in shops.iter().chain(&["test1", "test2", "demo1"]) {
            all.push(thing(Kind::Beanstalk, &format!("shop-{s}-web")));
            if !s.starts_with("test") {
                all.push(thing(Kind::Beanstalk, &format!("shop-{s}-reports")));
            }
            if shops.contains(s) {
                all.push(thing(Kind::Database, &format!("shop-{s}")));
            }
            all.push(thing(Kind::Lambda, &format!("shop-{s}-totals")));
            all.push(thing(Kind::Lambda, &format!("shop-{s}-reminders")));
        }
        all.push(thing(Kind::Beanstalk, "shop-reports-test"));
        all.push(thing(Kind::Database, "shop-shared-test"));
        all.push(thing(Kind::Database, "shop-shared-demo"));
        all.push(thing(Kind::Lambda, "shop-shared-email"));
        all
    }

    pub fn config() -> Config {
        let part = |name: &str, kind, names: &str| Part { name: name.into(), kind, names: names.into(), logs: String::new() };
        let group = |name: &str, envs: &str, live| Group { name: name.into(), envs: envs.into(), live };
        Config {
            parts: vec![
                part("Web", Kind::Beanstalk, "shop-{env}-web"),
                part("Reports", Kind::Beanstalk, "shop-{env}-reports"),
                part("Database", Kind::Database, "shop-{env}"),
                part("Nightly totals", Kind::Lambda, "shop-{env}-totals"),
                part("Reminders", Kind::Lambda, "shop-{env}-reminders"),
            ],
            groups: vec![group("Test", "test*", false), group("Demo", "demo*", false), group("Customers", "*", true)],
            own: vec![],
        }
    }

    #[test]
    fn sorts_things_into_environments_by_their_names() {
        let things = shops();
        let s = sort_out(&config(), &things);
        assert_eq!((things.len(), s.envs.len(), s.envs.iter().filter(|e| e.missing()).count()), (74, 15, 3));
        let names: Vec<&str> = s.envs.iter().take(5).map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["Test 1", "Test 2", "Demo 1", "Bridge", "Castle Street"]);
        assert!(!s.envs[0].live && s.envs[4].live);
        let loose: Vec<&str> = s.loose.iter().map(|i| things[*i].name.as_str()).collect();
        assert_eq!(loose, ["shop-reports-test", "shop-shared-test", "shop-shared-demo", "shop-shared-email"]);
        // Without a group, nobody has said it's live.
        let mut c = config();
        c.groups.pop();
        let s = sort_out(&c, &things);
        assert!(s.envs.last().unwrap().group.is_none() && !s.envs.last().unwrap().live);
    }

    #[test]
    fn ones_that_dont_fit_can_be_set_by_hand() {
        let (things, mut c) = (shops(), config());
        let own = |key: &str, name: Option<&str>, reports: Option<&str>| Own { key: key.into(), name: name.map(String::from), parts: vec![("Reports".into(), reports.map(String::from)), ("Database".into(), Some("shop-shared-test".into()))], skip: false };
        c.own = vec![own("test1", Some("Ours"), Some("shop-reports-test")), own("test2", None, None), Own { key: "quay".into(), skip: true, ..Own::default() }];
        let s = sort_out(&c, &things);
        let of = |k: &str| s.envs.iter().find(|e| e.key == k);
        assert_eq!(of("test1").map(|e| (e.name.as_str(), e.missing())), Some(("Ours", false)));
        // They share the database, and the second hasn't got any reports.
        let slot = |k: &str, p: usize| of(k).unwrap().parts[p].clone();
        assert_eq!((slot("test1", 2) == slot("test2", 2), slot("test2", 1)), (true, Slot::NotHad));
        assert!(of("quay").is_none());
        assert_eq!(s.loose.len(), 2, "one left out isn't left over as well");
        // A name that isn't there any more.
        c.own[0].parts[0].1 = Some("shop-gone".into());
        assert!(sort_out(&c, &things).envs.iter().find(|e| e.key == "test1").unwrap().missing());
    }

    #[test]
    fn the_pattern_that_says_more_wins_and_one_can_be_shared() {
        let mut c = config();
        c.parts = vec![Part { names: "{env}".into(), ..c.parts[0].clone() }, Part { names: "{env}-api, {env}-reports".into(), ..c.parts[1].clone() }, Part { name: "Email".into(), kind: Kind::Lambda, names: "email".into(), logs: String::new() }];
        let things = [thing(Kind::Beanstalk, "Prod"), thing(Kind::Beanstalk, "prod-reports"), thing(Kind::Beanstalk, "dev"), thing(Kind::Beanstalk, "dev-api"), thing(Kind::Lambda, "email")];
        let s = sort_out(&c, &things);
        assert_eq!(s.envs.iter().map(|e| (e.key.as_str(), e.parts.clone())).collect::<Vec<_>>(), [("dev", vec![Slot::Thing(2), Slot::Thing(3), Slot::Thing(4)]), ("prod", vec![Slot::Thing(0), Slot::Thing(1), Slot::Thing(4)])]);
        assert!(s.loose.is_empty());
        assert_eq!((s.envs[1].key.as_str(), s.envs[1].written.as_str()), ("prod", "Prod"));
    }

    #[test]
    fn suggests_patterns_from_the_names_that_are_there() {
        let s = suggest(&shops());
        let mut found: Vec<(&str, &str, usize)> = s.parts.iter().map(|(p, n)| (p.name.as_str(), p.names.as_str(), *n)).collect();
        found.sort();
        assert_eq!(found, [("Database", "shop-{env}", 14), ("Reminders", "shop-{env}-reminders", 15), ("Reports", "shop-{env}-reports", 13), ("Totals", "shop-{env}-totals", 15), ("Web", "shop-{env}-web", 15)]);
        assert_eq!(s.groups.iter().map(|(g, n)| (g.envs.as_str(), *n)).collect::<Vec<_>>(), [("test*", 2), ("demo*", 1), ("*", 12)]);
        // The usual three, with the environment first or last, and only one sort of thing.
        let few = |names: &[&str]| suggest(&names.iter().map(|n| thing(Kind::Beanstalk, n)).collect::<Vec<_>>()).parts.into_iter().map(|p| p.0.names).collect::<Vec<_>>();
        assert_eq!(few(&["dev-api", "dev-web", "staging-api", "staging-web", "prod-api", "prod-web"]), ["{env}-api", "{env}-web"]);
        assert_eq!(few(&["api-dev", "web-dev", "api-staging", "web-staging", "api-prod", "web-prod"]), ["api-{env}", "web-{env}"]);
        assert!(few(&["orders"]).is_empty() && few(&[]).is_empty());
    }

    #[test]
    fn versions_names_and_patterns_read_as_they_should() {
        let sha = "a41f09c2d3e4f5a6b7c8d9e0f1a2b3c4d5e6f708";
        assert_eq!(version(&format!("4.12.0-{sha}-1")), ("4.12.0".into(), Some(sha.into())));
        assert_eq!(version(&format!("app-{sha}")).0, "app");
        assert_eq!((version(sha).0, version("20261218.1").0), ("a41f09c2".to_string(), "20261218.1".to_string()));
        assert_eq!(natural("4.9.2", "4.12.0"), Ordering::Less);
        assert_eq!((title("mill-lane"), title("test1"), title("qa")), ("Mill Lane".into(), "Test 1".into(), "Qa".into()));
        assert!(glob("test*", "test1") && glob("*-uk", "north-uk") && glob("a*b*c", "aXbYc") && !glob("test", "test1") && !glob("*-uk", "uk"));
        assert!(pattern_ok("shop-{env}-web, web-{env}").is_ok());
        for bad in ["", "--profile", "shop-{env}-{env}", "a b", "$(rm)", "shop-{envs}"] {
            assert!(pattern_ok(bad).is_err(), "{bad}");
        }
    }
}
