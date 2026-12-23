//! A ticket's page, and how far it has got in the session list.
use super::*;
use crate::app::{Act, Next, Ticket};
use crate::plan::{Phase, Stage};

type Spans = Vec<(Style, String)>;

#[derive(Default)]
struct Line {
    left: Spans,
    right: (Style, String),
    phase: Option<usize>,
}

/// How far a ticket has got, in as many words as fit beside a name of this width.
pub fn progress(app: &App, ticket: &str, name: u16, room: u16) -> Option<Spans> {
    let stage = app.stage(ticket)?;
    let one = |c, t: &str| vec![(fg(c), t.to_string())];
    let choices: Vec<Spans> = match stage {
        Stage::Researched => vec![one(RESEARCH, "researched"), one(RESEARCH, "R")],
        Stage::SignOff => vec![one(AMBER, "needs sign-off"), one(AMBER, "sign-off")],
        Stage::Ready => vec![one(GREEN, "ready to build"), one(GREEN, "ready")],
        Stage::Building(at, of) => {
            let phases = &app.work[ticket].plan.as_ref()?.phases;
            let mark = |(i, p): (usize, &Phase)| match (p.done(), i == at) {
                (true, _) => (fg(GREEN), "■".to_string()),
                (_, true) => (fg(AMBER), "■".into()),
                _ => (fg(FAINT), "□".into()),
            };
            let mut bar: Spans = phases.iter().enumerate().map(mark).collect();
            bar.push((fg(DIM), format!(" phase {} of {of}", at + 1)));
            vec![bar, one(DIM, &format!("phase {} of {of}", at + 1)), one(DIM, &format!("{} of {of}", at + 1))]
        }
        Stage::Built => vec![one(GREEN, "built")],
        Stage::Pr(_) => vec![one(BLUE, "PR open"), one(BLUE, "PR")],
        Stage::Merged => vec![one(DIM, "merged")],
    };
    let shortest = choices.last().cloned();
    choices.into_iter().find(|c| spans_width(c) + name < room).or(shortest)
}

pub fn spans_width(s: &Spans) -> u16 {
    s.iter().map(|(_, t)| width(t)).sum()
}

fn step(mark: (Color, &str), name: &str, what: &str, right: (Style, String)) -> Line {
    let bold = fg(WHITE).add_modifier(Modifier::BOLD);
    Line { left: vec![(fg(mark.0), format!("{} ", mark.1)), (bold, format!("{name:<12}")), (fg(DIM), what.into())], right, phase: None }
}

