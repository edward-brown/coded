//! Drawing the settings page, and the preview of what a setting does.
use super::*;
use crate::app::{Bit, Page, SettingRow, setting_rows};
use crate::envs::{Slot, Sorted};
use crate::naming;
use crate::plan::Plan;
use crate::settings::{self as set, From, How, Id, Part, Section, Settings, Who};

type Spans = Vec<(Style, String)>;

const LEFT: u16 = 31;

fn bold() -> Style {
    fg(WHITE).add_modifier(Modifier::BOLD)
}

pub fn draw(app: &mut App, buf: &mut Buffer, body: Rect) -> Option<Position> {
    let mut page = app.settings.take()?;
    let cursor = draw_page(app, &mut page, buf, body);
    app.settings = Some(page);
    cursor
}

fn draw_page(app: &App, p: &mut Page, buf: &mut Buffer, body: Rect) -> Option<Position> {
    let s = set::get();
    let section = p.at.section();
    let left = Rect { width: LEFT, ..body };
    let right = Rect { x: body.x + LEFT + 1, width: body.width - LEFT - 1, ..body };
    draw_sections(p, &s, section, buf, left);
    for y in body.y..body.bottom() {
        buf[(body.x + LEFT, y)].set_symbol("│").set_fg(LINE);
    }
    buf[(body.x + LEFT, body.y - 1)].set_symbol("┬");
    for x in right.x..right.right() {
        buf[(x, right.y + 1)].set_symbol("─").set_fg(LINE);
    }
    let title = inset(Rect { height: 1, ..right }, 1);
    put(buf, title, 0, 0, section.name(), bold());
    let changed = s.changed(section);
    let sorted = if section == Section::Aws { app.tried_aws(p) } else { Sorted::default() };
    if section == Section::Aws && !s.aws().parts.is_empty() {
        let (text, colour) = aws_said(app, &sorted);
        put_right(buf, title, 0, &fit(&text, title.width.saturating_sub(6)), fg(colour));
    } else if changed > 0 {
        put_right(buf, title, 0, &format!("{changed} changed by you"), fg(DIM));
    }

    let mut main = Rect { y: right.y + 2, height: right.height.saturating_sub(2), ..right };
    if app.settings_preview {
        let rows = if section == Section::Aws && p.at.kept().is_some() { aws_preview(app, p, &s, &sorted) } else { preview(app, &s, p.at) };
        // Beside the settings where there's room, or else under them.
        let area = if main.width >= 100 {
            let w = (main.width * 45 / 100).min(60);
            let a = Rect { x: main.right() - w, width: w, ..main };
            main.width -= w + 1;
            for y in a.y..a.bottom() {
                buf[(a.x - 1, y)].set_symbol("│").set_fg(LINE);
            }
            buf[(a.x - 1, a.y - 1)].set_symbol("┬");
            a
        } else {
            let h = (rows.len() as u16 + 2).min(main.height / 2);
            let a = Rect { y: main.bottom() - h, height: h, ..main };
            main.height -= h;
            a
        };
        fill(buf, area, PANEL);
        let area = inset(area, 2);
        put(buf, area, 0, 1, if p.at.kept().is_some() { "What it finds" } else { "What it does" }, fg(DIM));
        for (y, spans) in rows.iter().enumerate() {
            let mut x = 0;
            for (style, text) in spans {
                x = put(buf, area, x, 3 + y as u16, text, *style);
            }
        }
    }
    draw_rows(app, p, &s, section, &sorted, buf, main)
}

fn draw_sections(p: &mut Page, s: &Settings, on: Section, buf: &mut Buffer, area: Rect) {
    put(buf, inset(area, 1), 0, 0, "Settings", bold());
    p.sections.clear();
    for (i, section) in Section::ALL.into_iter().enumerate() {
        let line = Rect { y: area.y + 2 + i as u16, height: 1, ..area };
        if line.y >= area.bottom() {
            return;
        }
        if section == on {
            fill(buf, line, SELECTED);
        }
        let text = inset(line, 1);
        put(buf, text, 0, 0, section.name(), if section == on { bold() } else { fg(TEXT) });
        let n = s.changed(section);
        if n > 0 {
            put_right(buf, text, 0, &n.to_string(), fg(AMBER));
        }
        p.sections.push((line, section));
    }
    if area.height < 16 {
        return;
    }
    let low = inset(Rect { y: area.bottom() - 4, height: 3, ..area }, 1);
    put(buf, low, 0, 0, "Saving to", fg(DIM));
    let mut x = 0;
    // Some things are only ever kept in one of them.
    let in_repo = p.at.kept().unwrap_or(p.in_repo);
    for (name, lit) in [(" Just me ", !in_repo), (" This repo ", in_repo)] {
        x = put(buf, low, x, 1, name, if lit { bold().bg(SELECTED) } else { fg(DIM) }) + 1;
    }
    let file = if in_repo {
        ".coded.toml".into()
    } else {
        let f = s.mine_file().map_or("~/.config/coded/settings.toml".to_string(), |f| f.to_string_lossy().into_owned());
        let home = std::env::var("HOME").unwrap_or_default();
        f.strip_prefix(&home).filter(|_| !home.is_empty()).map_or(f.clone(), |r| format!("~{r}"))
    };
    put(buf, low, 0, 2, &fit_left(&file, low.width), fg(FAINT));
}

enum Line {
    Text(String, Style),
    Row(SettingRow),
}

