//! Drawing AWS: your environments, the one you're on, its logs, and picking a profile.
use super::*;
use crate::app::{AwsRow, Everywhere, Give, LogView, Suggest, hours_said, when};
use crate::aws::Level;
use crate::envs::{Env, Kind as ThingKind, Slot, State as Health};

type Spans = Vec<(Style, String)>;

fn bold() -> Style {
    fg(WHITE).add_modifier(Modifier::BOLD)
}

pub fn mark(h: Health) -> (&'static str, Color) {
    match h {
        Health::Good => ("●", GREEN),
        Health::Unknown => ("○", FAINT),
        Health::Busy => ("◐", BLUE),
        Health::Warn => ("▲", AMBER),
        Health::Bad => ("✗", RED),
    }
}

/// Wraps exactly, as logs are often lined up with spaces.
fn cut(text: &str, w: usize) -> Vec<String> {
    let joined = |l: Vec<(Color, String)>| l.into_iter().map(|(_, t)| t).collect();
    crate::diff::wrap(&vec![(TEXT, text.to_string())], w).into_iter().map(joined).collect()
}

fn put_spans(buf: &mut Buffer, area: Rect, x: u16, y: u16, spans: &Spans) -> u16 {
    spans.iter().fold(x, |x, (style, t)| put(buf, area, x, y, &fit(t, area.width.saturating_sub(x)), *style))
}

