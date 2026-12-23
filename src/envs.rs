//! Working out which things in AWS make up which environment, from their names.
//!
//! A repository says what an environment is made of in `.coded.toml`, as patterns such as `shop-{env}-web`.
//! With several customers in each, that can be `shop-{env}-{tenant}-web`. Nothing here talks to AWS.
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
    /// Which lines in it are its own, such as `Account={tenant}`, if others use the same one.
    pub only: String,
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
    /// What goes in place of `{env}` and `{tenant}`, with capitals as AWS has them, which matter to log groups.
    /// Without tenants, both are the environment.
    pub env: String,
    pub tenant: String,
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
const TENANT: &str = "{tenant}";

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
        if [ENV, TENANT].iter().any(|h| p.matches(h).count() > 1) {
            bail!("{{env}} and {{tenant}} can only be in it once each");
        }
        if p.contains("{env}{tenant}") || p.contains("{tenant}{env}") {
            bail!("put something between {{env}} and {{tenant}}, such as a dash");
        }
        if !name_ok(&p.replace(ENV, "x").replace(TENANT, "x")) {
            bail!("use letters, numbers, dashes, {{env}} and {{tenant}}, such as shop-{{env}}-web");
        }
    }
    Ok(())
}

/// The fields that pick out lines in a log, and what they have to be.
pub fn fields(only: &str) -> Vec<(&str, &str)> {
    alternatives(only).filter_map(|p| p.split_once('=')).map(|(f, v)| (f.trim(), v.trim())).collect()
}