fn draw_rows(app: &App, p: &mut Page, s: &Settings, section: Section, sorted: &Sorted, buf: &mut Buffer, area: Rect) -> Option<Position> {
    let room = area.width.saturating_sub(4) as usize;
    let mut lines: Vec<Line> = Vec::new();
    let note = |lines: &mut Vec<Line>, text: &str, style: Style, indent: &str| {
        lines.extend(crate::review::words(text, room - indent.len()).into_iter().map(|l| Line::Text(format!("{indent}{l}"), style)));
    };
    let mut group = "";
    // The lines that go with the row you're on.
    let mut own = 0..0;
    let envs = if section == Section::Aws { app.env_keys() } else { vec![] };
    let rows = setting_rows(section, p.open, envs.len());
    for row in &rows {
        if let SettingRow::Set(id) = row
            && id.spec().group != group
        {
            group = id.spec().group;
            if !lines.is_empty() {
                lines.push(Line::Text(String::new(), fg(DIM)));
            }
            lines.push(Line::Text(group.into(), bold()));
        }
        let heading = match row {
            SettingRow::AwsPart(0) => "Parts of an environment",
            SettingRow::AddPart if s.aws().parts.is_empty() => "Or write them yourself",
            SettingRow::Suggest => "Your environments",
            SettingRow::AwsGroup(0) => "Groups, where the first that fits wins",
            SettingRow::AddGroup if s.aws().groups.is_empty() => "Groups",
            SettingRow::AwsEnv(0) => "Environments",
            _ => "",
        };
        if !heading.is_empty() {
            lines.push(Line::Text(String::new(), fg(DIM)));
            lines.push(Line::Text(heading.into(), bold()));
        }
        if *row == SettingRow::AddType {
            lines.push(Line::Text(String::new(), fg(DIM)));
        }
        let from = lines.len();
        lines.push(Line::Row(*row));
        if *row != p.at {
            continue;
        }
        note(&mut lines, &help(app, s, *row, p.in_repo), fg(DIM), "  ");
        if let Some(e) = &p.problem {
            note(&mut lines, e, fg(AMBER), "  ");
        }
        own = from..lines.len();
    }
    let after: &[&str] = match section {
        Section::Next => &["In these, {ticket} is the ticket and {title} its short name. Between phases, {done} is the phase that's just finished and {next} is the one to start. An empty one has no next step."],
        Section::Types => &["A session is named and coloured by the command it ran. If it ran several of these, the last one you typed counts. Research, Plan and Implement are the stages of a ticket, so they can be changed but not removed."],
        Section::Azure if s.on(Id::Azure) && app.prs.remote.is_none() => &["This repository's origin isn't in Azure DevOps, so there's nothing to show. GitHub isn't supported yet."],
        Section::Aws if app.aws.signed_out => &["You're signed out of AWS. Ctrl-G A signs in."],
        Section::Aws if s.aws().parts.is_empty() => &["coded needs to know which names in AWS go together. What you say is kept in .coded.toml, so once it's committed the rest of your team has it too. Your profile stays with you.", "coded only ever looks. It can't change anything in AWS."],
        _ => &[],
    };
    for t in after {
        lines.push(Line::Text(String::new(), fg(DIM)));
        note(&mut lines, t, fg(DIM), "");
    }

    let height = area.height as usize;
    p.scroll = p.scroll.min(lines.len().saturating_sub(height));
    if std::mem::take(&mut p.follow) {
        // With the heading above it.
        p.scroll = p.scroll.min(own.start.saturating_sub(2)).max((own.end).saturating_sub(height)).min(own.start);
    }
    p.drawn.clear();
    let name = |r: &SettingRow| match r {
        SettingRow::Set(id) => width(id.spec().label),
        SettingRow::Type(t) => width(&s.types()[*t].name) + 2,
        SettingRow::Part(..) => 10,
        SettingRow::AwsPart(i) => width(&s.aws().parts[*i].name),
        SettingRow::AwsPartBit(_, Bit::Only) => 18,
        SettingRow::AwsGroup(i) => width(&s.aws().groups[*i].name),
        // As its parts do, set in under an environment.
        SettingRow::AwsEnv(i) => app.aws.env(&envs[*i]).map_or(0, |e| width(&e.name).min(24)),
        SettingRow::AwsEnvBit(_, Bit::Has(i)) => width(&s.aws().parts[*i].name) + 2,
        _ => 0,
    };
    // What's in AWS has columns of its own, as its names are shorter than the settings'.
    let ours = |r: &&SettingRow| r.kept().is_none() || **r == SettingRow::Profile;
    let widest = |all: Vec<&SettingRow>, least: u16| all.into_iter().map(name).max().unwrap_or(0).max(least).min(area.width / 2) + 3;
    let col = widest(rows.iter().filter(ours).collect(), 18);
    let aws_col = widest(rows.iter().filter(|r| !ours(r)).collect(), 14);
    let mut cursor = None;
    for (y, (i, l)) in lines.iter().enumerate().skip(p.scroll).take(height).enumerate() {
        let line = Rect { y: area.y + y as u16, height: 1, ..area };
        if own.contains(&i) {
            fill(buf, line, SELECTED);
        }
        match l {
            Line::Text(t, style) => drop(put(buf, inset(line, 1), 0, 0, t, *style)),
            Line::Row(r) => {
                p.drawn.push((line, *r));
                let typing = p.typing.as_deref().filter(|_| *r == p.at);
                let line = inset(line, 1);
                let on = *r == p.at;
                cursor = cursor.or(if r.kept().is_some() { draw_aws_row(app, s, sorted, &envs, *r, on, typing, if *r == SettingRow::Profile { col } else { aws_col }, buf, line) } else { draw_row(s, *r, on, typing, col, buf, line) });
            }
        }
    }
    cursor
}