/// An environment's mark in a list, and what to say beside its name.
pub fn look(app: &App, e: &Env) -> ((&'static str, Color), (String, Color)) {
    let version = app.aws.version(e);
    match app.aws.worst(e) {
        Some((part, h)) if h >= Health::Warn => {
            let name = set::get().aws().parts.get(part).map_or(String::new(), |p| p.name.to_lowercase());
            (mark(h), (name, mark(h).1))
        }
        _ if app.aws.older(e) => (("▲", AMBER), (version, AMBER)),
        Some((_, h)) => (mark(h), (version, DIM)),
        None => (mark(Health::Unknown), (version, DIM)),
    }
}

pub fn draw_list(app: &mut App, buf: &mut Buffer, area: Rect) {
    prs::draw_switch(app, buf, inset(area, 1));
    let bar = |y: u16| Rect { y: area.y + y, height: 1, ..area };
    fill(buf, bar(1), BAR);
    let search = inset(bar(1), 1);
    put_right(buf, search, 0, if app.aws.typing { "" } else { "/" }, fg(DIM));
    match (app.aws.query.is_empty(), app.aws.typing) {
        (true, false) => drop(put(buf, search, 0, 0, "Search", fg(FAINT))),
        (_, typing) => {
            let x = put(buf, search, 0, 0, &fit_left(&app.aws.query, search.width.saturating_sub(3)), bold());
            if typing {
                put(buf, search, x, 0, "█", fg(TEXT));
            }
        }
    }
    let show = inset(bar(2), 1);
    let x = put(buf, show, 0, 0, "Show ", fg(DIM));
    let x = put(buf, show, x, 0, &fit(&app.aws.showing(), show.width.saturating_sub(x + 5)), fg(if app.aws.only.is_some() { AMBER } else { TEXT }));
    put(buf, show, x + 1, 0, "▾", fg(DIM));
    put_right(buf, show, 0, "F", fg(DIM));
    app.buttons.push((bar(1), Button::AwsSearch));
    app.buttons.push((bar(2), Button::AwsOnly));
    let list = Rect { y: area.y + 3, height: area.height.saturating_sub(3), ..area };
    app.areas.sessions = list;
    app.aws.drawn.clear();
    let rows = app.aws.rows();
    let head = inset(list, 1);
    if rows.is_empty() {
        let (text, colour) = match &app.aws.things {
            _ if app.aws.signed_out => ("Signed out", FAINT),
            None if set::get().profile().is_none() => ("Not signed in", FAINT),
            None => ("Asking AWS", FAINT),
            Some(_) if !app.aws.query.is_empty() || app.aws.only.is_some() => ("Nothing matches.", FAINT),
            Some(_) if !app.aws.problems.is_empty() => ("Couldn't get them. R tries again.", AMBER),
            Some(_) => ("Nothing in AWS fits the patterns in settings.", AMBER),
        };
        for (y, l) in crate::review::words(text, head.width as usize).iter().enumerate() {
            put(buf, head, 0, y as u16, l, fg(colour));
        }
        return;
    }
    let height = list.height as usize;
    let mut scroll = app.aws.list_scroll.min(rows.len().saturating_sub(height));
    if std::mem::take(&mut app.aws.follow)
        && let Some(at) = rows.iter().position(|r| matches!(r, AwsRow::Env(k) if Some(k) == app.aws.selected.as_ref()))
    {
        scroll = scroll.min(at.saturating_sub(1)).max((at + 1).saturating_sub(height));
    }
    app.aws.list_scroll = scroll;
    for (y, row) in rows.into_iter().skip(scroll).take(height).enumerate() {
        let line = Rect { y: list.y + y as u16, height: 1, ..list };
        let text = inset(line, 1);
        match &row {
            AwsRow::Heading { name, live } => {
                put(buf, text, 0, 0, &fit(name, text.width.saturating_sub(5)), fg(FAINT));
                put_right(buf, text, 0, if *live { "live" } else { "" }, fg(AMBER));
            }
            AwsRow::Env(key) => {
                let Some(e) = app.aws.env(key) else { continue };
                let on = app.aws.selected.as_ref() == Some(key);
                if on {
                    fill(buf, line, SELECTED);
                }
                let ((glyph, colour), (said, said_colour)) = look(app, e);
                put(buf, text, 2, 0, glyph, fg(colour).add_modifier(Modifier::BOLD));
                let said = fit(&said, text.width / 2);
                put(buf, text, 4, 0, &fit(&e.name, text.width.saturating_sub(5 + width(&said))), if on { bold() } else { fg(TEXT) });
                put_right(buf, text, 0, &said, fg(said_colour));
            }
        }
        app.aws.drawn.push(row);
    }
}

pub fn draw_main(app: &mut App, buf: &mut Buffer, title: Rect, area: Rect) {
    app.aws.drawn_parts.clear();
    app.aws.drawn_lines.clear();
    if app.aws.choosing || app.aws.signed_out {
        put(buf, title, 0, 0, "AWS", bold());
        return draw_profiles(app, buf, inset(area, 1));
    }
    let Some(e) = app.aws.current().cloned() else {
        put(buf, title, 0, 0, "AWS", bold());
        if app.aws.things.is_some() {
            let problems = app.aws.problems.clone();
            let mut y = 1;
            for p in problems.iter().map(String::as_str).chain(app.aws.things.iter().filter(|_| problems.is_empty()).map(|_| "Ctrl-G , shows what the patterns find.")) {
                for l in crate::review::words(p, area.width.saturating_sub(3) as usize) {
                    put(buf, area, 1, y, &l, fg(if problems.is_empty() { DIM } else { AMBER }));
                    y += 1;
                }
            }
        }
        return;
    };
    let live = if e.live { "live customer" } else { "" };
    if let Some(l) = app.aws.logs.take() {
        let part = set::get().aws().parts.get(l.part).map_or(String::new(), |p| p.name.clone());
        let right = format!("{}   {}", if l.errors { "Errors ▾" } else { "Everything ▾" }, format!("{} ▾", capital(hours_said(l.hours))));
        let others = app.mixed_with(&e, l.part);
        let shared = format!("shared with {} other{}", others.len(), if others.len() == 1 { "" } else { "s" });
        let live = if others.is_empty() { live } else { shared.as_str() };
        let room = title.width.saturating_sub(width(&right) + width(live) + 4);
        let x = put(buf, title, 0, 0, &fit(&format!("{}, {part}", e.name), room), bold()) + 2;
        put(buf, title, x, 0, live, fg(AMBER));
        put_right(buf, title, 0, &right, fg(DIM));
        let mut l = l;
        draw_logs(app, &mut l, buf, area);
        app.aws.logs = Some(l);
        return;
    }
    let changed = e.parts.iter().filter_map(|s| app.aws.thing(s)).find(|t| !t.label.is_empty() && t.kind != ThingKind::Database).map_or(0, |t| t.changed);
    let version = app.aws.version(&e);
    let right = match changed {
        0 => version,
        t if version.is_empty() => format!("changed {}", ago(t)),
        t => format!("{version}, changed {}", ago(t)),
    };
    let x = put(buf, title, 0, 0, &fit(&e.name, title.width.saturating_sub(width(live) + 3)), bold()) + 2;
    let x = put(buf, title, x, 0, live, fg(AMBER));
    if x + 2 + width(&right) <= title.width {
        put_right(buf, title, 0, &right, fg(if app.aws.older(&e) { AMBER } else { DIM }));
    }
    draw_env(app, &e, buf, area);
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

struct Line {
    left: Spans,
    right: (Style, String),
    part: Option<usize>,
}

fn draw_env(app: &mut App, e: &Env, buf: &mut Buffer, area: Rect) {
    let s = set::get();
    let parts = &s.aws().parts;
    let look = app.aws.looks.get(&e.key);
    let main = app.aws.version(e);
    let wide = parts.iter().map(|p| width(&p.name)).max().unwrap_or(0).clamp(12, 30) as usize + 2;
    let text = |t: String| Line { left: vec![(fg(DIM), t)], right: (fg(DIM), String::new()), part: None };
    let gap = || text(String::new());
    let heading = |t: &str| Line { left: vec![(bold(), t.into())], right: (fg(DIM), String::new()), part: None };
    let mut lines: Vec<Line> = vec![];
    for (i, (p, slot)) in parts.iter().zip(&e.parts).enumerate() {
        let name = |style| (style, format!("{:<wide$}", fit(&p.name, wide as u16 - 1)));
        let own = if i == app.aws.part { bold() } else { fg(TEXT) };
        let Some(t) = app.aws.thing(slot) else {
            let (glyph, said, colour) = if *slot == Slot::NotHad { ("-", "it hasn't got one", FAINT) } else { ("?", "nothing in AWS fits. Settings has a place to say which it is", AMBER) };
            lines.push(Line { left: vec![(fg(colour), format!("{glyph} ")), name(own), (fg(colour), said.into())], right: (fg(DIM), String::new()), part: Some(i) });
            continue;
        };
        let h = app.aws.health(t);
        let (glyph, colour) = mark(h);
        let closer = look.and_then(|l| l.closer.get(&t.name));
        // The numbers say more, but not that something is wrong.
        let runs = app.aws.runs.get(&t.name).filter(|_| t.kind == ThingKind::Lambda);
        let known = closer.map(|c| c.said.clone()).filter(|c| !c.is_empty()).or_else(|| runs.map(|r| r.said()));
        let said = match known {
            Some(k) if h >= Health::Busy && t.kind != ThingKind::Lambda => format!("{}, {k}", t.said),
            Some(k) => k,
            None => t.said.clone(),
        };
        let version = match t.kind {
            ThingKind::Database => t.label.clone(),
            _ => crate::envs::version(&t.label).0,
        };
        // Two halves of an environment on different versions is worth seeing.
        let differs = t.kind != ThingKind::Database && !version.is_empty() && version != main;
        lines.push(Line { left: vec![(fg(colour).add_modifier(Modifier::BOLD), format!("{glyph} ")), name(own), (fg(if h >= Health::Warn { colour } else { DIM }), said)], right: (fg(if differs { AMBER } else { DIM }), version), part: Some(i) });
        for c in closer.iter().flat_map(|c| &c.causes).take(6) {
            for l in crate::review::words(c, area.width.saturating_sub(8) as usize) {
                lines.push(Line { left: vec![(fg(DIM), format!("    {l}"))], right: (fg(DIM), String::new()), part: Some(i) });
            }
        }
    }
    if let Some(l) = look {
        let several = l.lately.windows(2).any(|w| w[0].thing != w[1].thing);
        lines.extend([gap(), heading("Lately")]);
        if l.lately.is_empty() && l.problem.is_none() {
            lines.push(text("  Nothing that AWS remembers.".into()));
        }
        for h in l.lately.iter().take(10) {
            let part = parts.iter().zip(&e.parts).find(|(_, s)| app.aws.thing(s).is_some_and(|t| t.name == h.thing)).map_or(String::new(), |(p, _)| p.name.clone());
            let part = if several { format!("{:<wide$}", fit(&part, wide as u16 - 1)) } else { String::new() };
            let indent = 2 + 6 + width(&part) as usize;
            let rest = crate::review::words(&h.text, (area.width as usize).saturating_sub(indent + 3));
            for (n, l) in rest.iter().take(3).enumerate() {
                let lead = if n == 0 { vec![(fg(DIM), format!("  {:<6}{part}", age(crate::app::now() - h.when)))] } else { vec![(fg(DIM), " ".repeat(indent))] };
                lines.push(Line { left: [lead, vec![(fg(if h.bad { AMBER } else { TEXT }), l.clone())]].concat(), right: (fg(DIM), String::new()), part: None });
            }
        }
        if let Some(p) = &l.problem {
            lines.extend([gap(), text(format!("Some of this is missing: {p}"))]);
        }
    } else if e.things(app.aws.things.as_deref().unwrap_or_default()).next().is_some() {
        lines.extend([gap(), text("Looking closer".into())]);
    }
    if !app.aws.problems.is_empty() {
        lines.push(gap());
        lines.extend(app.aws.problems.iter().map(|p| Line { left: vec![(fg(AMBER), p.clone())], right: (fg(DIM), String::new()), part: None }));
    }
    let height = area.height as usize;
    let mut scroll = app.aws.scroll.min(lines.len().saturating_sub(height));
    if app.aws.inside && let Some(at) = lines.iter().position(|l| l.part == Some(app.aws.part)) && at < scroll {
        scroll = at;
    }
    app.aws.scroll = scroll;
    for (y, l) in lines.iter().skip(scroll).take(height).enumerate() {
        let row = Rect { y: area.y + y as u16, height: 1, ..area };
        if l.part == Some(app.aws.part) {
            fill(buf, row, if app.aws.inside { SELECTED } else { FAINT_SELECTED });
        }
        let row = inset(row, 1);
        let room = Rect { width: row.width.saturating_sub(if l.right.1.is_empty() { 0 } else { width(&l.right.1) + 2 }), ..row };
        put_spans(buf, room, 0, 0, &l.left);
        put_right(buf, row, 0, &l.right.1, l.right.0);
        app.aws.drawn_parts.push(l.part);
    }
}

fn size(bytes: u64) -> String {
    match bytes as f64 / 1e6 {
        m if m < 1.0 => "under 1 MB".into(),
        m if m < 1000.0 => format!("{m:.0} MB"),
        m => format!("{:.1} GB", m / 1000.0),
    }
}

fn draw_logs(app: &mut App, l: &mut LogView, buf: &mut Buffer, area: Rect) {
    let bar = Rect { height: 1, ..area };
    fill(buf, bar, BAR);
    let bar = inset(bar, 1);
    let x = put(buf, bar, 0, 0, "Search ", if l.typing { bold() } else { fg(DIM) }) + 1;
    let x = put(buf, bar, x, 0, &fit_left(&l.query, bar.width.saturating_sub(x + 30)), fg(WHITE));
    if l.typing {
        put(buf, bar, x, 0, "█", fg(TEXT));
    }
    let right = match (&l.found, l.typing) {
        (_, true) => "Enter looks".into(),
        (None, _) => "looking".into(),
        (Some(Ok(s)), _) => {
            let n = s.entries.len();
            let lines = if n == crate::aws::MOST_LINES { format!("the newest {n} lines") } else { format!("{n} line{}", if n == 1 { "" } else { "s" }) };
            format!("{lines}, read {}", size(s.bytes))
        }
        _ => String::new(),
    };
    put_right(buf, bar, 0, &right, fg(DIM));
    let area = Rect { y: area.y + 2, height: area.height.saturating_sub(2), ..area };
    app.aws.drawn_lines.extend([None, None]);
    if l.everywhere.is_some() {
        return draw_everywhere(app, l, buf, area);
    }
    let text = inset(area, 1);
    let say = |buf: &mut Buffer, t: &str, c: Color| {
        for (y, l) in crate::review::words(t, text.width as usize).iter().enumerate() {
            put(buf, text, 0, y as u16, l, fg(c));
        }
    };
    let all = match &l.found {
        None => return say(buf, "Asking AWS to look. It usually takes a few seconds.", FAINT),
        Some(Err(e)) => return say(buf, e, AMBER),
        Some(Ok(s)) if s.entries.is_empty() => {
            let t = format!("{} in the {}.{}", if l.errors { "No errors" } else { "Nothing" }, hours_said(l.hours), if l.errors { " E shows everything, and t looks further back." } else { " t looks further back." });
            return say(buf, &t, DIM);
        }
        Some(Ok(s)) => &s.entries,
    };
    const X: u16 = 22;
    let wrap = text.width.saturating_sub(X).max(10) as usize;
    let mut rows: Vec<(usize, Spans)> = vec![];
    for (i, e) in all.iter().enumerate() {
        let (level, colour) = match e.level {
            Level::Error => ("error", RED),
            Level::Warn => ("warn", AMBER),
            Level::Info => ("info", DIM),
            Level::Unknown => ("", DIM),
        };
        let open = l.open.contains(&i);
        let when = when(e.when / 1000);
        let secs = (e.when / 1000).rem_euclid(60);
        // The day matters once there's more than one.
        let when = if l.hours == 1 { format!("{}:{secs:02}", when.rsplit(' ').next().unwrap_or("")) } else { when };
        let first = if open { cut(&e.text, wrap) } else { vec![fit(&e.text, text.width.saturating_sub(X + if e.more.is_empty() { 0 } else { 3 }))] };
        let style = if i == l.at { bold() } else { fg(TEXT) };
        for (n, t) in first.iter().enumerate() {
            let lead = if n == 0 { vec![(fg(DIM), format!("{when:<13} ")), (fg(colour), format!("{level:<8}"))] } else { vec![(fg(DIM), " ".repeat(X as usize))] };
            let more = if !open && !e.more.is_empty() { vec![(fg(FAINT), " …".into())] } else { vec![] };
            rows.push((i, [lead, vec![(style, t.clone())], more].concat()));
        }
        if open {
            let source = app.source_of(e);
            for m in &e.more {
                let ours = source.as_ref().is_some_and(|_| crate::aws::places(m).iter().any(|(p, _)| crate::aws::here(&app.worktree(), p).is_some()));
                for t in cut(m, wrap) {
                    rows.push((i, vec![(fg(DIM), " ".repeat(X as usize)), (fg(if ours { BLUE } else { DIM }), t)]));
                }
            }
        }
    }
    let height = area.height as usize;
    let mut scroll = l.scroll.min(rows.len().saturating_sub(height));
    let from = rows.iter().position(|r| r.0 == l.at).unwrap_or(0);
    let to = rows.iter().rposition(|r| r.0 == l.at).unwrap_or(0);
    scroll = scroll.max((to + 1).saturating_sub(height)).min(from);
    l.scroll = scroll;
    for (y, (i, spans)) in rows.iter().skip(scroll).take(height).enumerate() {
        let line = Rect { y: area.y + y as u16, height: 1, ..area };
        if *i == l.at {
            fill(buf, line, SELECTED);
        }
        put_spans(buf, inset(line, 1), 0, 0, spans);
        app.aws.drawn_lines.push(Some(*i));
    }
}

fn draw_everywhere(app: &mut App, l: &LogView, buf: &mut Buffer, area: Rect) {
    let text = inset(area, 1);
    let mut y = 0;
    let part = set::get().aws().parts.get(l.part).map_or(String::new(), |p| p.name.clone());
    let mut say = |buf: &mut Buffer, t: &str, style: Style| {
        for l in crate::review::words(t, text.width as usize) {
            put(buf, text, 0, y, &l, style);
            y += 1;
        }
        y
    };
    say(buf, &format!("\"{}\"", l.words), bold());
    let of = app.aws.sorted.envs.iter().filter(|e| e.parts.get(l.part).is_some_and(|s| app.aws.thing(s).is_some())).count();
    match l.everywhere.as_ref() {
        Some(Everywhere::Ask) => {
            say(buf, &format!("Look for it in the last 24 hours of {part} logs, in all {of} environments?"), fg(TEXT));
            say(buf, " ", fg(DIM));
            say(buf, "AWS charges by how much it reads, so a day of busy logs can cost a few pence.", fg(DIM));
            say(buf, " ", fg(DIM));
            say(buf, "y look    n don't", fg(TEXT));
        }
        Some(Everywhere::Looking) => drop(say(buf, "Asking AWS to look everywhere", fg(FAINT))),
        Some(Everywhere::Failed(e)) => drop(say(buf, e, fg(AMBER))),
        Some(Everywhere::Found(all, bytes)) => {
            let from = say(buf, &format!("{} of {of} environments have had it in the last 24 hours. AWS read {}.", if all.is_empty() { "None".into() } else { all.len().to_string() }, size(*bytes)), fg(if all.is_empty() { GREEN } else { AMBER })) + 1;
            if all.is_empty() {
                return;
            }
            let col = all.iter().filter_map(|(k, _)| app.aws.env(k)).map(|e| width(&e.name)).max().unwrap_or(0).clamp(12, 30) + 2;
            put(buf, text, 0, from, "Environment", fg(DIM));
            put(buf, text, col, from, "Version", fg(DIM));
            put(buf, text, col + 16, from, "First, UTC", fg(DIM));
            put(buf, text, col + 31, from, "How often", fg(DIM));
            app.aws.drawn_lines.extend((0..=from).map(|_| None));
            let most = all.iter().map(|a| a.1.times).max().unwrap_or(1).max(1);
            let height = area.height.saturating_sub(from + 1) as usize;
            let skip = (l.every_at + 1).saturating_sub(height);
            for (i, (key, c)) in all.iter().enumerate().skip(skip).take(height) {
                let y = from + 1 + (i - skip) as u16;
                let on = i == l.every_at;
                if on {
                    fill(buf, Rect { y: area.y + y, height: 1, ..area }, SELECTED);
                }
                let (name, version) = app.aws.env(key).map_or((key.clone(), String::new()), |e| (e.name.clone(), app.aws.version(e)));
                put(buf, text, 0, y, &fit(&name, col - 1), if on { bold() } else { fg(TEXT) });
                put(buf, text, col, y, &fit(&version, 15), fg(DIM));
                put(buf, text, col + 16, y, &when(c.first), fg(DIM));
                let bar = (c.times * 16).div_ceil(most) as usize;
                let x = put(buf, text, col + 31, y, &"█".repeat(bar), fg(RED));
                put(buf, text, x + 1, y, &c.times.to_string(), fg(TEXT));
                app.aws.drawn_lines.push(Some(i));
            }
        }
        None => {}
    }
}

fn profile_row(app: &App, buf: &mut Buffer, line: Rect, i: usize, on: bool) {
    let p = &app.aws.profiles[i];
    if on {
        fill(buf, line, SELECTED);
    }
    let line = inset(line, 1);
    let yours = set::get().profile() == Some(p.name.as_str());
    put(buf, line, 0, 0, if yours { "●" } else { "○" }, fg(if yours { GREEN } else { DIM }));
    let x = app.aws.profiles.iter().map(|p| width(&p.name)).max().unwrap_or(0).min(34) + 4;
    put(buf, line, 2, 0, &fit(&p.name, x - 3), if on { bold() } else { fg(TEXT) });
    let more = [p.role.as_str(), p.account.as_str(), p.region.as_str()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("  ");
    put(buf, line, x, 0, &fit(&more, line.width.saturating_sub(x)), fg(DIM));
}

fn draw_profiles(app: &App, buf: &mut Buffer, area: Rect) {
    let mut y = 0;
    let mut say = |buf: &mut Buffer, t: &str, c: Color| {
        for l in crate::review::words(t, area.width as usize) {
            put(buf, area, 0, y, &l, fg(c));
            y += 1;
        }
        y
    };
    let first = match (app.aws.signing_in, app.aws.signed_out) {
        (true, _) => "Finish signing in in your browser.",
        (_, true) => "You're signed out of AWS.",
        _ => "Which profile should coded use here?",
    };
    let from = say(buf, first, TEXT) + 1;
    if app.aws.profiles.is_empty() {
        put(buf, area, 0, from, "There are no profiles in ~/.aws/config. aws configure sso makes one.", fg(AMBER));
        return;
    }
    let room = area.height.saturating_sub(from + 4).max(1) as usize;
    let skip = (app.aws.choice + 1).saturating_sub(room);
    let shown = app.aws.profiles.len().min(room);
    for i in skip..(skip + shown).min(app.aws.profiles.len()) {
        profile_row(app, buf, Rect { x: area.x - 1, y: area.y + from + (i - skip) as u16, width: area.width + 2, height: 1 }, i, i == app.aws.choice);
    }
    let y = from + shown as u16 + 1;
    for (n, l) in crate::review::words("coded only looks, whatever the profile is allowed to do, but one that can only look is safest. These come from ~/.aws/config, and coded never sees your keys.", area.width as usize).iter().enumerate() {
        put(buf, area, 0, y + n as u16, l, fg(DIM));
    }
}

pub fn keys(app: &App) -> Vec<(&'static str, String)> {
    let say = |all: &[(&'static str, &str)]| all.iter().map(|(k, w)| (*k, w.to_string())).collect::<Vec<_>>();
    if app.aws.choosing || app.aws.signed_out {
        return say(&[("Up Down", "choose"), ("Enter", if app.aws.signed_out { "sign in with your browser" } else { "use it" }), ("R", "try again"), ("Esc", "back")]);
    }
    if let Some(l) = &app.aws.logs {
        return match &l.everywhere {
            _ if l.typing => say(&[("Enter", "look"), ("Esc", "clear")]),
            Some(Everywhere::Ask) => say(&[("y", "look"), ("n", "don't")]),
            Some(_) => say(&[("Up Down", "move"), ("Enter", "its logs"), ("Esc", "back")]),
            None => {
                let entry = l.entries().get(l.at);
                let mut keys = say(&[("Up Down", "move")]);
                if let Some(e) = entry {
                    if !e.more.is_empty() {
                        keys.extend(say(&[("Enter", "the rest of it")]));
                    }
                    if app.source_of(e).is_some() {
                        keys.extend(say(&[("o", "open the file")]));
                    }
                    keys.extend(say(&[("c", "give to Claude"), ("e", "is it everywhere?")]));
                }
                keys.extend(say(&[("E", if l.errors { "everything" } else { "only errors" }), ("t", "when"), ("/", "search"), ("Esc", "back")]));
                keys
            }
        };
    }
    if app.aws.typing {
        return say(&[("Enter", "done"), ("Esc", "clear")]);
    }
    if app.aws.inside {
        return say(&[("Up Down", "part"), ("Enter", "logs"), ("w", "open in AWS"), ("R", "refresh"), ("Esc", "back to the list")]);
    }
    say(&[("Up Down", "move"), ("Enter", "look closer"), ("L", "logs"), ("/", "search"), ("F", "show some"), ("w", "open in AWS"), ("P", "profile"), ("R", "refresh"), ("Esc", "back to sessions")])
}

fn draw_keys(buf: &mut Buffer, a: Rect, y: u16, keys: &[(&str, &str)]) {
    let mut x = 0;
    for (k, what) in keys {
        x = put(buf, a, x, y, k, bold()) + 1;
        x = put(buf, a, x, y, what, fg(DIM)) + 3;
    }
}

pub fn draw_profile_dialog(app: &App, buf: &mut Buffer, all: Rect, at: usize) {
    let n = app.aws.profiles.len().clamp(1, 12) as u16;
    let a = popup(buf, all, 84, n + 7);
    put(buf, a, 0, 0, "Your AWS profile for this repository", bold());
    put_right(buf, a, 0, "only for you", fg(DIM));
    if app.aws.profiles.is_empty() {
        put(buf, a, 0, 2, "There are none in ~/.aws/config. aws configure sso makes one.", fg(AMBER));
    }
    let skip = (at + 1).saturating_sub(n as usize);
    for i in (skip..app.aws.profiles.len()).take(n as usize) {
        profile_row(app, buf, Rect { x: a.x - 1, y: a.y + 2 + (i - skip) as u16, width: a.width + 2, height: 1 }, i, i == at);
    }
    draw_keys(buf, a, n + 4, &[("Enter", "use it"), ("Esc", "cancel")]);
}

/// The patterns that were found, beside what they'd give you.
pub fn draw_suggest(app: &App, buf: &mut Buffer, all: Rect, s: &Suggest) {
    let a = popup(buf, all, 120, 26);
    put(buf, a, 0, 0, "What your environments are made of", bold());
    let low = a.height.saturating_sub(1);
    let Some(parts) = &s.parts else {
        let (t, c) = match &s.problem {
            Some(p) if app.aws.signed_out => (format!("{p} Enter signs in with your browser."), AMBER),
            Some(p) => (p.clone(), AMBER),
            None => ("Looking at the names in AWS".into(), FAINT),
        };
        put(buf, a, 0, 2, &fit(&t, a.width), fg(c));
        return draw_keys(buf, a, low, &[("Esc", "cancel")]);
    };
    put_right(buf, a, 0, &format!("from {} names", s.names), fg(DIM));
    if parts.is_empty() {
        let t = if s.names == 0 { "coded couldn't find anything in AWS with this profile and region." } else { "coded couldn't see a pattern in the names. Add a part to write one yourself." };
        put(buf, a, 0, 2, t, fg(AMBER));
        if let Some(p) = &s.problem {
            put(buf, a, 0, 3, &fit(p, a.width), fg(DIM));
        }
        return draw_keys(buf, a, low, &[("Esc", "close")]);
    }
    let sorted = crate::envs::sort_out(&s.config(), app.aws.things.as_deref().unwrap_or_default());
    let w = (a.width * 58 / 100).min(70);
    let left = Rect { width: w, ..a };
    let right = Rect { x: a.x + w + 3, width: a.width.saturating_sub(w + 3), ..a };
    let on: Vec<usize> = parts.iter().enumerate().filter(|(_, p)| p.1).map(|(i, _)| i).collect();
    let tick = |buf: &mut Buffer, y: u16, i: usize, ticked: bool, name: &str, kind: &str, pattern: &str, n: String| {
        if i == s.at {
            fill(buf, Rect { x: left.x - 1, y: left.y + y, width: left.width + 2, height: 1 }, SELECTED);
        }
        put(buf, left, 0, y, if ticked { "[x]" } else { "[ ]" }, fg(if ticked { GREEN } else { DIM }));
        put(buf, left, 4, y, &fit(name, 17), if i == s.at { bold() } else { fg(TEXT) });
        put(buf, left, 22, y, kind, fg(DIM));
        put_pattern(buf, left, 34, y, pattern, left.width.saturating_sub(39));
        put_right(buf, left, y, &n, fg(DIM));
    };
    put(buf, left, 0, 2, "coded found these patterns. Untick any that are wrong.", fg(DIM));
    let mut y = 4;
    for (i, (p, ticked)) in parts.iter().enumerate() {
        let n = on.iter().position(|o| *o == i).map(|at| sorted.envs.iter().filter(|e| matches!(e.parts[at], Slot::Thing(_))).count());
        tick(buf, y, i, *ticked, &p.name, p.kind.name(), &p.names, n.map_or(String::new(), |n| n.to_string()));
        y += 1;
    }
    y += 1;
    put(buf, left, 0, y, "Groups", bold());
    y += 1;
    let chosen = s.config().groups;
    for (i, (g, ticked)) in s.groups.iter().enumerate() {
        let n = chosen.iter().position(|c| c.envs == g.envs).map(|at| sorted.envs.iter().filter(|e| e.group == Some(at)).count());
        tick(buf, y, parts.len() + i, *ticked, &g.name, "", &g.envs, n.map_or(String::new(), |n| n.to_string()));
        y += 1;
    }
    if let Some(g) = s.others() {
        y += 1;
        put(buf, left, 0, y, &fit(&format!("Are \"{}\" real customers?", g.name), left.width), bold());
        let of = |on: bool| if s.live == Some(on) { bold().bg(SELECTED) } else { fg(TEXT) };
        let x = put(buf, left, 0, y + 1, " y yes, they're live ", of(true)) + 2;
        put(buf, left, x, y + 1, " n no ", of(false));
    }
    for y in 2..low - 1 {
        put(buf, a, w + 1, y, "│", fg(LINE));
    }
    draw_found(app, &s.config(), &sorted, buf, Rect { y: right.y + 2, height: right.height.saturating_sub(4), ..right });
    if let Some(p) = &s.problem {
        put(buf, a, 0, low - 1, &fit(p, a.width), fg(AMBER));
    }
    draw_keys(buf, a, low, &[("Space", "tick"), ("Enter", "use these"), ("Esc", "cancel")]);
}

/// A pattern with the part that changes picked out.
pub fn put_pattern(buf: &mut Buffer, area: Rect, x: u16, y: u16, pattern: &str, room: u16) -> u16 {
    let area = Rect { width: area.width.min(x + room), ..area };
    let mut x = x;
    let text = fit(pattern, room);
    let mut rest = text.as_str();
    while let Some((at, hole)) = ["{env}", "{tenant}"].iter().filter_map(|h| Some((rest.find(h)?, h))).min() {
        x = put(buf, area, x, y, &rest[..at], fg(TEAL));
        x = put(buf, area, x, y, hole, fg(AMBER));
        rest = &rest[at + hole.len()..];
    }
    put(buf, area, x, y, rest, fg(TEAL))
}

/// What some patterns find, and what they miss.
pub fn draw_found(app: &App, c: &crate::envs::Config, s: &crate::envs::Sorted, buf: &mut Buffer, area: Rect) {
    let rows = found_rows(app, c, s);
    for (y, spans) in rows.iter().take(area.height as usize).enumerate() {
        put_spans(buf, area, 0, y as u16, spans);
    }
}

pub fn found_rows(app: &App, c: &crate::envs::Config, s: &crate::envs::Sorted) -> Vec<Spans> {
    let one = |c: Color, t: String| vec![(fg(c), t)];
    let n = s.envs.len();
    let short: Vec<&Env> = s.envs.iter().filter(|e| e.missing()).collect();
    let many = |n: usize| if n == 1 { "" } else { "s" };
    let mut rows = vec![one(if n > 0 { GREEN } else { AMBER }, format!("{n} environment{}", many(n)))];
    if n > 0 {
        rows.push(one(if short.is_empty() { GREEN } else { TEXT }, format!("{} have everything", n - short.len())));
    }
    if !short.is_empty() {
        rows.push(one(AMBER, format!("{} have something missing", short.len())));
        rows.push(vec![]);
        for e in short.iter().take(8) {
            rows.push([one(TEXT, format!("  {:<15} ", fit(&e.name, 15))), one(AMBER, format!("no {}", missing(c, e)))].concat());
        }
        if short.len() > 8 {
            rows.push(one(DIM, format!("  and {} more", short.len() - 8)));
        }
    }
    let all = app.aws.things.as_deref().unwrap_or_default();
    // Only kinds that are used. Someone's other functions aren't a mistake.
    let loose: Vec<_> = s.loose.iter().filter_map(|i| all.get(*i)).filter(|t| c.parts.iter().any(|p| p.kind == t.kind)).collect();
    if !loose.is_empty() {
        rows.push(vec![]);
        rows.push(one(DIM, format!("{} name{} in AWS fit{} nothing", loose.len(), many(loose.len()), if loose.len() == 1 { "s" } else { "" })));
        for t in loose.iter().take(8) {
            rows.push([one(TEXT, format!("  {:<26} ", fit(&t.name, 26))), one(DIM, t.kind.name().into())].concat());
        }
        if loose.len() > 8 {
            rows.push(one(DIM, format!("  and {} more", loose.len() - 8)));
        }
    }
    rows
}

pub fn missing(c: &crate::envs::Config, e: &Env) -> String {
    e.parts.iter().zip(&c.parts).filter(|(s, _)| **s == Slot::Missing).map(|(_, p)| p.name.as_str()).collect::<Vec<_>>().join(", ")
}

pub fn draw_give(app: &App, buf: &mut Buffer, all: Rect, g: &Give) {
    let w = 104.min(all.width - 4) - 4;
    let lines: Vec<String> = g.text.lines().flat_map(|l| if l.is_empty() { vec![String::new()] } else { cut(l, w as usize) }).collect();
    let most = all.height.saturating_sub(14) as usize;
    let shown = lines.len().min(most);
    let a = popup(buf, all, w + 4, shown as u16 + 9);
    put(buf, a, 0, 0, "Give this to Claude?", bold());
    put_right(buf, a, 0, if g.live { "from a live customer" } else { "" }, fg(AMBER));
    for (y, l) in lines.iter().take(shown).enumerate() {
        put(buf, a, 0, 2 + y as u16, l, fg(TEXT));
    }
    let y = shown as u16 + 3;
    let more = if lines.len() > shown { format!("{} more lines not shown. ", lines.len() - shown) } else { String::new() };
    let hidden = match g.hidden {
        0 => "Nothing looked private, but read it first.".into(),
        n => format!("{n} private-looking thing{} hidden. Names can't be spotted, so read it first.", if n == 1 { "" } else { "s" }),
    };
    put(buf, a, 0, y, &fit(&format!("{more}{hidden}"), a.width), fg(AMBER));
    let to = g.to.as_ref().and_then(|id| app.sessions.iter().find(|s| s.id == *id)).map_or("a new session, in the main folder".into(), |s| s.title.clone());
    let x = put(buf, a, 0, y + 1, "To  ", fg(DIM));
    put(buf, a, x, y + 1, &fit(&to, a.width.saturating_sub(x)), fg(TEXT));
    let mut keys = vec![("Enter", "put it in the prompt")];
    if g.other.is_some() {
        keys.push(("Tab", if g.to.is_some() { "a new session" } else { "the session you're on" }));
    }
    keys.push(("Esc", "cancel"));
    draw_keys(buf, a, y + 3, &keys);
}

/// Which environments have a ticket's work, for its page.
pub fn live_lines(app: &App, ticket: &str) -> Option<(usize, usize, Vec<(String, usize, usize, Vec<String>)>)> {
    let live = app.aws.live.get(ticket)?;
    let s = set::get();
    let mut groups: Vec<(String, usize, usize, Vec<String>)> = vec![];
    let (mut have, mut of) = (0, 0);
    for e in &app.aws.sorted.envs {
        let Some(has) = app.aws.label(e).and_then(|l| live.get(l)) else { continue };
        let name = e.group.map_or("Others".to_string(), |g| s.aws().groups[g].name.clone());
        let at = groups.iter().position(|g| g.0 == name).unwrap_or_else(|| {
            groups.push((name, 0, 0, vec![]));
            groups.len() - 1
        });
        (groups[at].2, of) = (groups[at].2 + 1, of + 1);
        if *has {
            (groups[at].1, have) = (groups[at].1 + 1, have + 1);
            groups[at].3.push(e.name.clone());
        }
    }
    (of > 0).then_some((have, of, groups))
}