pub fn only_ok(only: &str) -> Result<()> {
    let field = |f: &str| f.starts_with(|c: char| c.is_ascii_alphabetic() || c == '@' || c == '_') && f.chars().all(|c| c.is_ascii_alphanumeric() || "_.@".contains(c));
    let value = |v: &str| !v.is_empty() && v.replace(ENV, "x").replace(TENANT, "x").chars().all(|c| c.is_alphanumeric() || " -_.:/".contains(c));
    if fields(only).len() != alternatives(only).count() || !fields(only).iter().all(|(f, v)| field(f) && value(v)) {
        bail!("it has to be a field and what it is, such as Account={{tenant}}");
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

/// What a pattern found in a name.
#[derive(Clone, Debug, Default, PartialEq)]
struct Fit {
    env: Option<String>,
    tenant: Option<String>,
    /// How much of the name the pattern spells out.
    exact: usize,
}

impl Fit {
    fn key(&self) -> String {
        [&self.env, &self.tenant].into_iter().flatten().map(|s| s.to_lowercase()).collect::<Vec<_>>().join("-")
    }

    fn whole(&self) -> bool {
        self.env.is_some() && self.tenant.is_some()
    }
}

/// Which environment, and which tenant in it, a name is for.
fn fits(pattern: &str, name: &str) -> Option<Fit> {
    let (n, p) = (name.to_lowercase(), pattern.to_lowercase());
    let mut holes: Vec<(usize, &str)> = [ENV, TENANT].into_iter().filter_map(|h| Some((p.find(h)?, h))).collect();
    holes.sort();
    let (at, first) = *holes.first()?;
    let (last_at, last) = *holes.last()?;
    let (before, after) = (&p[..at], &p[last_at + last.len()..]);
    let from = before.len();
    let rest = n.strip_prefix(before)?.strip_suffix(after)?;
    let mut fit = Fit { exact: before.len() + after.len(), ..Fit::default() };
    let mut set = |hole: &str, from: usize, len: usize| -> Option<()> {
        let v = name.get(from..from + len).filter(|v| !v.is_empty())?.to_string();
        *(if hole == ENV { &mut fit.env } else { &mut fit.tenant }) = Some(v);
        Some(())
    };
    if holes.len() == 1 {
        set(first, from, rest.len())?;
        return Some(fit);
    }
    let between = &p[at + first.len()..last_at];
    // Tenants have dashes in their names more often than environments do, so the environment is the short one.
    let cut = if first == ENV { rest.get(1..)?.find(between)? + 1 } else { rest.rfind(between)? };
    set(first, from, cut)?;
    set(last, from + cut + between.len(), rest.len() - cut - between.len())?;
    fit.exact += between.len();
    Some(fit)
}

/// A pattern has both, so an environment is one tenant's.
fn has_tenants(c: &Config) -> bool {
    c.parts.iter().flat_map(|p| alternatives(&p.names)).any(|a| a.contains(ENV) && a.contains(TENANT))
}

/// Puts an environment into a pattern. Its log group, usually.
pub fn fill(pattern: &str, e: &Env) -> String {
    pattern.replace(ENV, &e.env).replace(TENANT, &e.tenant)
}

/// A pattern for something new, going by how the first one is written: `shop-{env}-web` gives `shop-{env}-reports`.
pub fn like(pattern: &str, word: &str) -> String {
    let first = alternatives(pattern).next().unwrap_or("");
    let (Some(from), Some(to)) = (first.find('{'), first.rfind('}')) else { return format!("{ENV}-{word}") };
    let (before, holes, after) = (&first[..from], &first[from..=to], &first[to + 1..]);
    if after.starts_with('-') {
        return format!("{before}{holes}-{word}");
    }
    match before.trim_end_matches('-').rsplit_once('-') {
        Some((start, _)) => format!("{start}-{word}-{holes}{after}"),
        None => format!("{before}{holes}-{word}"),
    }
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
    let tenants = has_tenants(c);
    let mut from_patterns: Vec<(usize, String, usize)> = vec![];
    // What everyone in an environment shares, or what a tenant has once for all of theirs.
    let mut common: Vec<(usize, Fit, usize)> = vec![];
    let mut names: HashMap<String, Fit> = HashMap::new();
    for (i, t) in things.iter().enumerate().filter(|(i, _)| !taken.contains(i)) {
        let tries = c.parts.iter().enumerate().filter(|(_, p)| p.kind == t.kind);
        let tries = tries.flat_map(|(at, p)| alternatives(&p.names).filter_map(move |a| fits(a, &t.name).map(|f| (f.exact, at, f))));
        // "shop-a-reports" fits both shop-{env} and shop-{env}-reports. The one that says more is right.
        if let Some((_, at, fit)) = tries.max_by_key(|(n, at, _)| (*n, std::cmp::Reverse(*at))) {
            if tenants && !fit.whole() {
                common.push((i, fit, at));
            } else {
                from_patterns.push((i, fit.key(), at));
                names.entry(fit.key()).or_insert(fit);
            }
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
    let split = |key: &str| -> (String, String) {
        let (env, tenant) = match names.get(key) {
            Some(f) => (f.env.clone(), f.tenant.clone()),
            None if tenants => key.split_once('-').map_or((None, None), |(e, t)| (Some(e.to_string()), Some(t.to_string()))),
            None => (None, None),
        };
        let own = own(c, key).map_or(key, |o| &o.key).to_string();
        let either = env.clone().or(tenant.clone()).unwrap_or(own);
        (env.unwrap_or(either.clone()), tenant.unwrap_or(either))
    };
    for (i, fit, at) in common {
        let same = |a: &Option<String>, b: &str| a.as_ref().is_none_or(|a| a.eq_ignore_ascii_case(b));
        for (key, slots) in &mut envs {
            let (env, tenant) = split(key);
            if slots[at].is_none() && same(&fit.env, &env) && same(&fit.tenant, &tenant) {
                slots[at] = Some(Slot::Thing(i));
                placed.insert(i);
            }
        }
    }
    // One with nothing to fill in is shared by them all.
    for (at, p) in c.parts.iter().enumerate() {
        let shared = alternatives(&p.names).filter(|a| !a.contains(ENV) && !a.contains(TENANT)).find_map(|a| things.iter().position(|t| t.kind == p.kind && t.name.eq_ignore_ascii_case(a)));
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
            let (env, tenant) = split(&key);
            // "test-1" says more than "1".
            let plain = if tenants && !tenant.bytes().all(|b| b.is_ascii_digit()) { title(&tenant) } else { title(&key) };
            Env {
                name: own(c, &key).and_then(|o| o.name.clone()).unwrap_or(plain),
                env,
                tenant,
                group,
                live: group.is_some_and(|g| c.groups[g].live),
                parts,
                key,
            }
        })
        .collect();
    // One tenant can be in several.
    let twice: Vec<usize> = (0..all.len()).filter(|i| all.iter().enumerate().any(|(j, o)| j != *i && o.name == all[*i].name)).collect();
    for i in twice.into_iter().filter(|_| tenants) {
        all[i].name = format!("{} ({})", all[i].name, all[i].env.to_lowercase());
    }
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

const ENV_WORDS: [&str; 14] = ["prod", "production", "live", "test", "dev", "development", "qa", "uat", "staging", "stage", "preprod", "demo", "sandbox", "int"];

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
        parts.push((Part { name: String::new(), kind: *kind, names: p.clone(), logs: String::new(), only: String::new() }, fresh.len()));
        known.extend(fresh);
    }
    // "prod-bridge" and "test-bridge" are an environment and who it's for.
    let begins = |e: &String| e.split_once('-').is_some_and(|(first, rest)| ENV_WORDS.contains(&first) && !rest.is_empty());
    if known.len() > 1 && known.iter().filter(|e| begins(e)).count() * 5 >= known.len() * 4 {
        for (p, _) in &mut parts {
            p.names = p.names.replace(ENV, "{env}-{tenant}");
        }
    }
    name_parts(&mut parts);
    parts.sort_by_key(|(p, n)| (p.kind, std::cmp::Reverse(*n), p.names.clone()));
    Suggested { groups: suggest_groups(&parts, things), parts }
}

/// Calls each part by what's different about its pattern.
fn name_parts(parts: &mut [(Part, usize)]) {
    let words = |p: &str| -> Vec<String> { p.replace(ENV, "-").replace(TENANT, "-").split(['-', '_', '.', '/']).filter(|w| !w.is_empty()).map(String::from).collect() };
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
    let tenants = has_tenants(&c);
    let not_live = NOT_LIVE.map(|n| n.0);
    let mut groups = vec![];
    let mut rest = envs.len();
    for (start, name) in NOT_LIVE {
        // A demo can be a tenant of the real one.
        let key = |e: &&Env| e.key.starts_with(start);
        let tenant = |e: &&Env| tenants && !not_live.iter().any(|s: &&str| e.key.starts_with(*s)) && e.tenant.to_lowercase().starts_with(start);
        let (by_key, by_tenant) = (envs.iter().filter(key).count(), envs.iter().filter(|e| !key(e) && tenant(e)).count());
        let globs: Vec<String> = [(by_key, format!("{start}*")), (by_tenant, format!("*-{start}*"))].into_iter().filter(|g| g.0 > 0).map(|g| g.1).collect();
        if !globs.is_empty() {
            groups.push((Group { name: name.into(), envs: globs.join(", "), live: false }, by_key + by_tenant));
            rest = rest.saturating_sub(by_key + by_tenant);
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
        let part = |name: &str, kind, names: &str| Part { name: name.into(), kind, names: names.into(), logs: String::new(), only: String::new() };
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
        c.parts = vec![Part { names: "{env}".into(), ..c.parts[0].clone() }, Part { names: "{env}-api, {env}-reports".into(), ..c.parts[1].clone() }, Part { name: "Email".into(), kind: Kind::Lambda, names: "email".into(), logs: String::new(), only: String::new() }];
        let things = [thing(Kind::Beanstalk, "Prod"), thing(Kind::Beanstalk, "prod-reports"), thing(Kind::Beanstalk, "dev"), thing(Kind::Beanstalk, "dev-api"), thing(Kind::Lambda, "email")];
        let s = sort_out(&c, &things);
        assert_eq!(s.envs.iter().map(|e| (e.key.as_str(), e.parts.clone())).collect::<Vec<_>>(), [("dev", vec![Slot::Thing(2), Slot::Thing(3), Slot::Thing(4)]), ("prod", vec![Slot::Thing(0), Slot::Thing(1), Slot::Thing(4)])]);
        assert!(s.loose.is_empty());
        assert_eq!((s.envs[1].key.as_str(), s.envs[1].env.as_str(), s.envs[1].tenant.as_str()), ("prod", "Prod", "Prod"));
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

    /// Several shops in each environment, sharing some things.
    fn chains() -> Vec<Thing> {
        let who = [("prod", "bridge"), ("prod", "mill-lane"), ("prod", "quay"), ("prod", "demo1"), ("prod", "demo2"), ("test", "1"), ("test", "2"), ("test", "bridge")];
        let mut all: Vec<Thing> = who.iter().flat_map(|(e, t)| [thing(Kind::Beanstalk, &format!("shop-api-{e}-{t}")), thing(Kind::Beanstalk, &format!("shop-reports-{e}-{t}")), thing(Kind::Lambda, &format!("shop-totals-{e}-{t}"))]).collect();
        all.extend(["prod", "test"].map(|e| thing(Kind::Beanstalk, &format!("shop-email-{e}"))));
        all.push(thing(Kind::Database, "shop-quay-db"));
        all
    }

    #[test]
    fn an_environment_can_have_several_tenants() {
        let mut c = config();
        let part = |name: &str, kind, names: &str| Part { name: name.into(), kind, names: names.into(), logs: "shop-{env}".into(), only: String::new() };
        c.parts = vec![part("Api", Kind::Beanstalk, "shop-api-{env}-{tenant}"), part("Email", Kind::Beanstalk, "shop-email-{env}"), part("Database", Kind::Database, "shop-{tenant}-db")];
        c.groups = vec![Group { name: "Test".into(), envs: "test-*".into(), live: false }, Group { name: "Demo".into(), envs: "prod-demo*".into(), live: false }, Group { name: "Customers".into(), envs: "prod-*".into(), live: true }];
        c.own = vec![Own { key: "prod-quay".into(), name: Some("Quay Books".into()), ..Own::default() }];
        let things = chains();
        let s = sort_out(&c, &things);
        let names: Vec<(&str, &str, bool)> = s.envs.iter().map(|e| (e.name.as_str(), e.key.as_str(), e.live)).collect();
        assert_eq!(
            names,
            [("Bridge (test)", "test-bridge", false), ("Test 1", "test-1", false), ("Test 2", "test-2", false), ("Demo 1", "prod-demo1", false), ("Demo 2", "prod-demo2", false), ("Bridge (prod)", "prod-bridge", true), ("Mill Lane", "prod-mill-lane", true), ("Quay Books", "prod-quay", true)]
        );
        // They share their environment's email, and only one has a database.
        let has = |k: &str, p: usize| s.envs.iter().find(|e| e.key == k).map(|e| if let Slot::Thing(i) = e.parts[p] { things[i].name.as_str() } else { "" }).unwrap();
        assert_eq!((has("prod-mill-lane", 1), has("test-1", 1)), ("shop-email-prod", "shop-email-test"));
        assert_eq!((has("prod-quay", 2), has("prod-bridge", 2)), ("shop-quay-db", ""));
        let e = s.envs.iter().find(|e| e.key == "prod-mill-lane").unwrap();
        assert_eq!((fill("shop-{env}", e), fill("{tenant}/{env}", e)), ("shop-prod".into(), "mill-lane/prod".into()));
        // The other way round, the environment is still the short one.
        assert_eq!(fits("{tenant}-{env}-web", "mill-lane-prod-web").map(|f| f.key()).as_deref(), Some("prod-mill-lane"));
        assert_eq!(fits("shop-{env}-{tenant}", "Shop-Prod-Mill-Lane").and_then(|f| f.tenant).as_deref(), Some("Mill-Lane"));
        assert_eq!((fits("shop-api-{env}-{tenant}", "shop-api-prod"), fits("shop-api-{env}-{tenant}", "shop-api-prod-")), (None, None));
    }

    #[test]
    fn suggests_tenants_where_there_are_some() {
        let s = suggest(&chains());
        assert_eq!(s.parts.iter().map(|(p, n)| (p.name.as_str(), p.names.as_str(), *n)).collect::<Vec<_>>(), [("Api", "shop-api-{env}-{tenant}", 8), ("Reports", "shop-reports-{env}-{tenant}", 8), ("Totals", "shop-totals-{env}-{tenant}", 8)]);
        assert_eq!(s.groups.iter().map(|(g, n)| (g.envs.as_str(), *n)).collect::<Vec<_>>(), [("test*", 3), ("*-demo*", 2), ("*", 3)]);
    }

    #[test]
    fn new_patterns_follow_the_first() {
        assert_eq!((like("shop-{env}-web", "reports"), like("shop-api-{env}-{tenant}", "reports")), ("shop-{env}-reports".into(), "shop-reports-{env}-{tenant}".into()));
        assert_eq!((like("", "api"), like("{env}", "api")), ("{env}-api".into(), "{env}-api".into()));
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
        assert!(pattern_ok("shop-{env}-{tenant}").is_ok() && only_ok("Account={tenant}, App=Shop.Web").is_ok());
        for bad in ["Account", "a b=c", "Account=\"x\"", "Account=x | delete", "=x"] {
            assert!(only_ok(bad).is_err(), "{bad}");
        }
        for bad in ["", "--profile", "shop-{env}-{env}", "a b", "$(rm)", "shop-{envs}", "a-{env}{tenant}", "a-{customer}"] {
            assert!(pattern_ok(bad).is_err(), "{bad}");
        }
    }
}
