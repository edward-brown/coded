//! Drawing pipelines: the lists, a run's stages, its logs, and the approval window.
use super::*;
use crate::app::{Approve, LogRow, PipeTab};
use crate::pipes::{Change, Inside, Mark, Stage, State};

/// Rows of facts above the stages.
pub const STAGES_FROM: usize = 4;

pub fn mark(s: State, frame: usize) -> (&'static str, Color) {
    match s {
        State::Waiting => ("?", AMBER),
        State::Running => (SPINNER[frame % SPINNER.len()], BLUE),
        State::Passed => ("✓", GREEN),
        State::Partly => ("✓", AMBER),
        State::Failed => ("✗", RED),
        State::Cancelled => ("⊘", DIM),
        State::Skipped => ("-", FAINT),
        State::NotStarted => ("○", FAINT),
    }
}

fn took(secs: i64) -> String {
    match secs {
        ..=0 => String::new(),
        s if s < 60 => format!("{s}s"),
        s if s < 3600 => format!("{}m {}s", s / 60, s % 60),
        s => format!("{}h {}m", s / 3600, s % 3600 / 60),
    }
}

fn time_taken(started: i64, finished: i64) -> String {
    if started == 0 { String::new() } else { took(if finished > 0 { finished } else { crate::app::now() } - started) }
}

pub fn list_height(app: &App) -> u16 {
    app.pipes.list.as_ref().map_or(1, Vec::len) as u16
}

pub fn draw_list(app: &mut App, buf: &mut Buffer, area: Rect) {
    let head = inset(area, 1);
    prs::draw_switch(app, buf, head);
    let Some(list) = app.pipes.list.as_ref().filter(|l| !l.is_empty()) else {
        let (text, colour) = match (&app.pipes.list, &app.pipes.problem) {
            (None, Some(_)) => ("Couldn't get them. R tries again.", AMBER),
            (None, None) => ("Asking Azure DevOps", FAINT),
            _ => ("This repository has no pipelines.", FAINT),
        };
        put(buf, head, 0, 1, text, fg(colour));
        return;
    };
    let height = area.height as usize - 1;
    let scroll = app.pipes.list_scroll.min(list.len().saturating_sub(height));
    for (y, p) in list.iter().skip(scroll).take(height).enumerate() {
        let line = Rect { y: area.y + 1 + y as u16, height: 1, ..area };
        let on = app.pipes.selected == Some(p.id);
        if on {
            fill(buf, line, SELECTED);
        }
        let line = inset(line, 1);
        if let Some(s) = app.pipes.pipeline_state(p.id) {
            let (glyph, colour) = mark(s, app.frame);
            put(buf, line, 0, 0, glyph, fg(colour).add_modifier(Modifier::BOLD));
        }
        let when = app.pipes.last_run(p.id).map_or(String::new(), |r| age(crate::app::now() - r.started));
        let style = if on { fg(WHITE).add_modifier(Modifier::BOLD) } else { fg(TEXT) };
        put(buf, line, 2, 0, &fit(&p.name, line.width.saturating_sub(3 + width(&when))), style);
        put_right(buf, line, 0, &when, fg(DIM));
    }
    app.pipes.list_scroll = scroll;
}