fn lines(app: &App, t: &Ticket) -> Vec<Line> {
    let bold = fg(WHITE).add_modifier(Modifier::BOLD);
    let (done, now, later) = ((GREEN, "✓"), (AMBER, "●"), (FAINT, "○"));
    let heading = |s: String| Line { left: vec![(bold, s)], ..Line::default() };
    let none = || (fg(DIM), String::new());
    let mut out = Vec::new();
    let sessions = app.ticket_sessions(&t.id);
    let working = |k: Kind| sessions.iter().any(|s| s.kind == Some(k) && app.status(&s.id) == Status::Working);
    let work = app.work.get(&t.id);
    let plan = work.and_then(|w| w.plan.as_ref());
    let stage = app.stage(&t.id);
    let researched = work.is_some_and(|w| w.research);
    out.push(match researched {
        true => step(done, "Research", "done", none()),
        false if working(Kind::Research) => step(now, "Research", "Claude is working on it", none()),
        false => step((FAINT, "-"), "Research", "none", none()),
    });
    out.push(match (plan, plan.and_then(|p| p.approved.as_ref())) {
        (_, Some(by)) => step(done, "Plan", &format!("approved {by}"), none()),
        // It was signed off somewhere, as it has been built.
        (Some(_), None) if stage != Some(Stage::SignOff) => step(done, "Plan", "not marked as approved", none()),
        (Some(_), None) => step(now, "Plan", "needs sign-off", none()),
        _ if working(Kind::Plan) => step(now, "Plan", "Claude is working on it", none()),
        _ => step(later, "Plan", "not written yet", none()),
    });
    let phases = plan.map_or(&[][..], |p| &p.phases);
    let next = plan.and_then(|p| p.next());
    let ticked = phases.iter().filter(|p| p.done()).count();
    let begun = phases.iter().flat_map(|p| &p.tasks).any(|t| t.0);
    out.push(match next {
        _ if phases.is_empty() => step(later, "Build", "no phases yet", none()),
        None => step(done, "Build", &if phases.len() == 1 { "1 phase, finished".to_string() } else { format!("all {} phases", phases.len()) }, none()),
        Some(_) if begun => step(now, "Build", &format!("{ticked} of {} phases done", phases.len()), none()),
        Some(_) => step(later, "Build", &format!("{} phases, not started", phases.len()), none()),
    });
    let ids = phases.iter().map(|p| width(&p.id)).max().unwrap_or(0) as usize;
    for (i, p) in phases.iter().enumerate() {
        let is_next = next == Some(i);
        let (mark, colour) = if p.done() { (done, TEXT) } else if is_next && begun { (now, TEXT) } else { (later, DIM) };
        let failed = p.checks.iter().filter(|c| c.passed == Some(false)).count();
        let passed = p.checks.iter().filter(|c| c.passed == Some(true)).count();
        let of = p.checks.len();
        let right = if failed > 0 {
            (fg(RED), format!("{failed} of {of} checks failed"))
        } else if is_next && working(Kind::Implement) {
            (fg(BLUE), "Claude is working on it".into())
        } else if p.done() && of > 0 {
            (fg(if passed == of { GREEN } else { AMBER }), format!("{passed} of {of} checks passed"))
        } else if is_next {
            (fg(AMBER), "next".into())
        } else {
            none()
        };
        out.push(Line {
            left: vec![(fg(mark.0), format!("    {} ", mark.1)), (fg(DIM), format!("{:<ids$}  ", p.id)), (if i == t.at { bold } else { fg(colour) }, p.name.clone())],
            right,
            phase: Some(i),
        });
    }
    out.push(match (stage, app.ticket_pr(&t.id)) {
        (Some(Stage::Merged), _) => step(done, "PR", "merged", none()),
        (_, Some(p)) => step(now, "PR", &format!("{} {}", p.id, p.title), (fg(BLUE), if p.draft { "draft" } else { "open" }.into())),
        _ if app.prs.remote.is_some() && app.prs.list.is_none() => step(later, "PR", "checking Azure DevOps", none()),
        _ => step(later, "PR", "none open", none()),
    });
    if stage == Some(Stage::Merged) && app.aws_here() && set::get().profile().is_some() {
        match aws::live_lines(app, &t.id) {
            Some((have, of, groups)) => {
                let mark = |have, of| if have == of { done } else if have > 0 { now } else { later };
                let said = match have {
                    0 => "nowhere yet".to_string(),
                    n if n == of => format!("in all {of} environments"),
                    n => format!("in {n} of {of} environments"),
                };
                out.push(step(mark(have, of), "Live", &said, none()));
                if have > 0 && have < of {
                    for (name, have, of, which) in groups {
                        let m = mark(have, of);
                        let which = if have < of && have > 0 { format!("   {}{}", which.iter().take(3).cloned().collect::<Vec<_>>().join(", "), if have > 3 { ", …" } else { "" }) } else { String::new() };
                        out.push(Line { left: vec![(fg(m.0), format!("    {} ", m.1)), (fg(TEXT), format!("{name:<14}")), (fg(DIM), format!("{have} of {of}{which}"))], ..Line::default() });
                    }
                }
            }
            None if app.aws.signed_out => out.push(step(later, "Live", "sign in to AWS to see where", none())),
            None if app.aws.live.contains_key(&t.id) => out.push(step(later, "Live", "can't tell which commit each version is", none())),
            None => out.push(step(later, "Live", "checking AWS", none())),
        }
    }
    if let Some(i) = app.items.for_ticket(&t.id) {
        let over = stage == Some(Stage::Merged);
        let (glyph, colour) = items::mark(&i.status);
        let who = if i.yours { "with you".into() } else { i.who.as_ref().map_or("with nobody".into(), |w| format!("with {}", w.name)) };
        let mut l = step(if over { now } else { (colour, glyph) }, "Ticket", &format!("{}, {who}", i.status.name), none());
        if over {
            l.right = (fg(AMBER), "merged, so t closes it".into());
        }
        out.push(l);
    }
    if let Some(p) = phases.get(t.at) {
        if !p.done() && !p.tasks.is_empty() {
            let n = p.tasks.iter().filter(|t| t.0).count();
            out.extend([Line::default(), heading(format!("Phase {} tasks, {n} of {} done", p.id, p.tasks.len()))]);
            out.extend(p.tasks.iter().map(|(ticked, text)| {
                let mark = if *ticked { done } else { later };
                Line { left: vec![(fg(mark.0), format!("  {} ", mark.1)), (fg(if *ticked { DIM } else { TEXT }), text.clone())], ..Line::default() }
            }));
        }
        if !p.checks.is_empty() {
            out.extend([Line::default(), heading(format!("Phase {} checks", p.id))]);
            out.extend(p.checks.iter().map(|c| {
                let (mark, right) = match c.passed {
                    // Long results stay in the plan.
                    Some(true) => (done, (fg(DIM), if width(&c.result) <= 26 { c.result.clone() } else { String::new() })),
                    Some(false) => ((RED, "✗"), (fg(RED), "failed".into())),
                    // The ones left once Claude has finished are for a person.
                    None => (later, (fg(DIM), if p.done() { "no result noted".into() } else { String::new() })),
                };
                Line { left: vec![(fg(mark.0), format!("  {} ", mark.1)), (fg(TEXT), c.text.clone())], right, phase: None }
            }));
        }
    }
    if let Some(p) = plan.filter(|p| !p.changes.is_empty()) {
        out.extend([Line::default(), heading("Changed from the plan".into())]);
        out.extend(p.changes.iter().rev().take(5).map(|c| Line { left: vec![(fg(TEXT), format!("  {c}"))], ..Line::default() }));
        if p.changes.len() > 5 {
            out.push(Line { left: vec![(fg(DIM), format!("  and {} earlier", p.changes.len() - 5))], ..Line::default() });
        }
    }
    out.extend([Line::default(), heading("Sessions".into())]);
    let numbers = app.numbered();
    for s in sessions {
        let n = numbers.iter().position(|at| app.sessions[*at].id == s.id).filter(|n| *n < 9);
        let (_, state, colour) = look_at(app, s);
        let state = if state.is_empty() { String::new() } else { format!("{state}, ") };
        let name = s.kind.map_or(s.title.clone(), |k| k.label().into());
        out.push(Line {
            left: vec![(fg(FAINT), format!("  {:<2} ", n.map_or(String::new(), |n| (n + 1).to_string()))), (fg(name_colour(s)), name)],
            right: (fg(colour), format!("{state}{}", ago(s.last_active))),
            phase: None,
        });
    }
    out
}

