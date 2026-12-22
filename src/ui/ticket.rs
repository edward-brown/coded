//! A ticket's page, and how far it has got in the session list.
use super::*;
use crate::app::Ticket;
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
        None => step(done, "Build", &format!("all {} phases", phases.len()), none()),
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
        let (_, state, colour) = look(app.status(&s.id), app.frame);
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
    let about = about.max_by_key(|s| s.kind.is_some()).map_or(String::new(), |s| s.about.clone());
    let x = put(buf, title, 0, 0, &format!("{} ", t.id), fg(DIM));
    let x = put(buf, title, x, 0, &about, fg(WHITE).add_modifier(Modifier::BOLD));
    let folder = app.work.get(&t.id).and_then(|w| w.folder.file_name()).map_or(String::new(), |f| format!("docs/work/{}", f.to_string_lossy()));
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