/// The AWS rows, which come from the repository and are checked against what's there.
#[allow(clippy::too_many_arguments)]
fn draw_aws_row(app: &App, s: &Settings, sorted: &Sorted, envs: &[String], row: SettingRow, on: bool, typing: Option<&str>, col: u16, buf: &mut Buffer, a: Rect) -> Option<Position> {
    const KIND: u16 = 13;
    let label = if on { bold() } else { fg(TEXT) };
    let c = s.aws();
    let known = app.aws.things.is_some();
    let typed = |buf: &mut Buffer, x: u16, t: &str, tag: u16| {
        let end = put(buf, a, x, 0, &fit_left(t, a.width.saturating_sub(x + tag + 2)), fg(WHITE));
        Some(Position::new(a.x + end.min(a.width - 1), a.y))
    };
    let turns = |buf: &mut Buffer, x: u16| {
        if on && typing.is_none() && x + 5 < a.width {
            put(buf, a, x + 2, 0, "‹ ›", fg(DIM));
        }
    };
    let having = |i: usize| sorted.envs.iter().filter(|e| matches!(e.parts.get(i), Some(Slot::Thing(_) | Slot::NotHad))).count();
    let part_count = |i: usize| if known { (having(i).to_string(), if having(i) == sorted.envs.len() && having(i) > 0 { GREEN } else { AMBER }) } else { (String::new(), DIM) };
    let group_count = |i: usize| if known { sorted.envs.iter().filter(|e| e.group == Some(i)).count().to_string() } else { String::new() };
    match row {
        SettingRow::Profile => {
            put(buf, a, 0, 0, "Profile", label);
            let name = s.profile();
            let x = put(buf, a, col, 0, &fit(name.unwrap_or("none yet"), a.width.saturating_sub(col + 10)), fg(if name.is_some() { TEAL } else { AMBER }));
            let role = app.aws.profiles.iter().find(|p| Some(p.name.as_str()) == name).map_or("", |p| &p.role);
            if x + 12 + width(role) <= a.width {
                put(buf, a, x + 2, 0, role, fg(DIM));
            }
            put_right(buf, a, 0, "only you", fg(BLUE));
        }
        SettingRow::Suggest => drop(put(buf, a, 0, 0, "Work it out from the names in AWS", label)),
        SettingRow::AddPart | SettingRow::AddGroup => {
            let what = if row == SettingRow::AddPart { "+ Add a part" } else { "+ Add a group" };
            let x = put(buf, a, 0, 0, if typing.is_some() { "+ Called" } else { what }, if on { bold() } else { fg(DIM) }) + 2;
            return typing.and_then(|t| typed(buf, x, t, 0));
        }
        SettingRow::AwsPart(i) => {
            let p = &c.parts[i];
            put(buf, a, 0, 0, &fit(&p.name, col - 1), label);
            put(buf, a, col, 0, p.kind.name(), fg(DIM));
            aws::put_pattern(buf, a, col + KIND, 0, &p.names, a.width.saturating_sub(col + KIND + 4));
            let (n, colour) = part_count(i);
            put_right(buf, a, 0, &n, fg(colour));
        }
        SettingRow::AwsPartBit(i, b) => {
            let p = &c.parts[i];
            let (name, value) = match b {
                Bit::Name => ("Called", p.name.as_str()),
                Bit::Kind => ("Kind", p.kind.name()),
                Bit::Logs => ("Logs", p.logs.as_str()),
                Bit::Only => ("Only lines where", p.only.as_str()),
                _ => ("Names", p.names.as_str()),
            };
            put(buf, a, 2, 0, name, label);
            let (n, colour) = if b == Bit::Names { part_count(i) } else { (String::new(), DIM) };
            put_right(buf, a, 0, &n, fg(colour));
            if let Some(t) = typing {
                return typed(buf, col, t, 3);
            }
            let room = a.width.saturating_sub(col + 4);
            let own = match p.kind {
                _ if b == Bit::Only => "any",
                crate::envs::Kind::Beanstalk | crate::envs::Kind::Lambda => "found by itself",
                _ => "not known",
            };
            let x = if value.is_empty() { put(buf, a, col, 0, &fit(own, room), fg(FAINT)) } else { aws::put_pattern(buf, a, col, 0, value, room) };
            if b == Bit::Kind {
                turns(buf, x);
            }
        }
        SettingRow::AwsGroup(i) => {
            let g = &c.groups[i];
            put(buf, a, 0, 0, &fit(&g.name, col - 1), label);
            put(buf, a, col, 0, &fit(&g.envs, a.width.saturating_sub(col + 10)), fg(TEAL));
            put_right(buf, a, 0, &group_count(i), fg(GREEN));
            if g.live {
                put(buf, a, a.width.saturating_sub(8), 0, "live", fg(AMBER));
            }
        }
        SettingRow::AwsGroupBit(i, b) => {
            let g = &c.groups[i];
            let (name, value, colour) = match b {
                Bit::Name => ("Called", g.name.as_str(), TEAL),
                Bit::Live => ("Real customers", if g.live { "on" } else { "off" }, if g.live { AMBER } else { DIM }),
                _ => ("Environments", g.envs.as_str(), TEAL),
            };
            put(buf, a, 2, 0, name, label);
            if b == Bit::Envs {
                put_right(buf, a, 0, &group_count(i), fg(GREEN));
            }
            if let Some(t) = typing {
                return typed(buf, col, t, 3);
            }
            let x = put(buf, a, col, 0, &fit(value, a.width.saturating_sub(col + 4)), fg(colour));
            if b == Bit::Live {
                turns(buf, x);
            }
        }
        SettingRow::AwsEnv(i) => {
            let key = &envs[i];
            let by_hand = c.own.iter().find(|o| o.key.eq_ignore_ascii_case(key));
            let (name, said, colour) = match sorted.envs.iter().find(|e| e.key == *key) {
                Some(e) if e.missing() => (e.name.clone(), format!("no {}", aws::missing(c, e)), AMBER),
                Some(e) => (e.name.clone(), String::new(), DIM),
                None if by_hand.is_some_and(|o| o.skip) => (crate::envs::title(key), "left out".into(), DIM),
                None => (crate::envs::title(key), "nothing in AWS fits".into(), AMBER),
            };
            put(buf, a, 0, 0, &fit(&name, col - 1), label);
            put(buf, a, col, 0, &fit(&said, a.width.saturating_sub(col + 13)), fg(colour));
            put_right(buf, a, 0, if by_hand.is_some() { "set by hand" } else { "" }, fg(DIM));
        }
        SettingRow::AwsEnvBit(i, b) => {
            let own = c.own.iter().find(|o| o.key.eq_ignore_ascii_case(&envs[i]));
            let env = sorted.envs.iter().find(|e| e.key == envs[i]);
            let (name, value, colour, hand) = match b {
                Bit::Has(p) => {
                    let part = &c.parts[p].name;
                    let hand = own.is_some_and(|o| o.parts.iter().any(|(n, _)| n.eq_ignore_ascii_case(part)));
                    let (v, colour) = match env.and_then(|e| e.parts.get(p)) {
                        Some(Slot::NotHad) => ("it hasn't got one".into(), DIM),
                        Some(slot) => app.aws.thing(slot).map_or(("nothing fits".into(), AMBER), |t| (t.name.clone(), TEAL)),
                        None => ("nothing".into(), FAINT),
                    };
                    (part.as_str(), v, colour, hand)
                }
                Bit::LeaveOut => {
                    let skip = own.is_some_and(|o| o.skip);
                    ("Leave it out", if skip { "on" } else { "off" }.into(), if skip { AMBER } else { DIM }, false)
                }
                _ => ("Called", own.and_then(|o| o.name.clone()).unwrap_or_else(|| crate::envs::title(&envs[i])), TEAL, own.is_some_and(|o| o.name.is_some())),
            };
            put(buf, a, 2, 0, &fit(name, col - 3), label);
            put_right(buf, a, 0, if hand { "set by hand" } else { "" }, fg(DIM));
            if let Some(t) = typing {
                return typed(buf, col, t, 12);
            }
            let x = put(buf, a, col, 0, &fit(&value, a.width.saturating_sub(col + 13)), fg(colour));
            if b != Bit::Name && x + 18 < a.width {
                turns(buf, x);
            }
        }
        _ => {}
    }
    None
}