/// The runs of the pipeline you're on. The first row is the heading.
pub fn draw_runs(app: &mut App, buf: &mut Buffer, head: Rect, area: Rect) {
    let head = inset(head, 1);
    put(buf, head, 0, 0, "Runs", fg(WHITE).add_modifier(Modifier::BOLD | Modifier::UNDERLINED));
    let runs = app.pipes.runs();
    if runs.is_empty() && app.pipes.selected.is_some() {
        put(buf, inset(area, 1), 0, 0, "No runs yet.", fg(FAINT));
    }
    let height = area.height as usize;
    let mut scroll = app.pipes.run_scroll.min(runs.len().saturating_sub(height));
    if std::mem::take(&mut app.pipes.follow_run)
        && let Some(at) = app.pipes.runs().iter().position(|r| Some(r.id) == app.pipes.run)
    {
        scroll = scroll.min(at).max((at + 1).saturating_sub(height));
    }
    app.pipes.run_scroll = scroll;
    for (y, r) in app.pipes.runs().iter().skip(scroll).take(height).enumerate() {
        let line = Rect { y: area.y + y as u16, height: 1, ..area };
        let on = app.pipes.run == Some(r.id);
        if on {
            fill(buf, line, SELECTED);
        }
        let line = inset(line, 1);
        let state = app.pipes.state(r);
        let (glyph, colour) = mark(state, app.frame);
        put(buf, line, 0, 0, glyph, fg(colour).add_modifier(Modifier::BOLD));
        let style = if on { fg(WHITE).add_modifier(Modifier::BOLD) } else { fg(TEXT) };
        let x = put(buf, line, 2, 0, &fit(&r.number, line.width.saturating_sub(7)), style) + 2;
        let yours = app.pipes.for_you(r.id);
        let failed = app.pipes.stages.get(&r.id).and_then(|all| all.iter().find(|s| s.state == State::Failed));
        let (note, colour) = match (yours, failed) {
            (0, Some(s)) => (s.name.clone(), RED),
            (0, None) => (r.branch.clone(), DIM),
            (n, _) => (format!("{n} for you"), AMBER),
        };
        let room = line.width.saturating_sub(x + 4);
        let note = fit(&note, room);
        put(buf, line, line.width.saturating_sub(4 + width(&note)), 0, &note, fg(colour));
        put_right(buf, line, 0, &age(crate::app::now() - r.started), fg(DIM));
    }
}

pub fn draw_title(app: &mut App, buf: &mut Buffer, title: Rect) {
    let Some(r) = app.pipes.current() else { return };
    let (text, colour) = match app.pipes.state(r) {
        State::Waiting => ("needs your approval", AMBER),
        State::Running => ("running", BLUE),
        State::Passed => ("passed", GREEN),
        State::Partly => ("passed in part", AMBER),
        State::Failed => ("failed", RED),
        State::Cancelled => ("cancelled", DIM),
        State::Skipped | State::NotStarted => ("not started", DIM),
    };
    let tabs = [("Stages", PipeTab::Stages), ("Log", PipeTab::Log), ("What's in it", PipeTab::Inside)];
    let room = title.width.saturating_sub(31 + width(text) + 2);
    let x = put(buf, title, 0, 0, &fit(&r.number, room), fg(WHITE).add_modifier(Modifier::BOLD));
    put(buf, title, x + 2, 0, text, fg(colour));
    let on = app.pipes.tab;
    segments(buf, title, &tabs.map(|(t, b)| (t, b == on, Button::PipeTab(b))), &mut app.buttons);
}

pub fn draw_main(app: &mut App, buf: &mut Buffer, area: Rect) {
    let area = inset(area, 1);
    let mut say = |lines: &[(String, Color)]| {
        let mut y = 1;
        for (text, colour) in lines {
            for l in crate::review::words(text, area.width as usize) {
                put(buf, area, 0, y, &l, fg(*colour));
                y += 1;
            }
        }
    };
    let Some(run) = app.pipes.current() else {
        return match (&app.pipes.problem, &app.pipes.list) {
            (Some(e), None) => say(&[("Couldn't get your pipelines from Azure DevOps.".into(), TEXT), (String::new(), TEXT), (e.clone(), AMBER)]),
            (_, None) => {}
            _ => say(&[("Pick a pipeline on the left.".into(), DIM)]),
        };
    };
    if let Some(e) = app.pipes.problems.get(&run.id).filter(|_| app.pipes.stages().is_empty()) {
        return say(&[("Couldn't get this run's stages.".into(), TEXT), (String::new(), TEXT), (e.clone(), AMBER)]);
    }
    if app.pipes.tab == PipeTab::Inside {
        return draw_inside(app, buf, area);
    }
    if !app.pipes.stages.contains_key(&run.id) {
        return say(&[("Getting its stages".into(), FAINT)]);
    }
    match app.pipes.tab {
        PipeTab::Log => draw_log(app, buf, area),
        _ => draw_stages(app, buf, area),
    }
}