pub fn draw(app: &mut App, buf: &mut Buffer, title: Rect, area: Rect) {
    let Some(t) = &app.ticket else { return };
    let about = app.sessions.iter().filter(|s| s.ticket == t.id && !s.about.is_empty());
    let titled = || app.items.for_ticket(&t.id).map_or(String::new(), |i| i.title.clone());
    let about = about.max_by_key(|s| s.kind.is_some()).map_or_else(titled, |s| s.about.clone());
    let x = put(buf, title, 0, 0, &format!("{} ", t.id), fg(DIM));
    let x = put(buf, title, x, 0, &about, fg(WHITE).add_modifier(Modifier::BOLD));
    let folder = app.work.get(&t.id).and_then(|w| w.folder.file_name()).map_or(String::new(), |f| format!("{}/{}", set::get().text(Id::Folder), f.to_string_lossy()));
    if x + 2 + width(&folder) <= title.width {
        put_right(buf, title, 0, &folder, fg(DIM));
    }
    let lines = lines(app, t);
    let height = area.height as usize;
    let mut scroll = t.scroll.min(lines.len().saturating_sub(height));
    if t.follow && let Some(at) = lines.iter().position(|l| l.phase == Some(t.at)) {
        scroll = scroll.min(at).max((at + 1).saturating_sub(height));
    }
    for (y, l) in lines.iter().skip(scroll).take(height).enumerate() {
        let row = Rect { y: area.y + y as u16, height: 1, ..area };
        if l.phase.is_some_and(|p| p == t.at) {
            fill(buf, row, SELECTED);
        }
        let row = inset(row, 1);
        let room = row.width.saturating_sub(if l.right.1.is_empty() { 0 } else { width(&l.right.1) + 2 });
        let mut x = 0;
        for (style, s) in &l.left {
            x = put(buf, row, x, 0, &fit(s, room.saturating_sub(x)), *style);
        }
        put_right(buf, row, 0, &l.right.1, l.right.0);
    }
    if let Some(t) = &mut app.ticket {
        (t.scroll, t.follow) = (scroll, false);
    }
}