/// How well the patterns are doing, in a few words.
fn aws_said(app: &App, sorted: &Sorted) -> (String, Color) {
    let n = sorted.envs.len();
    let short = sorted.envs.iter().filter(|e| e.missing()).count();
    match &app.aws.things {
        _ if app.aws.signed_out => ("signed out of AWS".into(), AMBER),
        None if set::get().profile().is_none() => ("pick a profile to see what's there".into(), AMBER),
        None => ("asking AWS".into(), DIM),
        Some(_) if n == 0 => (app.aws.problems.first().cloned().unwrap_or("no environments found".into()), AMBER),
        Some(_) if short > 0 => (format!("{n} environment{}, {short} with something missing", if n == 1 { "" } else { "s" }), AMBER),
        Some(_) => (format!("{n} environment{}", if n == 1 { "" } else { "s" }), GREEN),
    }
}

/// What the patterns find, or the one you're on.
fn aws_preview(app: &App, p: &Page, s: &Settings, sorted: &Sorted) -> Vec<Spans> {
    let dim = |t: String| say(fg(DIM), t);
    if app.aws.things.is_none() {
        return vec![dim(aws_said(app, sorted).0)];
    }
    let c = s.aws();
    let at = match p.at {
        SettingRow::AwsPart(i) | SettingRow::AwsPartBit(i, _) => i,
        SettingRow::AwsGroup(i) | SettingRow::AwsGroupBit(i, _) => {
            let all: Vec<&crate::envs::Env> = sorted.envs.iter().filter(|e| e.group == Some(i)).collect();
            let mut out = vec![say(fg(if all.is_empty() { AMBER } else { GREEN }), format!("{} fit", all.len())), vec![]];
            out.extend(all.iter().take(14).map(|e| vec![(fg(TEXT), format!("{:<22}", fit(&e.name, 21))), (fg(DIM), e.key.clone())]));
            if all.len() > 14 {
                out.push(dim(format!("and {} more", all.len() - 14)));
            }
            return out;
        }
        SettingRow::AwsEnv(_) | SettingRow::AwsEnvBit(..) => {
            let kind = if let SettingRow::AwsEnvBit(_, Bit::Has(i)) = p.at { Some(c.parts[i].kind) } else { None };
            let loose: Vec<_> = app.aws.loose(kind).into_iter().filter(|t| c.parts.iter().any(|p| p.kind == t.kind)).collect();
            let mut out = vec![say(fg(TEXT), "In AWS, but fits nothing yet"), vec![]];
            if loose.is_empty() {
                out.push(dim("Nothing. It's all been placed.".into()));
            }
            out.extend(loose.iter().take(14).map(|t| vec![(fg(TEXT), format!("{:<30}", fit(&t.name, 29))), (fg(DIM), t.kind.name().into())]));
            return out;
        }
        _ => return aws::found_rows(app, c, sorted),
    };
    let part = &c.parts[at];
    let mut fit_: Vec<(&str, &str)> = sorted.envs.iter().filter_map(|e| Some((app.aws.thing(e.parts.get(at)?)?.name.as_str(), e.name.as_str()))).collect();
    fit_.dedup();
    let mut out = vec![say(fg(if fit_.is_empty() { AMBER } else { GREEN }), format!("{} fit", fit_.len()))];
    out.extend(fit_.iter().take(6).map(|(n, e)| vec![(fg(GREEN), "✓ ".into()), (fg(TEXT), format!("{:<30}", fit(n, 29))), (fg(DIM), fit(e, 20))]));
    if fit_.len() > 6 {
        out.push(dim(format!("  and {} more", fit_.len() - 6)));
    }
    let without: Vec<&str> = sorted.envs.iter().filter(|e| e.parts.get(at) == Some(&Slot::Missing)).map(|e| e.name.as_str()).collect();
    if !without.is_empty() {
        out.extend([vec![], say(fg(AMBER), format!("{} without one", without.len())), dim(fit(&without.join(", "), 48))]);
    }
    let all = app.aws.things.as_deref().unwrap_or_default();
    let loose: Vec<&str> = sorted.loose.iter().filter_map(|i| all.get(*i)).filter(|t| t.kind == part.kind).map(|t| t.name.as_str()).collect();
    if !loose.is_empty() {
        out.extend([vec![], say(fg(TEXT), format!("{} names that fit nothing", part.kind.name()))]);
        out.extend(loose.iter().take(6).map(|n| dim(format!("– {n}"))));
        if loose.len() > 6 {
            out.push(dim(format!("  and {} more", loose.len() - 6)));
        }
    }
    out
}