fn draw_stages(app: &mut App, buf: &mut Buffer, area: Rect) {
    let Some(run) = app.pipes.current().cloned() else { return };
    let stages = app.pipes.stages().to_vec();
    let height = area.height as usize;
    let at = STAGES_FROM + app.pipes.stage;
    let mut scroll = app.pipes.scroll.min((STAGES_FROM + stages.len()).saturating_sub(height));
    scroll = scroll.max((at + 1).saturating_sub(height)).min(at);
    if app.pipes.stage == 0 {
        scroll = 0;
    }
    app.pipes.scroll = scroll;
    let row = |n: usize| n.checked_sub(scroll).filter(|y| *y < height).map(|y| y as u16);
    let mut fact = |n: usize, what: &str, parts: &[(String, Color)]| {
        let Some(y) = row(n) else { return };
        put(buf, area, 0, y, what, fg(DIM));
        let mut x = 14;
        for (t, c) in parts {
            x = put(buf, area, x, y, &fit(t, area.width.saturating_sub(x)), fg(*c));
        }
    };
    fact(0, "Started by", &[(format!("{}, {}", run.by, ago(run.started)), TEXT)]);
    let build = match app.pipes.builds.get(&run.id) {
        Some(b) => vec![(b.number.clone(), TEAL), (format!("  from {}", b.branch), DIM)],
        None => vec![(format!("from {}", run.branch), DIM)],
    };
    fact(1, "Build", &build);
    let done = stages.iter().filter(|s| !matches!(s.state, State::Waiting | State::Running | State::NotStarted)).count();
    fact(2, "Finished", &[(format!("{done} of {} stage{}", stages.len(), if stages.len() == 1 { "" } else { "s" }), TEXT)]);
    let name_width = stages.iter().map(|s| width(&s.name)).max().unwrap_or(0).min(area.width * 2 / 5);
    for (i, s) in stages.iter().enumerate() {
        let Some(y) = row(STAGES_FROM + i) else { continue };
        let on = i == app.pipes.stage;
        if on {
            fill(buf, Rect { x: area.x - 1, y: area.y + y, width: area.width + 2, height: 1 }, SELECTED);
        }
        let (glyph, colour) = mark(s.state, app.frame);
        put(buf, area, 0, y, glyph, fg(colour).add_modifier(Modifier::BOLD));
        put(buf, area, 2, y, &fit(&s.name, name_width), if on { fg(WHITE).add_modifier(Modifier::BOLD) } else { fg(TEXT) });
        let time = time_taken(s.started, s.finished);
        let time = if s.state == State::Waiting { String::new() } else { time };
        let mut end = area.width.saturating_sub(width(&time));
        put(buf, area, end, y, &time, fg(DIM));
        if on && s.for_you() > 0 {
            let button = " A approve ";
            end = end.saturating_sub(width(button));
            put(buf, area, end, y, button, fg(BG).bg(AMBER).add_modifier(Modifier::BOLD));
            app.buttons.push((Rect { x: area.x + end, y: area.y + y, width: width(button), height: 1 }, Button::Approve));
        }
        let (said, colour) = said(s);
        let x = 2 + name_width + 3;
        put(buf, area, x, y, &fit(&said, end.saturating_sub(x + 1)), fg(colour));
    }
}