/// What comes next, for you to agree to.
pub fn draw_next(app: &App, n: &Next, buf: &mut Buffer, all: Rect) -> Option<Position> {
    const X: u16 = 9;
    let bold = fg(WHITE).add_modifier(Modifier::BOLD);
    let session = |id: &str| app.sessions.iter().find(|s| s.id == id);
    let named = |id: &str| session(id).map_or(String::new(), |s| s.title.clone());
    let place = |p: &Place| match p {
        Place::Existing(p) => app.short(p),
        Place::NewWorktree => "a new worktree, from the main branch".into(),
        Place::Main => "the main folder".into(),
    };
    let mut rows: Vec<(&str, String, Style)> = Vec::new();
    let go = match &n.act {
        Act::Start(kind) => {
            rows.push(("Runs", n.command.clone(), fg(kind.map_or(TEXT, kind_colour))));
            rows.push(("In", if n.other.is_some() { "a new session, which starts from the plan and nothing else" } else { "a new session" }.into(), fg(TEXT)));
            rows.push(("Where", place(&n.places[n.place]), fg(TEXT)));
            "start"
        }
        Act::Tell(id) => {
            rows.push(("Sends", n.command.clone(), fg(WHITE)));
            rows.push(("To", named(id), fg(TEXT)));
            "send"
        }
        Act::Open(id) => {
            rows.push(("In", named(id), fg(TEXT)));
            "go to it"
        }
        Act::ReadPlan => {
            rows.push(("Read", "the plan".into(), fg(TEXT)));
            "open it"
        }
        Act::Pr(_) => {
            rows.push(("See", app.ticket_pr(&n.ticket).map_or(String::new(), |p| p.title.clone()), fg(TEXT)));
            "open it"
        }
        Act::Tidy => {
            rows.push(("Now", "tidy up its worktree".into(), fg(TEXT)));
            "tidy worktrees"
        }
    };
    let w = 84.min(all.width - 4) - 4;
    let command = crate::review::words(&n.command, (w - X - 1) as usize);
    let extra = if rows[0].0 == "Runs" || rows[0].0 == "Sends" { command.len().max(1) as u16 - 1 } else { 0 };
    let notes: Vec<(bool, String)> = n.notes.iter().flat_map(|(bad, t)| crate::review::words(t, w as usize).into_iter().map(|l| (*bad, l))).collect();
    let gap = if notes.is_empty() { 0 } else { notes.len() as u16 + 1 };
    let a = popup(buf, all, w + 4, 6 + rows.len() as u16 + extra + gap);
    put(buf, a, 0, 0, &fit(&format!("Next: {}", n.title), a.width), bold);
    let mut cursor = None;
    let mut y = 2;
    for (i, (label, text, style)) in rows.iter().enumerate() {
        put(buf, a, 0, y, label, fg(DIM));
        if i == 0 && (*label == "Runs" || *label == "Sends") {
            let last = command.len().max(1) as u16 - 1;
            let mut x = X;
            for (j, l) in command.iter().enumerate() {
                x = put(buf, a, X, y + j as u16, l, *style);
            }
            // Wrapping drops a space at the end.
            let space = if n.command.ends_with(' ') { 1 } else { 0 };
            cursor = n.editing.then(|| Position::new(a.x + (x + space).min(a.width - 1), a.y + y + last));
            y += last;
        } else {
            put(buf, a, X, y, &fit(text, a.width - X), *style);
        }
        y += 1;
    }
    if gap > 0 {
        y += 1;
    }
    for (bad, l) in &notes {
        put(buf, a, 0, y, l, fg(if *bad { AMBER } else { DIM }));
        y += 1;
    }
    let mut keys = vec![("Enter", go)];
    if n.editing {
        keys = vec![("Enter", "finish editing")];
    } else {
        if !n.command.is_empty() {
            keys.push(("e", "edit"));
        }
        match (&n.act, &n.other) {
            (Act::Tell(_), Some(_)) => keys.push(("f", "in a new session")),
            (Act::Start(_), Some(_)) => keys.push(("f", "in the same session")),
            _ => {}
        }
        if matches!(n.act, Act::Start(_)) {
            keys.push(("w", "somewhere else"));
        }
        keys.push(("Esc", "cancel"));
    }
    let mut x = 0;
    for (k, what) in keys {
        x = put(buf, a, x, y + 1, k, bold) + 1;
        x = put(buf, a, x, y + 1, what, fg(DIM)) + 3;
    }
    cursor
}