fn help(app: &App, s: &Settings, row: SettingRow, in_repo: bool) -> String {
    let more = |t: &str| t.to_string();
    match row {
        SettingRow::Set(id) => {
            let spec = id.spec();
            let mut text = spec.help.to_string();
            if s.from(id) == From::NotAgreed {
                text += " This repository sets one, but you haven't agreed to it. Enter shows it.";
            } else if in_repo && spec.who == Who::Me {
                text += " Only you can set this one.";
            }
            text
        }
        SettingRow::Type(_) => more("Enter changes its name, colour and commands."),
        SettingRow::Part(_, Part::Name) => more("Shown at the end of a session's name."),
        SettingRow::Part(_, Part::Colour) => more("Or a colour of your own in the file, such as #ffb000."),
        SettingRow::Part(_, Part::Commands) => more("One or more, with spaces between. A new session of this type runs the first."),
        SettingRow::AddType => more("Type a name, such as Review."),
        SettingRow::Profile => more("One of those in ~/.aws/config. It's kept with your settings, for this repository only."),
        SettingRow::Suggest => more("coded looks at what's there and suggests a pattern for each part. You say which to use."),
        SettingRow::AddPart => more("Something each environment has, such as Web, Reports or Database."),
        SettingRow::AwsPart(_) => more("Enter changes it. The number is how many environments have one."),
        SettingRow::AwsPartBit(_, b) => match b {
            Bit::Name => more("What you call it."),
            Bit::Kind => more("What it is in AWS."),
            Bit::Logs => more("Its CloudWatch log group, such as /shop/{env}/web. Beanstalk and Lambda logs are usually found without it."),
            Bit::Only => more("For a log that several share. A field in the line and what it has to be, such as Account={tenant}. Commas go between."),
            _ => more("{env} is the part that changes, as in shop-{env}-web. If each environment has several customers, use {tenant} too, as in shop-{env}-{tenant}. Put commas between if there's more than one way."),
        },
        SettingRow::AddGroup => more("Such as Test or Customers."),
        SettingRow::AwsGroup(_) => more("Enter changes it."),
        SettingRow::AwsGroupBit(_, b) => match b {
            Bit::Live => more("Marks them live, and keeps their errors from Claude unless you allow it above."),
            Bit::Envs => more("Names, with * for anything, as in test*. With tenants, they're written as in prod-bridge. Commas go between."),
            _ => more("Shown as a heading in the list."),
        },
        SettingRow::AwsEnv(_) => more("Enter changes what it's called and what it has. r goes back to what the patterns find."),
        SettingRow::AwsEnvBit(i, b) => match b {
            Bit::Has(p) => format!("The {} it uses. Left and Right go through the ones that fit nothing, or press Enter to type one. It can be one that others share.", s.aws().parts.get(p).map_or("", |p| p.kind.name())),
            Bit::LeaveOut => more("For one you don't want to see."),
            _ => format!("Shown in place of {}.", app.env_keys().get(i).map_or("", |k| k)),
        },
    }
}

fn draw_row(s: &Settings, row: SettingRow, on: bool, typing: Option<&str>, col: u16, buf: &mut Buffer, a: Rect) -> Option<Position> {
    let label = if on { bold() } else { fg(TEXT) };
    let (tag, colour) = match row {
        SettingRow::Set(id) => source(s.from(id)),
        SettingRow::Type(t) => source(s.type_from(t)),
        _ => (String::new(), DIM),
    };
    let end = a.width.saturating_sub(width(&tag) + 1);
    put_right(buf, a, 0, &tag, fg(colour));
    let mut value = |x: u16, text: &str, style: Style| {
        if let Some(t) = typing {
            let end = put(buf, a, x, 0, &fit_left(t, end.saturating_sub(x + 1)), fg(WHITE));
            return (end, Some(Position::new(a.x + end.min(a.width - 1), a.y)));
        }
        (put(buf, a, x, 0, &fit(text, end.saturating_sub(x)), style), None)
    };
    let shown = |t: &str| if t.is_empty() { ("nothing".to_string(), fg(FAINT)) } else { (t.to_string(), fg(TEAL)) };
    let turns = |buf: &mut Buffer, x: u16| {
        if on && typing.is_none() && x + 4 < end {
            put(buf, a, x + 2, 0, "‹ ›", fg(DIM));
        }
    };
    match row {
        SettingRow::Set(id) => {
            let v = s.text(id);
            let (text, style) = match id.spec().how {
                How::Switch if v == "on" => (v, fg(GREEN).add_modifier(Modifier::BOLD)),
                How::Switch => (v, fg(DIM)),
                _ => shown(&v),
            };
            let (x, cursor) = value(col, &text, style);
            put(buf, a, 0, 0, &fit(id.spec().label, col - 1), label);
            if !matches!(id.spec().how, How::Text(_)) {
                turns(buf, x);
            }
            cursor
        }
        SettingRow::Type(t) => {
            let t = &s.types()[t];
            let c = set::colour(&t.colour).map_or(TEXT, rgb);
            let commands: Vec<String> = t.commands.iter().map(|c| format!("/{c}")).collect();
            let (text, style) = if commands.is_empty() { ("no commands, so it isn't used".into(), fg(FAINT)) } else { (commands.join(" "), fg(TEAL)) };
            value(col, &text, style);
            put(buf, a, 0, 0, "■", fg(c));
            put(buf, a, 2, 0, &fit(&t.name, col - 3), label);
            None
        }
        SettingRow::Part(i, part) => {
            let t = &s.types()[i];
            let (name, text, style) = match part {
                Part::Name => ("Called", t.name.clone(), fg(TEAL)),
                Part::Colour => ("Colour", format!("■ {}", t.colour), fg(set::colour(&t.colour).map_or(TEXT, rgb))),
                Part::Commands => {
                    let all: Vec<String> = t.commands.iter().map(|c| format!("/{c}")).collect();
                    let (text, style) = shown(&all.join(" "));
                    ("Commands", text, style)
                }
            };
            let (x, cursor) = value(col, &text, style);
            put(buf, a, 2, 0, name, label);
            if part == Part::Colour {
                turns(buf, x);
            }
            cursor
        }
        SettingRow::AddType => {
            let text = if typing.is_some() { "+ Called" } else { "+ Add a type" };
            let x = put(buf, a, 0, 0, text, if on { bold() } else { fg(DIM) }) + 2;
            typing.map(|t| {
                let x = put(buf, a, x, 0, t, fg(WHITE));
                Position::new(a.x + x.min(a.width - 1), a.y)
            })
        }
        _ => None,
    }
}

fn source(f: From) -> (String, Color) {
    match f {
        From::Default => (String::new(), DIM),
        From::Mine => ("changed".into(), AMBER),
        From::Repo => ("this repo".into(), BLUE),
        From::NotAgreed => ("not agreed".into(), AMBER),
        From::Option(o) => (o.into(), BLUE),
    }
}