/// What there is to say about a stage beyond its mark.
fn said(s: &Stage) -> (String, Color) {
    match s.state {
        State::Waiting if s.approvals.is_empty() => ("waiting for a check to finish".into(), DIM),
        State::Waiting => {
            let since = s.approvals.iter().map(|a| a.since).filter(|t| *t > 0).min().map_or(String::new(), |t| format!(", {}", age(crate::app::now() - t)));
            match s.for_you() {
                0 => (format!("waiting for someone else to approve{since}"), DIM),
                _ => (format!("waiting for you{since}"), AMBER),
            }
        }
        State::Running => {
            let at = s.steps.iter().position(|t| t.state == State::Running);
            (at.map_or("running".into(), |i| format!("{}, step {} of {}", s.steps[i].name, i + 1, s.steps.len())), BLUE)
        }
        State::Failed if s.error.is_empty() => ("failed".into(), RED),
        State::Failed => (s.error.clone(), RED),
        State::Partly => ("finished with warnings".into(), DIM),
        State::Cancelled => ("cancelled".into(), DIM),
        State::Skipped => ("skipped".into(), DIM),
        State::NotStarted => ("not started".into(), DIM),
        State::Passed => (String::new(), DIM),
    }
}

fn draw_log(app: &mut App, buf: &mut Buffer, area: Rect) {
    let Some(stage) = app.pipes.current_stage().cloned() else { return };
    let rows = app.pipes.log_rows();
    if rows.is_empty() {
        put(buf, area, 0, 1, &format!("{} hasn't run any steps.", stage.name), fg(DIM));
        return;
    }
    let height = area.height as usize;
    app.pipes.row = app.pipes.row.min(rows.len() - 1);
    let at = app.pipes.row;
    let mut scroll = app.pipes.scroll.min(rows.len().saturating_sub(height));
    if at < scroll || at >= scroll + height {
        scroll = at.saturating_sub(height * 2 / 3).min(rows.len().saturating_sub(height));
    }
    app.pipes.scroll = scroll;
    let run = app.pipes.run.unwrap_or(0);
    for (y, row) in rows.iter().enumerate().skip(scroll).take(height).map(|(i, r)| (i - scroll, r)) {
        let line = Rect { x: area.x - 1, y: area.y + y as u16, width: area.width + 2, height: 1 };
        let y = y as u16;
        let on = y as usize + scroll == at;
        match *row {
            LogRow::Job(i) => {
                put(buf, area, 0, y, &fit(&stage.steps[i].job, area.width), fg(FAINT));
            }
            LogRow::Step(i) => {
                let s = &stage.steps[i];
                let open = app.pipes.opened.contains(&s.id);
                if open {
                    fill(buf, line, FAINT_SELECTED);
                }
                put(buf, area, 0, y, if open { "▾" } else { "▸" }, fg(FAINT));
                let (glyph, colour) = mark(s.state, app.frame);
                put(buf, area, 2, y, glyph, fg(colour).add_modifier(Modifier::BOLD));
                let time = if s.state == State::Skipped { "skipped".into() } else { time_taken(s.started, s.finished) };
                let style = if open { fg(WHITE).add_modifier(Modifier::BOLD) } else { fg(TEXT) };
                put(buf, area, 4, y, &fit(&s.name, area.width.saturating_sub(5 + width(&time))), style);
                put_right(buf, area, y, &time, fg(DIM));
            }
            LogRow::Line(i, n) => {
                let Some((kind, text)) = app.pipes.line(i, n) else { continue };
                let colour = match kind {
                    Mark::Plain => TEXT,
                    Mark::Heading => TEAL,
                    Mark::Warning => AMBER,
                    Mark::Error => RED,
                };
                if *kind == Mark::Error {
                    fill(buf, line, REMOVED);
                }
                let number = (n + 1).to_string();
                put(buf, area, 9u16.saturating_sub(width(&number)), y, &number, fg(FAINT));
                put(buf, area, 11, y, &fit(text, area.width.saturating_sub(11)), fg(colour));
            }
            LogRow::Missing(i) => {
                let s = &stage.steps[i];
                let (text, colour) = match s.log.map(|l| app.pipes.logs.get(&(run, l))) {
                    None if s.state == State::Running => ("Its log arrives when the step finishes.".into(), FAINT),
                    None => ("It has no log.".into(), FAINT),
                    Some(None) => ("Getting the log".into(), FAINT),
                    Some(Some(Ok(_))) => ("Its log is empty.".into(), FAINT),
                    Some(Some(Err(e))) => (format!("Couldn't get the log: {e}"), AMBER),
                };
                put(buf, area, 11, y, &fit(&text, area.width.saturating_sub(11)), fg(colour));
            }
        }
        if on {
            buf.set_style(line, Style::new().bg(SELECTED));
        }
    }
}

type Rows = Vec<Vec<(String, Color)>>;

/// What changes between two builds, as rows.
fn inside_rows(i: &Inside, most: usize) -> Rows {
    let mut rows = Rows::new();
    let list = |rows: &mut Rows, changes: &[Change]| {
        for c in changes.iter().take(most) {
            let pr = if c.pr.is_empty() { String::new() } else { format!("#{}", c.pr) };
            rows.push(vec![(format!("{pr:<6}"), FAINT), (c.title.clone(), TEXT), (format!("  {}", c.author), DIM)]);
        }
        if changes.len() > most {
            rows.push(vec![(format!("and {} more", changes.len() - most), DIM)]);
        }
    };
    if i.added.is_empty() && i.lost.is_empty() {
        rows.push(vec![("Nothing is different. It's the same code.".into(), DIM)]);
    }
    if !i.lost.is_empty() {
        let s = if i.lost.len() == 1 { "" } else { "s" };
        rows.push(vec![(format!("This would take {} change{s} away, as {} doesn't have them:", i.lost.len(), i.now.number), RED)]);
        list(&mut rows, &i.lost);
        if !i.added.is_empty() {
            rows.push(vec![]);
            rows.push(vec![("And add:".into(), DIM)]);
        }
    }
    list(&mut rows, &i.added);
    if !i.migrations.is_empty() {
        let s = if i.migrations.len() == 1 { "" } else { "s" };
        rows.push(vec![(format!("{} database change{s}  ", i.migrations.len()), AMBER), (i.migrations.join(", "), DIM)]);
    }
    rows
}

fn put_rows(buf: &mut Buffer, area: Rect, from: u16, rows: &[Vec<(String, Color)>]) {
    for (y, row) in rows.iter().enumerate().take(area.height.saturating_sub(from) as usize) {
        let mut x = 0;
        for (text, colour) in row {
            x = put(buf, area, x, from + y as u16, &fit(text, area.width.saturating_sub(x)), fg(*colour));
        }
    }
}

fn draw_inside(app: &mut App, buf: &mut Buffer, area: Rect) {
    let Some(run) = app.pipes.current() else { return };
    let rows = match app.pipes.inside.get(&(run.id, None)) {
        None => vec![vec![("Comparing it with the last run that passed".into(), FAINT)]],
        Some(Err(e)) => vec![vec![("Couldn't compare it.".into(), TEXT)], vec![], vec![(e.clone(), AMBER)]],
        Some(Ok(None)) => vec![vec![("There's no earlier run that passed to compare it with.".into(), DIM)]],
        Some(Ok(Some(i))) => {
            let mut rows = vec![vec![("Since ".into(), DIM), (i.was.number.clone(), TEAL), (", the last run that passed".into(), DIM)], vec![]];
            rows.extend(inside_rows(i, usize::MAX));
            rows
        }
    };
    let area = Rect { y: area.y + 1, height: area.height.saturating_sub(1), ..area };
    app.pipes.scroll = app.pipes.scroll.min(rows.len().saturating_sub(area.height as usize));
    put_rows(buf, area, 0, &rows[app.pipes.scroll..]);
}