pub fn keys(app: &App, p: &Page) -> Vec<(&'static str, String)> {
    let say = |all: &[(&'static str, &str)]| all.iter().map(|(k, w)| (*k, w.to_string())).collect::<Vec<_>>();
    if p.typing.is_some() {
        return say(&[("Enter", "save"), ("Esc", "cancel"), ("Ctrl-U", "clear")]);
    }
    let mut keys = say(&[("Up Down", "move"), ("Enter", "change")]);
    if p.at.section() == Section::Types || matches!(p.at, SettingRow::AwsPart(_) | SettingRow::AwsPartBit(..) | SettingRow::AwsGroup(_) | SettingRow::AwsGroupBit(..)) {
        keys.extend(say(&[("n", "add"), ("x", "remove")]));
    }
    keys.push(("p", if app.settings_preview { "hide preview" } else { "preview" }.into()));
    keys.extend(say(&[("r", "undo change"), ("/", "search"), ("[ ]", "section"), ("Tab", if p.in_repo { "just me" } else { "this repo" }), ("Esc", "close")]));
    keys
}

/// Asks about commands that came with the repository.
pub fn draw_agree(buf: &mut Buffer, all: Rect) {
    let s = set::get();
    let asks = s.asks();
    let a = popup(buf, all, 92, asks.len() as u16 + 10);
    put(buf, a, 0, 0, "This repository has its own commands for Claude", bold());
    put_right(buf, a, 0, ".coded.toml", fg(DIM));
    put(buf, a, 0, 2, "They're only used if you agree. You still see each next step before it runs.", fg(TEXT));
    let mut y = 4;
    for (id, v) in asks {
        let what = match id {
            Id::Review => "to review a pull request".into(),
            _ => format!("when a ticket is {}", id.spec().label),
        };
        put(buf, a, 0, y, &what, fg(DIM));
        put(buf, a, 34, y, &fit(v, a.width.saturating_sub(34)), fg(TEAL));
        y += 1;
    }
    let mut x = 0;
    for (k, what) in [("y", "use them"), ("n", "don't"), ("Esc", "ask me next time")] {
        x = put(buf, a, x, y + 1, k, bold()) + 1;
        x = put(buf, a, x, y + 1, what, fg(DIM)) + 3;
    }
    put(buf, a, 0, y + 3, "You're asked again if they change.", fg(FAINT));
}

fn say(style: Style, text: impl Into<String>) -> Spans {
    vec![(style, text.into())]
}

/// A small example of what a setting does as it's set now, or how it goes with your own tickets.
fn preview(app: &App, s: &Settings, row: SettingRow) -> Vec<Spans> {
    let dim = |t: &str| say(fg(DIM), t);
    let text = |t: &str| say(fg(TEXT), t);
    let gap = || say(fg(DIM), "");
    let kind = |i: usize| (s.types()[i].name.clone(), fg(set::colour(&s.types()[i].colour).map_or(TEXT, rgb)));
    let id = match row {
        SettingRow::Set(id) => id,
        SettingRow::Type(t) | SettingRow::Part(t, _) => {
            let (name, c) = kind(t);
            let used = s.types()[t].commands.first().map(|c| format!("You type /{c} 214"));
            return vec![
                dim(used.as_deref().unwrap_or("With no commands, sessions keep their own names")),
                gap(),
                text("Happening now"),
                vec![(fg(FAINT), "1 ".into()), (fg(BLUE), "⠋ ".into()), if used.is_some() { (c, format!("214 - Gift cards - {name}")) } else { (fg(TEXT), "Gift cards at checkout".into()) }],
            ];
        }
        SettingRow::AddType => return vec![dim("Any command or skill can have a type."), gap(), vec![(fg(TEXT), "/code-review".into()), (fg(DIM), "  could be  ".into()), (fg(rgb(0xe5d58a)), "Review".into())]],
        _ => return vec![],
    };
    let on = s.on(id);
    let v = s.text(id);
    let notice = |title: &str, body: &str| {
        let edge = "─".repeat(38);
        let side = |style: Style, t: &str| vec![(fg(LINE), "│ ".into()), (style, format!("{:<36}", fit(t, 36))), (fg(LINE), " │".into())];
        vec![say(fg(LINE), format!("┌{edge}┐")), side(bold(), title), side(fg(TEXT), body), say(fg(LINE), format!("└{edge}┘"))]
    };
    let (plan, plan_colour) = kind(1);
    match id {
        Id::Alerts if on => notice("214 - Gift cards - Implement", "Claude has finished"),
        Id::Alerts => vec![dim("Nothing pops up."), dim("The marks in the list still change.")],
        Id::Questions => {
            let name = (plan_colour, format!("214 - Gift cards - {plan}"));
            if on {
                vec![text("Happening now"), vec![(fg(FAINT), "1 ".into()), (fg(RESEARCH), "… ".into()), name], say(fg(SOFT), "    Shall I start phase 3?")]
            } else {
                vec![text("▾ 214 Gift cards"), vec![(fg(FAINT), "  1   ".into()), (plan_colour, plan)], gap(), dim("It looks like any other that has finished.")]
            }
        }
        Id::Chrome if on => vec![dim("You can ask"), text("❯ Open the checkout and try a gift card"), gap(), dim("and Claude does it in your browser.")],
        Id::Chrome => vec![dim("Claude has no browser tools, which leaves"), dim("more room in each session.")],
        Id::StartIn => {
            let first = v == set::NEW_WORKTREE;
            let folder = if first { ".claude/worktrees/231-faster-search" } else { "the main folder, on the branch it's on" };
            vec![dim("A new session on 231 starts in"), say(fg(TEAL), folder), gap(), dim(if first { "so it can't get in the way of the others." } else { "so it shares files with others there." }), dim("You can change it each time.")]
        }
        Id::Options => {
            let command = format!("claude {}", crate::app::claude_options(&app.extra_args).join(" "));
            let mut out = vec![dim("Every session starts with")];
            out.extend(crate::review::words(&command, 40).into_iter().map(|l| say(fg(TEAL), l)));
            out
        }
        Id::CommentEnter => {
            let (enter, tab) = comment::enter_and_tab();
            let bar = || (fg(AMBER), "┃ ".to_string());
            vec![
                vec![bar(), (bold(), "Lines 8-9".into())],
                vec![bar(), (fg(TEXT), "Can this fail halfway?".into())],
                vec![bar(), (bold(), "Enter".into()), (fg(DIM), format!(" {enter}"))],
                vec![bar(), (bold(), "Tab".into()), (fg(DIM), format!(" {tab}"))],
            ]
        }
        Id::OpenChanges => {
            let all = [("All on branch", set::ALL_ON_BRANCH), ("Not committed", set::NOT_COMMITTED), ("Since you replied", set::SINCE_REPLY)];
            let what = match v.as_str() {
                set::NOT_COMMITTED => "What git would call uncommitted.",
                set::SINCE_REPLY => "What Claude changed after your last message.",
                _ => "Everything since it left the main branch.",
            };
            let mut out: Vec<Spans> = all.iter().map(|(t, c)| say(if *c == v { bold().bg(SELECTED) } else { fg(DIM) }, format!(" {t} "))).collect();
            out.extend([gap(), dim(what)]);
            out
        }
        Id::Markdown if v == set::PREVIEW => vec![say(bold(), "Gift cards"), gap(), vec![(fg(GREEN), "✓ ".into()), (fg(TEXT), "Store the ".into()), (bold(), "balance".into())], vec![(fg(DIM), "○ ".into()), (fg(TEXT), "Show it at checkout".into())]],
        Id::Markdown => vec![text("# Gift cards"), gap(), text("- [x] Store the **balance**"), text("- [ ] Show it at checkout")],
        Id::Quit => {
            let key = set::prefix();
            match v.as_str() {
                set::NEVER => vec![dim(&format!("{key} q closes coded and its sessions at once,")), dim("even while Claude is working.")],
                always => vec![dim(&format!("{key} q")), gap(), say(bold(), "Quit coded?"), text(if always == set::ALWAYS { "No sessions are open." } else { "This closes 2 open sessions." }), text("y quit    n stay")],
            }
        }
        Id::Track if on => vec![vec![(fg(FAINT), "▾ 214 ".into()), (fg(TEXT), "Gift cards  ".into()), (fg(GREEN), "■■".into()), (fg(AMBER), "■".into()), (fg(FAINT), "□".into())], vec![(fg(FAINT), "  1   ".into()), (kind(2).1, kind(2).0)], vec![(fg(FAINT), "  2   ".into()), (plan_colour, plan)]],
        Id::Track => vec![vec![(fg(FAINT), "1   ".into()), (kind(2).1, format!("Gift cards - {}", kind(2).0))], vec![(fg(FAINT), "2   ".into()), (plan_colour, format!("Gift cards - {plan}"))], gap(), dim("Just a list, with no tickets.")],
        Id::Format => {
            let mut all: Vec<String> = app.worktrees.iter().skip(1).rev().take(3).map(|w| w.branch.clone()).filter(|b| !b.is_empty()).collect();
            all.extend(["feature/214-giftCards", "feature/ABC-123-giftCards"].map(String::from));
            all.dedup();
            let mut out = vec![dim("In these branches it finds")];
            for b in all {
                let found = b.rsplit('/').next().and_then(naming::leading_ticket);
                out.push(vec![(fg(if found.is_some() { TEAL } else { FAINT }), format!("{:<10}", found.unwrap_or("nothing".into()))), (fg(TEXT), fit(&b, 34))]);
            }
            out
        }
        Id::Folder => {
            let mut all: Vec<(String, String)> = naming::work_folders(&app.worktrees).into_iter().collect();
            all.sort_by_key(|(t, _)| std::cmp::Reverse((t.len(), t.clone())));
            if all.is_empty() {
                return vec![say(fg(AMBER), format!("No tickets in {v}")), gap(), dim("It looks for folders such as"), text(&format!("{v}/214-gift-cards"))];
            }
            let mut out = vec![say(fg(GREEN), format!("{} ticket{} found in {v}", all.len(), if all.len() == 1 { "" } else { "s" })), gap()];
            out.extend(all.into_iter().take(8).map(|(t, name)| vec![(fg(FAINT), format!("{t:<8} ")), (fg(TEXT), fit(&name, 34))]));
            out
        }
        Id::PlanFile | Id::ResearchFile | Id::PhaseWord | Id::DoneWord => tried(app, s),
        Id::NextPlan | Id::NextBuild | Id::NextPr | Id::NextPhase => {
            let values = [("ticket", "214"), ("title", "Gift cards"), ("done", "2"), ("next", "3")];
            let runs = set::fill_in(&v, &values);
            if runs.is_empty() {
                return vec![dim("Nothing is set, so N says there's no command"), dim("for this.")];
            }
            let (word, at) = if matches!(id, Id::NextPhase | Id::NextPr) { ("Sends  ", "To     the session building it") } else { ("Runs   ", "In     a new session") };
            let mut out = vec![say(bold(), "Next, for ticket 214"), gap()];
            for (i, l) in crate::review::words(&runs, 36).into_iter().enumerate() {
                out.push(vec![(fg(DIM), if i == 0 { word } else { "       " }.into()), (fg(TEAL), l)]);
            }
            out.extend([dim(at), gap(), vec![(bold(), "Enter".into()), (fg(DIM), " start   ".into()), (bold(), "e".into()), (fg(DIM), " edit   ".into()), (bold(), "Esc".into()), (fg(DIM), " cancel".into())]]);
            out
        }
        Id::Azure if on => vec![vec![(bold(), "Sessions".into()), (fg(DIM), "  Tickets  PRs 3  Pipelines ".into()), (fg(AMBER), "1".into())], gap(), dim("They only show if this repository is in"), dim("Azure DevOps.")],
        Id::Azure => vec![dim("Sessions"), gap(), dim("Sessions is the only tab, and coded never runs az.")],
        Id::Review => {
            let runs = crate::app::review_command(412);
            if runs.is_empty() { vec![dim("r opens a session that's told nothing.")] } else { vec![dim("r on pull request 412 runs"), say(fg(TEAL), runs), gap(), dim("in its own worktree.")] }
        }
        Id::Approvals if on => notice("Production", "Run 2026.12.4 needs your approval"),
        Id::Approvals => vec![dim("Nothing pops up. The tab still counts them."), vec![(fg(DIM), "Pipelines ".into()), (fg(AMBER), "1".into())]],
        Id::StartBoard => {
            let known = app.items.board_names();
            let name = |b: &String| crate::items::board_name(b, &known);
            let to = known.iter().find(|b| **b == v || crate::app::is_board(b, &v)).map(name);
            let mut out = vec![say(bold(), "Start work on 219 Refund emails"), vec![(fg(DIM), "With    nobody  →  ".into()), (fg(TEAL), "you".into())], vec![(fg(DIM), "Status  New     →  ".into()), (fg(BLUE), "Active".into())]];
            if v.is_empty() {
                out.push(dim("Its board stays as it is."));
            } else {
                out.push(vec![(fg(DIM), "Board   Later   →  ".into()), (fg(TEXT), to.clone().unwrap_or(v.clone()))]);
                if !known.is_empty() && to.is_none() {
                    out.extend([gap(), say(fg(AMBER), "This project has no board called that.")]);
                }
            }
            out
        }
        Id::Aws if on => vec![vec![(fg(DIM), "Sessions  Tickets  PRs 3  Pipelines  ".into()), (bold(), "AWS".into())], gap(), dim("It shows once this repository has parts below.")],
        Id::Aws => vec![dim("There's no AWS tab, and coded never runs aws.")],
        Id::Region => vec![dim("Looks in"), say(fg(TEAL), if v.is_empty() { app.aws.region().unwrap_or("your profile's own region".into()) } else { v.clone() })],
        Id::LiveErrors if on => vec![text("Give this to Claude?"), say(fg(AMBER), "from a live customer"), gap(), text("Refund failed for <email 1>"), gap(), dim("You see it first, and it's yours to send.")],
        Id::LiveErrors => vec![dim("c on a live customer's error says"), text("That's from a live customer."), gap(), dim("Test and demo environments still work.")],
        Id::DiffColours => {
            let ((plus, added), (minus, removed)) = change_colours();
            let line = |sign: &str, c: Color, bg: Color, t: &str| vec![(fg(c).bg(bg), format!("{sign} ")), (fg(TEXT).bg(bg), format!("{t:<42}"))];
            vec![line("-", minus, removed, "return new Receipt(order.Id);"), line("+", plus, added, "var fromGift = giftCard.Balance;"), line("+", plus, added, "return new Receipt(order.Id, fromGift);")]
        }
        Id::Spinner => vec![vec![(fg(FAINT), "1 ".into()), (fg(BLUE), format!("{} ", working_mark(app.frame))), (plan_colour, format!("214 - Gift cards - {plan}"))]],
        Id::Prefix => vec![vec![(fg(TEXT), format!("{v} then  ")), (bold(), "Space".into()), (fg(SOFT), " anything".into())], vec![(fg(TEXT), format!("{v} then  ")), (bold(), "n".into()), (fg(SOFT), " new session".into())], gap(), dim(&format!("{v} twice sends one {v} to Claude."))],
        Id::DoubleShift if on => vec![vec![(bold(), "Shift Shift".into()), (fg(DIM), "  opens the anything menu".into())], gap(), dim("If your terminal reports Shift on its own.")],
        Id::DoubleShift => vec![vec![(bold(), format!("{} Space", set::prefix())), (fg(DIM), "  opens the anything menu".into())]],
    }
}

/// How your own newest plan reads with the settings as they are.
fn tried(app: &App, s: &Settings) -> Vec<Spans> {
    let dim = |t: String| say(fg(DIM), t);
    let base = s.text(Id::Folder);
    // The ticket you're on, or else the plan that was changed last.
    let folders = app.worktrees.iter().flat_map(|w| std::fs::read_dir(w.path.join(&base)).into_iter().flatten().flatten()).map(|e| e.path());
    let ticket = app.current().map(|c| c.ticket.clone()).unwrap_or_default();
    let named = |f: &std::path::Path| f.file_name().and_then(|n| naming::leading_ticket(&n.to_string_lossy()));
    let plans = folders.filter_map(|f| Some((named(&f)? == ticket, f.join(s.text(Id::PlanFile)).metadata().and_then(|m| m.modified()).ok()?, f)));
    let Some((_, _, folder)) = plans.max() else {
        return vec![say(fg(AMBER), format!("No {} in {base} yet", s.text(Id::PlanFile))), vec![], dim("It would read one such as".into()), say(fg(TEXT), "Status: ".to_string() + &s.text(Id::DoneWord) + " by Ed"), say(fg(TEXT), format!("### {} 1: Store balances", s.text(Id::PhaseWord))), say(fg(TEXT), "- [x] Add a table")];
    };
    let plan = Plan::read(&std::fs::read_to_string(folder.join(s.text(Id::PlanFile))).unwrap_or_default());
    let line = |ok: bool, what: &str, more: String| vec![(fg(if ok { GREEN } else { AMBER }), if ok { "✓ " } else { "! " }.to_string()), (fg(TEXT), format!("{what:<11}")), (fg(DIM), fit(&more, 32))];
    let done = plan.phases.iter().filter(|p| p.done()).count();
    let mut out = vec![dim("Read from".into()), say(fg(TEAL), folder.file_name().unwrap_or_default().to_string_lossy()), vec![]];
    out.push(match &plan.approved {
        Some(by) => line(true, "Signed off", by.clone()),
        None => line(false, "Signed off", format!("not yet, or it isn't \"{}\"", s.text(Id::DoneWord))),
    });
    out.push(match plan.phases.len() {
        0 => line(false, "Phases", format!("none headed \"{} 1: …\"", s.text(Id::PhaseWord))),
        n => line(true, "Phases", format!("{n}, with {done} finished")),
    });
    let research = folder.join(s.text(Id::ResearchFile)).is_file();
    out.push(line(research, "Research", if research { "found".into() } else { format!("no {}", s.text(Id::ResearchFile)) }));
    out
}