pub fn draw_approve(app: &App, buf: &mut Buffer, all: Rect, a: &Approve) -> Option<Position> {
    let bold = fg(WHITE).add_modifier(Modifier::BOLD);
    let on = &a.items[a.at];
    let key = |i: usize| (a.run.id, Some(a.items[i].key.clone()));
    let rows = match app.pipes.inside.get(&key(a.at)) {
        None => vec![vec![("Working out what's there now".into(), FAINT)]],
        Some(Err(e)) => vec![vec![(format!("Couldn't work out what this changes: {e}"), AMBER)]],
        Some(Ok(None)) => vec![vec![("None of this pipeline's recent runs has reached it.".into(), DIM)]],
        Some(Ok(Some(i))) => inside_rows(i, 8),
    };
    let shown = a.items.len().min(8) as u16;
    let h = shown + rows.len() as u16 + 12;
    let w = popup(buf, all, 90, h);
    let number = app.pipes.builds.get(&a.run.id).map_or(&a.run.number, |b| &b.number);
    let pipeline = app.pipes.list.iter().flatten().find(|p| p.id == a.run.pipeline).map_or("", |p| &p.name);
    let x = put(buf, w, 0, 0, &fit(&format!("Approve or reject {number}"), w.width), bold);
    put(buf, w, x + 2, 0, &fit(pipeline, w.width.saturating_sub(x + 2)), fg(DIM));
    let scroll = (a.at + 1).saturating_sub(shown as usize);
    for (y, (i, item)) in a.items.iter().enumerate().skip(scroll).take(shown as usize).enumerate() {
        let y = y as u16 + 2;
        if i == a.at {
            fill(buf, Rect { y: w.y + y, height: 1, ..w }, SELECTED);
        }
        put(buf, w, 0, y, if item.ticked { "[x]" } else { "[ ]" }, fg(if item.ticked { AMBER } else { DIM }));
        put(buf, w, 4, y, &fit(&item.name, 28), fg(if i == a.at { WHITE } else { TEXT }));
        if let Some(Ok(Some(c))) = app.pipes.inside.get(&key(i)) {
            let x = put(buf, w, 34, y, &fit(&c.was.number, 16), fg(DIM));
            let x = put(buf, w, x, y, " → ", fg(DIM));
            put(buf, w, x, y, &fit(&c.now.number, 16), fg(if c.lost.is_empty() { TEXT } else { RED }));
        }
        if item.since > 0 {
            put_right(buf, w, y, &format!("waiting {}", age(crate::app::now() - item.since)), fg(DIM));
        }
    }
    let y = shown + 3;
    put(buf, w, 0, y, &fit(&format!("What this changes on {}", on.name), w.width), fg(DIM));
    // Always leaves room for the question, however small the window is.
    let space = Rect { height: w.height.saturating_sub(5), ..w };
    put_rows(buf, space, y + 1, &rows);
    let y = w.height.saturating_sub(5);
    let x = put(buf, w, 0, y, "Comment  ", fg(DIM));
    let room = (w.width - x).saturating_sub(1) as usize;
    let tail: String = a.comment.chars().skip(a.comment.chars().count().saturating_sub(room)).collect();
    let end = if a.comment.is_empty() && !a.typing { put(buf, w, x, y, "none", fg(FAINT)) } else { put(buf, w, x, y, &tail, fg(TEXT)) };
    let names: Vec<&str> = a.items.iter().filter(|i| i.ticked).map(|i| i.name.as_str()).collect();
    let ask = |yes: &str| format!("{yes} {}?", names.join(" and "));
    let y = w.height.saturating_sub(3);
    match a.asking {
        _ if a.sending => drop(put(buf, w, 0, y, "Telling Azure DevOps", fg(DIM))),
        Some(approve) => {
            let (question, after) = if approve { (ask("Approve"), "It can start straight away.") } else { (ask("Reject"), "It won't run.") };
            fill(buf, Rect { y: w.y + y, height: 2, ..w }, rgb(0x3a3123));
            put(buf, w, 1, y, &fit(&question, w.width - 2), fg(AMBER).add_modifier(Modifier::BOLD));
            put(buf, w, 1, y + 1, &format!("{after}    y yes    n no"), fg(AMBER));
        }
        None => {
            let keys = if a.typing { "Enter keeps the comment" } else { "Space tick    c comment    Enter approve    X reject    Esc cancel" };
            put(buf, w, 0, y + 1, keys, fg(DIM));
        }
    }
    a.typing.then(|| Position { x: w.x + end, y: w.y + w.height.saturating_sub(5) })
}
