//! Draws the screenshots in the README and `docs` with the app's own drawing code, on a made-up project.
//!
//! `cargo test` fails when they no longer match the app. To redraw them:
//!
//!     UPDATE_SCREENSHOTS=1 cargo test screenshots
use crate::app::{AwsNews, AwsRow, Bit, Everywhere, Look, App, Button, Dialog, Edit, ItemNews, Msg, News, PrTab, SettingRow, Shell, Sort};
use crate::items::{Assign, Category, Item, Outcome, Person};
use crate::naming::Kind;
use crate::prs::{Check, Comment, Details, Group, Pr, Remote, Reviewer, Thread};
use crate::repo;
use crate::sessions::{Live, Session, Status};
use crate::settings::{self, Id};
use crate::term::Term;
use crate::ui;
use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::backend::{Backend, TestBackend};
use ratatui::buffer::Buffer;
use ratatui::layout::Position;
use ratatui::style::{Color, Modifier};
use ratatui::{Terminal, layout::Size};
use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};
use unicode_width::UnicodeWidthStr;

const SIZE: Size = Size { width: 144, height: 36 };
/// A cell's width and height, and the space around the edge.
const W: f32 = 8.4;
const H: f32 = 21.0;
const PAD: f32 = 16.0;
const OUT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/docs/screenshots");

struct Demo {
    dir: PathBuf,
    app: App,
}

impl Drop for Demo {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn write(root: &Path, file: &str, text: &str) {
    let path = root.join(file);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn demo(name: &str) -> Demo {
    // Numbered, as the tour draws some of the same ones again.
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("coded-shot-{}-{n}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // macOS keeps its temporary folder behind a link, and git reports the real path.
    let dir = dir.canonicalize().unwrap();
    let root = dir.join("Paperback");
    std::fs::create_dir_all(&root).unwrap();
    write(&root, "src/Orders/CheckoutService.cs", CODE_BEFORE);
    write(&root, "src/Orders/Order.cs", "namespace Paperback.Orders;\n");
    write(&root, "src/Catalogue/Book.cs", "namespace Paperback.Catalogue;\n");
    write(&root, "web/package.json", "{ \"name\": \"paperback-web\" }\n");
    write(&root, "README.md", "# Paperback\n");
    write(&root, ".gitignore", ".claude/worktrees/\n");
    let git = |dir: &Path, args: &[&str]| {
        let mut all = vec!["-c", "user.name=Demo", "-c", "user.email=demo@example.com", "-c", "commit.gpgsign=false"];
        all.extend(args);
        repo::git(dir, &all).unwrap();
    };
    git(&root, &["init", "--quiet", "--initial-branch=main"]);
    git(&root, &["add", "--all"]);
    git(&root, &["commit", "--quiet", "--message=Start"]);
    for (folder, branch) in [("214-gift-cards", "feature/214-giftCards"), ("231-faster-search", "feature/231-fasterSearch")] {
        git(&root, &["worktree", "add", "--quiet", "-b", branch, &format!(".claude/worktrees/{folder}")]);
    }
    let gift = root.join(".claude/worktrees/214-gift-cards");
    write(&gift, "src/Orders/CheckoutService.cs", CODE_AFTER);
    write(&gift, "src/Orders/GiftCard.cs", "namespace Paperback.Orders;\n\npublic sealed record GiftCard(string Code, decimal Balance);\n");
    write(&gift, "src/Refunds/RefundService.cs", "namespace Paperback.Refunds;\n\npublic sealed class RefundService(IGiftCards giftCards);\n");
    write(&gift, "docs/work/214-gift-cards/plan.md", PLAN);

    let worktrees = repo::worktrees(&root).unwrap();
    let (mut app, now) = (App::idle(worktrees, vec![], channel().0, channel().0), crate::app::now());
    let search = root.join(".claude/worktrees/231-faster-search");
    let session = |id: &str, title: &str, kind, worktree: &Path, minutes: i64| Session {
        id: id.into(),
        title: title.into(),
        ticket: title.split(" - ").next().filter(|t| t.len() == 3).unwrap_or_default().into(),
        about: if title.starts_with("214") { "Gift cards".into() } else { String::new() },
        kind,
        archived: false,
        start_dir: root.clone(),
        worktree: worktree.into(),
        // Half a minute in, so the age can't tick over while drawing.
        last_active: now - minutes * 60 - 30,
        said: None,
        asked: None,
    };
    app.sessions = vec![
        session("a", "214 - Gift cards - Implement", Some(Kind::Implement), &gift, 2),
        session("b", "231 - Faster search - Research", Some(Kind::Research), &search, 11),
        session("c", "214 - Gift cards - Plan", Some(Kind::Plan), &gift, 64),
        session("d", "Tidy up the build scripts", None, &root, 190),
        session("e", "214 - Gift cards - Research", Some(Kind::Research), &gift, 1500),
    ];
    for (id, status) in [("a", Status::Ready), ("b", Status::Working), ("c", Status::Asking)] {
        app.live.insert(id.into(), Live { pid: 0, status, background: false, cwd: root.clone() });
    }
    app.live_known = true;
    app.work = crate::plan::Tracker::default().look(&app.worktrees, &app.sessions);
    app.selected = Some("a".into());
    app.reveal_selected();
    let changes = repo::changes(&gift).unwrap();
    app.tree().set_changes(changes);
    Demo { dir, app }
}

fn check(name: &str, app: &mut App) {
    let mut terminal = Terminal::new(TestBackend::new(SIZE.width, SIZE.height)).unwrap();
    // The first draw sets the sizes that the second one uses.
    for _ in 0..2 {
        terminal.draw(|f| ui::draw(app, f, true)).unwrap();
    }
    let cursor = ((app.file.is_none() && !app.reviewing && !app.on_overview() && !app.on_ticket() && !app.pipes.on && app.settings.is_none() && !app.items.on && !app.aws.on) || app.dialog.as_ref().is_some_and(|d| !matches!(d, Dialog::Approve(_) | Dialog::Next(_) | Dialog::Item(_) | Dialog::Suggest(_) | Dialog::Give(_) | Dialog::Profiles(_)))).then(|| terminal.backend_mut().get_cursor_position().unwrap());
    let drawn = svg(terminal.backend().buffer(), cursor);
    save_or_compare(name, &drawn);
}

fn save_or_compare(name: &str, drawn: &str) {
    let path = Path::new(OUT).join(format!("{name}.svg"));
    if std::env::var_os("UPDATE_SCREENSHOTS").is_some() {
        std::fs::create_dir_all(OUT).unwrap();
        // In one go, as the tour may be reading it.
        let part = path.with_extension(format!("{:?}.part", std::thread::current().id()));
        std::fs::write(&part, drawn).unwrap();
        std::fs::rename(part, &path).unwrap();
        return;
    }
    let saved = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(shapes(&saved) == shapes(drawn), "{} is out of date. Run: UPDATE_SCREENSHOTS=1 cargo test screenshots", path.display());
}

/// The moving picture at the top of the README: other screenshots one after another, each with a caption.
#[test]
fn screenshots_tour() {
    const EACH: usize = 4;
    let frames: [(fn(), &str, &str); 6] = [
        (screenshots_chat, "chat", "Pick a session, and its chat and files come with it"),
        (screenshots_ticket, "ticket", "See how far each ticket has got"),
        (screenshots_since, "since", "Read only what Claude has changed since you replied"),
        (screenshots_writing, "writing", "Comment beside the code, and it goes straight to Claude"),
        (screenshots_follow_up, "follow-up", "Then see which of those lines have changed"),
        (screenshots_pipelines, "pipelines", "Approve the deploy without leaving"),
    ];
    // The caption goes underneath.
    let (width, top) = ((SIZE.width as f32 * W + PAD * 2.0).round(), (SIZE.height as f32 * H + PAD * 2.0).round());
    let height = top + 56.0;
    let (n, total) = (frames.len(), frames.len() * EACH);
    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {width} {height}\" width=\"{width}\" height=\"{height}\" \
         font-family=\"ui-monospace, SFMono-Regular, Menlo, Consolas, 'DejaVu Sans Mono', monospace\" font-size=\"14\">\n<style>\n\
         .f {{ opacity: 0; animation: turn {total}s infinite }}\n\
         .f0 {{ opacity: 1; animation-name: first }}\n\
         @keyframes turn {{ 0%, {show:.2}% {{ opacity: 1 }} {gone:.2}%, 100% {{ opacity: 0 }} }}\n\
         @keyframes first {{ 0%, {show:.2}% {{ opacity: 1 }} {gone:.2}%, {back:.2}% {{ opacity: 0 }} 100% {{ opacity: 1 }} }}\n",
        show = 100.0 / n as f32,
        gone = 100.0 / n as f32 + 1.0,
        back = 99.0
    );
    for i in 1..n {
        writeln!(out, ".f{i} {{ animation-delay: {}s }}", i * EACH).unwrap();
    }
    // Anyone who has asked for less movement gets the first picture.
    writeln!(out, "@media (prefers-reduced-motion: reduce) {{ .f {{ animation: none }} }}\n</style>\n<rect width=\"{width}\" height=\"{height}\" rx=\"8\" fill=\"#15171c\"/>").unwrap();
    for (i, (draw, name, caption)) in frames.into_iter().enumerate() {
        // Drawn first, so it isn't put together from out of date ones.
        draw();
        let shot = std::fs::read_to_string(Path::new(OUT).join(format!("{name}.svg"))).unwrap();
        let shot = shapes(&shot).into_iter().skip(1).collect::<Vec<_>>().join("\n");
        writeln!(out, "<g class=\"f f{i}\">\n<rect width=\"{width}\" height=\"{height}\" rx=\"8\" fill=\"#15171c\"/>\n{shot}").unwrap();
        writeln!(out, "<text x=\"24\" y=\"{}\" font-size=\"20\" font-weight=\"bold\" fill=\"#ffffff\">{caption}</text>", top + 30.0).unwrap();
        for j in 0..n {
            let colour = if j == i { "#f2b866" } else { "#343944" };
            writeln!(out, "<rect x=\"{}\" y=\"{}\" width=\"12\" height=\"12\" rx=\"6\" fill=\"{colour}\"/>", width as usize - 24 - (n - j) * 20 + 8, top + 17.0).unwrap();
        }
        out += "</g>\n";
    }
    save_or_compare("tour", &(out + "</svg>\n"));
}

/// Links between the documents, and to headings in them, lead somewhere.
#[test]
fn documents_link_to_things_that_exist() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let anchors = |text: &str| -> Vec<String> {
        let headings = text.lines().filter(|l| l.starts_with('#'));
        headings.map(|l| l.trim_start_matches('#').trim().to_lowercase().replace(' ', "-").chars().filter(|c| c.is_alphanumeric() || "-_".contains(*c)).collect()).collect()
    };
    for file in ["README.md", "AGENTS.md", "docs/guide.md", "docs/tickets.md", "docs/azure-devops.md", "docs/settings.md", "docs/how-it-works.md"] {
        let text = std::fs::read_to_string(root.join(file)).unwrap();
        let markdown = text.split("](").skip(1).filter_map(|t| t.split_once(')')).map(|(to, _)| to);
        let html = ["href=\"", "src=\""].into_iter().flat_map(|a| text.split(a).skip(1)).filter_map(|t| t.split_once('"')).map(|(to, _)| to);
        for to in markdown.chain(html).filter(|t| !t.starts_with("http")) {
            let (path, heading) = to.split_once('#').unwrap_or((to, ""));
            let target = if path.is_empty() { root.join(file) } else { root.join(file).parent().unwrap().join(path) };
            assert!(target.exists(), "{file} links to {to}, which isn't there");
            if !heading.is_empty() {
                assert!(anchors(&std::fs::read_to_string(&target).unwrap()).iter().any(|a| a == heading), "{file} links to {to}, but there's no such heading");
            }
        }
    }
}

/// Just what's drawn, as tools may add metadata to image files.
fn shapes(svg: &str) -> Vec<&str> {
    svg.lines().filter(|l| ["<rect ", "<text ", "<path "].iter().any(|t| l.starts_with(t))).collect()
}

fn hex(c: Color, default: &str) -> String {
    match c {
        Color::Rgb(r, g, b) => format!("#{r:02x}{g:02x}{b:02x}"),
        _ => default.into(),
    }
}

fn svg(buf: &Buffer, cursor: Option<Position>) -> String {
    let area = buf.area;
    let (width, height) = (area.width as f32 * W + PAD * 2.0, area.height as f32 * H + PAD * 2.0);
    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {width:.0} {height:.0}\" width=\"{width:.0}\" height=\"{height:.0}\" \
         font-family=\"ui-monospace, SFMono-Regular, Menlo, Consolas, 'DejaVu Sans Mono', monospace\" font-size=\"14\">\n\
         <rect width=\"100%\" height=\"100%\" rx=\"8\" fill=\"#15171c\"/>\n"
    );
    for y in 0..area.height {
        let top = y as f32 * H + PAD;
        let mut x = 0;
        while x < area.width {
            let bg = buf[(x, y)].bg;
            let from = x;
            while x < area.width && buf[(x, y)].bg == bg {
                x += 1;
            }
            let fill = hex(bg, "#15171c");
            if fill != "#15171c" {
                // A little over the next row, so no gap shows when the picture is scaled.
                let (left, wide) = (from as f32 * W + PAD, (x - from) as f32 * W);
                writeln!(out, "<rect x=\"{left:.1}\" y=\"{top:.1}\" width=\"{wide:.1}\" height=\"{:.1}\" fill=\"{fill}\"/>", H + 0.5).unwrap();
            }
        }
        let mut x = 0;
        while x < area.width {
            let cell = &buf[(x, y)];
            let look = (cell.fg, cell.modifier);
            let from = x;
            let mut text = String::new();
            // One word at a time, and symbols alone, as widths differ between fonts.
            loop {
                text.push_str(buf[(x, y)].symbol());
                x += (buf[(x, y)].symbol().width() as u16).max(1);
                let alone = |x: u16| !buf[(x, y)].symbol().is_ascii();
                let space = |x: u16| buf[(x, y)].symbol() == " ";
                if x >= area.width || alone(from) || alone(x) || space(x) || (buf[(x, y)].fg, buf[(x, y)].modifier) != look {
                    break;
                }
            }
            let shown = text.trim();
            let from = from + (text.len() - text.trim_start().len()) as u16;
            if shown.is_empty() {
                continue;
            }
            let left = from as f32 * W + PAD;
            let mut style = String::new();
            if look.1.contains(Modifier::BOLD) {
                style.push_str(" font-weight=\"bold\"");
            }
            if look.1.contains(Modifier::ITALIC) {
                style.push_str(" font-style=\"italic\"");
            }
            if look.1.contains(Modifier::UNDERLINED) {
                style.push_str(" text-decoration=\"underline\"");
            }
            let (base, fill) = (top + H / 2.0 + 4.5, hex(look.0, "#d8dbe2"));
            if let "│" | "─" | "┬" | "┼" | "▎" = shown {
                // Drawn as shapes, so lines join up in every font.
                let (cx, cy, r) = (left + W / 2.0, top + H / 2.0, left + W);
                let line = match shown {
                    "│" => format!("M{cx:.1} {top:.1}V{:.1}", top + H),
                    "─" => format!("M{left:.1} {cy:.1}H{r:.1}"),
                    "┬" => format!("M{left:.1} {cy:.1}H{r:.1}M{cx:.1} {cy:.1}V{:.1}", top + H),
                    "┼" => format!("M{left:.1} {cy:.1}H{r:.1}M{cx:.1} {top:.1}V{:.1}", top + H),
                    _ => format!("M{:.1} {top:.1}V{:.1}", left + 1.0, top + H),
                };
                let thick = if shown == "▎" { 2 } else { 1 };
                writeln!(out, "<path d=\"{line}\" stroke=\"{fill}\" stroke-width=\"{thick}\"/>").unwrap();
                continue;
            }
            let escaped = shown.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
            let long = shown.width() as f32 * W;
            writeln!(
                out,
                "<text x=\"{left:.1}\" y=\"{base:.1}\" fill=\"{fill}\"{style} textLength=\"{long:.1}\">{escaped}</text>"
            )
            .unwrap();
        }
    }
    if let Some(c) = cursor {
        let (x, y) = (c.x as f32 * W + PAD, c.y as f32 * H + PAD);
        writeln!(out, "<rect x=\"{x:.1}\" y=\"{y:.1}\" width=\"{W:.1}\" height=\"{H:.1}\" fill=\"#d8dbe2\"/>").unwrap();
    }
    out + "</svg>\n"
}

#[test]
fn screenshots_chat() {
    let mut d = demo("chat");
    // The first draw works out the pane's size, which the terminal needs to start with.
    let mut t = Terminal::new(TestBackend::new(SIZE.width, SIZE.height)).unwrap();
    t.draw(|f| ui::draw(&mut d.app, f, true)).unwrap();
    let pane = d.app.areas.main;
    let rule = "─".repeat(pane.width as usize - 1);
    let bottom = pane.height - 4;
    let screen = format!("{CHAT}\x1b[{bottom};1H\x1b[38;2;91;98;112m {rule}\r\n\x1b[0m ❯ \r\n\x1b[38;2;91;98;112m {rule}\x1b[0m\r\n   auto mode on (shift+tab to cycle)\x1b[{};4H", bottom + 1);
    write(&d.dir, "screen", &screen.replace("\r\n", "\n").replace('\n', "\r\n"));
    let args = ["-c".to_string(), "cat screen; sleep 30".to_string()];
    let term = Term::start("sh", &args, &d.dir, (pane.height, pane.width), |_| ()).unwrap();
    let began = Instant::now();
    while !term.contents().contains("to cycle)") {
        assert!(began.elapsed() < Duration::from_secs(10), "the demo chat never appeared");
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(Duration::from_millis(100));
    d.app.terms.insert("a".into(), term);
    check("chat", &mut d.app);
}

#[test]
fn screenshots_preview() {
    let mut d = demo("preview");
    let path = d.app.worktree().join("docs/work/214-gift-cards/plan.md");
    d.app.open_file_now(path);
    check("markdown", &mut d.app);
}

#[test]
fn screenshots_code() {
    let mut d = demo("code");
    let path = d.app.worktree().join("src/Orders/CheckoutService.cs");
    d.app.open_file_now(path);
    check("code", &mut d.app);
}

fn press(app: &mut App, keys: &[KeyCode]) {
    for k in keys {
        app.handle(Msg::Input(Event::Key(KeyEvent::new(*k, KeyModifiers::NONE))));
    }
}

#[test]
fn screenshots_review() {
    let mut d = demo("review");
    // Drawn once first, as keys need to know the size of the pane.
    let mut t = Terminal::new(TestBackend::new(SIZE.width, SIZE.height)).unwrap();
    d.app.review_now();
    t.draw(|f| ui::draw(&mut d.app, f, true)).unwrap();
    // The plan is first, so mark it seen, then comment on the second change in the next file.
    press(&mut d.app, &[KeyCode::Char(' '), KeyCode::Char('n'), KeyCode::Char('n'), KeyCode::Char('n')]);
    press(&mut d.app, &[KeyCode::Down, KeyCode::Down, KeyCode::Down, KeyCode::Enter]);
    press(&mut d.app, &"What if the card belongs to someone else? Add a test for it. We had this with book tokens too.".chars().map(KeyCode::Char).collect::<Vec<_>>());
    press(&mut d.app, &[KeyCode::Tab, KeyCode::Char('n')]);
    check("review", &mut d.app);
}

#[test]
fn screenshots_writing() {
    let mut d = demo("writing");
    let mut t = Terminal::new(TestBackend::new(SIZE.width, SIZE.height)).unwrap();
    d.app.review_now();
    t.draw(|f| ui::draw(&mut d.app, f, true)).unwrap();
    press(&mut d.app, &[KeyCode::Char(' '), KeyCode::Char('n'), KeyCode::Char('n'), KeyCode::Char('n')]);
    press(&mut d.app, &[KeyCode::Down, KeyCode::Down, KeyCode::Down, KeyCode::Char('v'), KeyCode::Down, KeyCode::Enter]);
    d.app.handle(Msg::Input(Event::Paste("What if the card belongs to someone else?\n\nAdd a test where the code is real but another customer bought it.".into())));
    check("writing", &mut d.app);
}

/// The demo with three comments sent, and what Claude did about them.
fn demo_sent(name: &str) -> Demo {
    use crate::review::Note;
    let mut d = demo(name);
    let gift = d.app.worktree();
    let now = crate::app::now();
    let note = |line: usize, text: &str, minutes: i64| Note {
        path: "src/Orders/CheckoutService.cs".into(),
        from: line,
        to: line,
        text: text.into(),
        was: CODE_AFTER.into(),
        sent: Some(now - minutes * 60 - 30),
        ..Note::default()
    };
    d.app.review_now();
    d.app.keep(gift.clone(), vec![note(8, "What if the card belongs to someone else? Add a test for it.", 12), note(12, "Can this fail halfway and take the money twice?", 11), note(13, "Say how much came off the gift card", 10)]);
    write(&gift, "src/Orders/CheckoutService.cs", &CODE_AFTER.replace("FindAsync(giftCode)", "FindAsync(giftCode, order.CustomerId)"));
    d.app.review_now();
    let mut t = Terminal::new(TestBackend::new(SIZE.width, SIZE.height)).unwrap();
    t.draw(|f| ui::draw(&mut d.app, f, true)).unwrap();
    d
}

#[test]
fn screenshots_follow_up() {
    let mut d = demo_sent("follow-up");
    // Seen already, then on to the first one to check.
    press(&mut d.app, &[KeyCode::Char(' '), KeyCode::Char('c'), KeyCode::Char('c'), KeyCode::Char('c'), KeyCode::Char('v'), KeyCode::Char('C'), KeyCode::Char('C')]);
    check("follow-up", &mut d.app);
}

#[test]
fn sent_comments_stay_and_can_be_finished_with() {
    let mut d = demo_sent("sent");
    let on = |a: &mut App| {
        let r = a.review();
        r.note().map(|n| r.notes[n].place().0)
    };
    // Only the first one's line has changed. The others have nothing within three lines.
    assert_eq!(d.app.review().to_check(), 1);
    assert_eq!(d.app.review().unsent(), 0);
    press(&mut d.app, &[KeyCode::Char('c')]);
    assert_eq!(on(&mut d.app), Some(8));
    press(&mut d.app, &[KeyCode::Char('v')]);
    assert_eq!(d.app.review().to_check(), 0);
    // Round past the finished one.
    press(&mut d.app, &[KeyCode::Char('c'), KeyCode::Char('c'), KeyCode::Char('c')]);
    assert_eq!(on(&mut d.app), Some(12));
    // More to say about it is a new comment, with the line as it is now.
    press(&mut d.app, &[KeyCode::Enter, KeyCode::Char('?')]);
    assert!(matches!(&d.app.dialog, Some(Dialog::Comment(w)) if w.editing.is_none() && w.note.quote.starts_with("await payments.ChargeAsync")));
    press(&mut d.app, &[KeyCode::Tab]);
    assert_eq!((d.app.review().unsent(), d.app.review().notes.len()), (1, 4));
    // S only sends that one, and it can't go anywhere here, so it comes back.
    press(&mut d.app, &[KeyCode::Char('S')]);
    assert_eq!((d.app.review().unsent(), d.app.review().notes.len()), (1, 4));
    // A comment on a file with no changes brings in the lines around it.
    let gift = d.app.worktree();
    let files = d.app.review().changed_files();
    d.app.keep(gift, vec![crate::review::Note { path: "src/Orders/Order.cs".into(), from: 1, to: 1, text: "Why?".into(), was: "namespace Paperback.Orders;\n".into(), sent: Some(1), ..Default::default() }]);
    let r = d.app.review();
    assert_eq!((r.files.len(), r.changed_files()), (files + 1, files));
    let seen = std::collections::HashSet::new();
    while r.notes.len() > 1 {
        r.change_note(1, None, &seen);
    }
}

#[test]
fn screenshots_chats() {
    use crate::chats::{Hit, Message};
    let mut d = demo("chats");
    let now = crate::app::now();
    let old = |id: &str, title: &str, kind, days: i64| Session { id: id.into(), title: title.into(), kind, last_active: now - days * 86400 - 30, ticket: title[..3].into(), ..d.app.sessions[0].clone() };
    d.app.all = d.app.sessions.clone();
    d.app.all.extend([
        old("f", "188 - Book covers - Research", Some(Kind::Research), 21),
        old("g", "188 - Book covers - Plan", Some(Kind::Plan), 20),
        Session { archived: true, ..old("h", "176 - Shop front - Implement", Some(Kind::Implement), 34) },
    ]);
    d.app.command(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::NONE));
    // Everything, until you type.
    assert!(matches!(&d.app.dialog, Some(Dialog::Chats(c)) if c.shown.len() == 5));
    press(&mut d.app, &"keep the cache".chars().map(KeyCode::Char).collect::<Vec<_>>());
    let said = |you, days: i64, text: &str| Message { you, at: now - days * 86400 - 30, text: text.into() };
    let hit = |id: &str, you, days: i64, snippet: &str, count, around| Hit { session: id.into(), at: now - days * 86400 - 30, you, snippet: snippet.into(), count, around };
    let answer = "Memory. There are only 900 covers, about 40 MB in all. Reading them from disk was no faster than fetching them again, so I'd keep the cache in memory and drop the file one.\n\nThe catch is that the first visit after a restart is slow.";
    let hits = vec![
        hit("f", false, 21, "…no faster than fetching them again, so I'd keep the cache in memory and drop the file one. The catch is", 3, vec![said(true, 21, "Should covers be cached on disk or in memory?"), said(false, 21, answer), said(true, 21, "Agreed, go with that")]),
        hit("g", true, 20, "Yes, keep the cache, but clear it when a cover changes", 1, vec![]),
        hit("h", false, 34, "…if we keep the cache warm, the first visit is quick too", 1, vec![]),
        hit("unknown", false, 34, "keep the cache", 1, vec![]),
    ];
    d.app.found_chats("keep the".into(), vec![]);
    d.app.found_chats("keep the cache".into(), hits);
    check("chats", &mut d.app);
    // Only this ticket, which has nothing like it.
    press(&mut d.app, &[KeyCode::Tab]);
    assert!(matches!(&d.app.dialog, Some(Dialog::Chats(c)) if c.shown.is_empty()));
    // An archived one comes back into the list when you open it.
    press(&mut d.app, &[KeyCode::Tab, KeyCode::Down, KeyCode::Down, KeyCode::Down]);
    assert!(matches!(&d.app.dialog, Some(Dialog::Chats(c)) if c.shown[c.at].0 == "h"));
    d.app.live_known = false;
    press(&mut d.app, &[KeyCode::Enter]);
    assert_eq!(d.app.current().map(|s| s.id.as_str()), Some("h"));
}

#[test]
fn screenshots_question() {
    let mut d = demo("question");
    let ask = |a: &mut App, q: Option<&str>| a.sessions.iter_mut().find(|s| s.id == "a").unwrap().asked = q.map(String::from);
    ask(&mut d.app, Some("Shall I start phase 3?"));
    // Up with what's happening, between the one that's stuck and the one that's working.
    let ids: Vec<&str> = d.app.numbered().iter().map(|at| d.app.sessions[*at].id.as_str()).collect();
    assert_eq!(ids[..3], ["c", "a", "b"]);
    d.app.command(KeyEvent::new(KeyCode::Char('i'), KeyModifiers::NONE));
    check("question", &mut d.app);
    // Not once it's working again, or a day later, or when the ticket is merged.
    d.app.live.get_mut("a").unwrap().status = Status::Working;
    assert!(!d.app.wants_reply(&d.app.sessions[0]));
    d.app.live.get_mut("a").unwrap().status = Status::Ready;
    d.app.work.get_mut("214").unwrap().merged = true;
    assert!(!d.app.wants_reply(&d.app.sessions[0]));
    d.app.work.get_mut("214").unwrap().merged = false;
    assert!(d.app.wants_reply(&d.app.sessions[0]));
    d.app.sessions[0].last_active -= 100_000;
    assert!(!d.app.wants_reply(&d.app.sessions[0]));
}

#[test]
fn screenshots_since() {
    let mut d = demo("since");
    let gift = d.app.worktree();
    let ago = |m: i64| crate::app::now() - m * 60 - 30;
    let reply = crate::since::Reply::take(&gift, d.dir.join("reply"), ago(9)).unwrap();
    // What Claude does for phase 3.
    write(&gift, "src/Refunds/RefundService.cs", REFUNDS);
    write(&gift, "tests/Refunds/RefundTests.cs", "public class RefundTests\n{\n    // A card that is used up gets its money back\n}\n");
    let s = d.app.sessions.iter_mut().find(|s| s.id == "a").unwrap();
    s.said = Some((ago(9), "Phase 2 looks good. Start phase 3".into()));
    let (now, mut files) = reply.changes(None).unwrap().unwrap();
    reply.colour(&now, &mut files, &[]);
    d.app.replies.insert("a".into(), reply);
    d.app.review_now();
    press(&mut d.app, &[KeyCode::Char('u'), KeyCode::Char('u')]);
    d.app.handle(Msg::Diffs(gift, crate::diff::Scope::SinceReply, files));
    check("since", &mut d.app);
    // Another session on the same files has its own replies, and none here.
    d.app.selected = Some("e".into());
    assert!(d.app.reply().is_none());
}

#[test]
fn screenshots_changes_in_file() {
    let mut d = demo("changes");
    let path = d.app.worktree().join("src/Orders/CheckoutService.cs");
    d.app.open_file_now(path);
    press(&mut d.app, &[KeyCode::Char('d')]);
    check("changes", &mut d.app);
}

/// The demo with pull requests on show, and the changes of the first one.
fn demo_prs(name: &str) -> Demo {
    let mut d = demo(name);
    let (app, now) = (&mut d.app, crate::app::now());
    let hours = |h: i64| now - h * 3600 - 30;
    let by = |name: &str, vote| Reviewer { name: name.into(), vote, you: name == "You" };
    let pr = |id, title: &str, author: &str, age, group, my_vote, reviewers| Pr {
        id,
        title: title.into(),
        author: author.into(),
        draft: false,
        source: if id == 412 { "feature/214-giftCards".into() } else { format!("feature/{id}") },
        target: "main".into(),
        source_commit: format!("commit-{id}"),
        target_commit: String::new(),
        created: hours(age),
        reviewers,
        my_vote,
        group,
    };
    let list = vec![
        pr(412, "Gift cards at checkout", "Priya Shah", 2, Group::Review, 0, vec![by("You", 0), by("Tom Reed", 10)]),
        pr(409, "Faster search", "Tom Reed", 26, Group::Review, 0, vec![by("You", 0)]),
        pr(415, "Print shipping labels", "Alex Hill", 5, Group::Yours, 0, vec![by("Tom Reed", -5)]),
        pr(410, "Fix the sale banner", "Alex Hill", 30, Group::Yours, 0, vec![by("Priya Shah", 10)]),
        pr(405, "Tidy the build scripts", "Tom Reed", 50, Group::Voted, 10, vec![by("You", 10)]),
        pr(398, "Email receipts", "Priya Shah", 75, Group::Voted, -5, vec![by("You", -5)]),
    ];
    app.prs.remote = Some(Remote { org: "https://dev.azure.com/example".into(), project: "Paperback".into(), repo: "Paperback".into() });
    app.prs.looked.insert(398, ("older".into(), None));
    app.prs.looked.insert(412, ("commit-412".into(), Some("older".into())));
    app.handle(Msg::News(News::List(Ok(list))));
    let gift = app.worktree();
    let mut files = crate::diff::all(&gift, crate::diff::Scope::Branch, None).unwrap().unwrap().1;
    crate::diff::colour_all(&gift, crate::diff::Scope::Branch, &mut files, &[]);
    app.press(Button::PrList(true));
    app.handle(Msg::News(News::Files { id: 412, head: "commit-412".into(), scope: crate::diff::Scope::Branch, files: Ok(files) }));
    let said = |author: &str, minutes: i64, text: &str| Comment { author: author.into(), when: now - minutes * 60 - 30, text: text.into() };
    let code = Some("src/Orders/CheckoutService.cs".into());
    let threads = vec![
        Thread {
            id: 1,
            file: code.clone(),
            line: 8,
            removed: false,
            open: true,
            comments: vec![
                said("Tom Reed", 70, "What happens if two people use the same card at once?"),
                said("Priya Shah", 40, "Good point. I'll add a lock and a test."),
            ],
        },
        Thread { id: 2, file: None, line: 0, removed: false, open: true, comments: vec![said("Tom Reed", 65, "Do we want this behind a setting at first?")] },
        Thread { id: 3, file: code, line: 3, removed: false, open: false, comments: vec![said("Tom Reed", 90, "Typo in the parameter name")] },
    ];
    let details = Details {
        description: DESCRIPTION.into(),
        work_items: vec![(214, "Gift cards at checkout".into())],
        checks: vec![("Build and test".into(), Check::Passed), ("Preview deploy".into(), Check::Running)],
        threads,
        threads_problem: None,
    };
    app.handle(Msg::News(News::Details(412, Ok(details))));
    d
}

#[test]
fn screenshots_pull_requests() {
    let mut d = demo_prs("prs");
    check("pull-requests", &mut d.app);
}

#[test]
fn screenshots_pull_request_changes() {
    let mut d = demo_prs("pr-changes");
    let mut t = Terminal::new(TestBackend::new(SIZE.width, SIZE.height)).unwrap();
    press(&mut d.app, &[KeyCode::Tab]);
    t.draw(|f| ui::draw(&mut d.app, f, true)).unwrap();
    press(&mut d.app, &[KeyCode::Char(' ')]);
    press(&mut d.app, &[KeyCode::Down; 19]);
    press(&mut d.app, &[KeyCode::Enter]);
    press(&mut d.app, &"Please add a test for an empty card.".chars().map(KeyCode::Char).collect::<Vec<_>>());
    press(&mut d.app, &[KeyCode::Enter]);
    check("pull-request-changes", &mut d.app);
}

fn screen(app: &mut App) -> String {
    let mut t = Terminal::new(TestBackend::new(SIZE.width, SIZE.height)).unwrap();
    t.draw(|f| ui::draw(app, f, true)).unwrap();
    let buf = t.backend().buffer();
    (0..SIZE.height).map(|y| (0..SIZE.width).map(|x| buf[(x, y)].symbol()).collect::<String>() + "\n").collect()
}

#[test]
fn pull_requests_leave_your_session_where_it_was() {
    let mut d = demo_prs("prs-back");
    let app = &mut d.app;
    let s = screen(app);
    let at = |t: &str| s.find(t).unwrap_or_else(|| panic!("{t} isn't on screen"));
    assert!(at("Needs your review") < at("Your PRs") && at("Your PRs") < at("You have voted"));
    assert_eq!((app.prs.to_do(), app.selected.as_deref()), (2, None));
    // Someone else's scan of sessions mustn't pull you out.
    app.handle(Msg::Scan { worktrees: vec![], sessions: app.sessions.clone(), live: Some(app.live.clone()), work: app.work.clone() });
    assert!(app.prs.on && app.selected.is_none());
    press(app, &[KeyCode::Char(']'), KeyCode::Char(']')]);
    assert_eq!(app.prs.selected, Some(415));
    press(app, &[KeyCode::Esc]);
    assert!(!app.prs.on);
    assert_eq!(app.selected.as_deref(), Some("a"));
    assert!(app.worktree().ends_with("214-gift-cards"));
}

#[test]
fn only_working_and_asking_sessions_are_marked() {
    let mut d = demo("marks");
    let app = &mut d.app;
    let row = |app: &mut App, n: usize| screen(app).lines().nth(2 + n).unwrap().chars().take(38).collect::<String>().trim_end().to_string();
    let starts = [" Happening now", " 1 ? 214 - Gift cards - Plan", " 2 ⠋ 231 - Faster", " Everything else", " ▾ 214 Gift cards", "   3   Implement", "   4   Research", " ▸     No ticket"];
    for (n, want) in starts.iter().enumerate() {
        let got = row(app, n + 1);
        assert!(got.starts_with(want), "{got:?} should start with {want:?}");
    }
    assert!(screen(app).contains("? 1 asking"));
    app.frame = 1;
    assert!(row(app, 3).starts_with(" 2 ⠙ "));
    assert!(app.animating());
    app.live.remove("b");
    assert!(!app.animating());
}

#[test]
fn tickets_open_close_and_follow_the_selected_session() {
    let mut d = demo("tickets");
    let app = &mut d.app;
    let ctrl_g = |app: &mut App, k: char| {
        app.handle(Msg::Input(Event::Key(KeyEvent::new(KeyCode::Char('g'), KeyModifiers::CONTROL))));
        press(app, &[KeyCode::Char(k)]);
    };
    // Numbers count what's on show: "d" has no ticket, and its group is closed.
    assert_eq!(app.numbered(), [2, 1, 0, 4]);
    ctrl_g(app, 'x');
    assert_eq!(app.numbered(), [2, 1, 0, 4, 3]);
    ctrl_g(app, 'x');
    assert_eq!(app.numbered(), [2, 1]);
    app.select("d".into(), false);
    assert_eq!(app.numbered(), [2, 1, 3]);
    // When the one you're on finishes, it stays on show under its ticket.
    app.select("c".into(), false);
    assert_eq!(app.numbered(), [2, 1, 3]);
    let (sessions, mut live) = (app.sessions.clone(), app.live.clone());
    live.get_mut("c").unwrap().status = Status::Ready;
    app.handle(Msg::Scan { worktrees: vec![], sessions, live: Some(live), work: Default::default() });
    assert_eq!(app.numbered(), [1, 0, 2, 4, 3]);
}

#[test]
fn votes_only_after_you_confirm_and_never_on_your_own() {
    let mut d = demo_prs("prs-vote");
    let app = &mut d.app;
    press(app, &[KeyCode::Char('V'), KeyCode::Down, KeyCode::Enter]);
    assert!(matches!(app.dialog, Some(Dialog::Vote { at: 1, confirming: true, sending: false })));
    // Enter again isn't a yes.
    press(app, &[KeyCode::Enter]);
    assert!(matches!(app.dialog, Some(Dialog::Vote { sending: false, .. })));
    press(app, &[KeyCode::Char('n'), KeyCode::Esc]);
    assert!(app.dialog.is_none());
    app.select_pr(Some(415));
    press(app, &[KeyCode::Char('V')]);
    assert!(app.dialog.is_none());
}

#[test]
fn new_commits_can_be_told_apart() {
    let mut d = demo_prs("prs-new");
    let app = &mut d.app;
    let mut list = app.prs.list.clone().unwrap();
    assert!(!app.prs.changed(&list[0]) && app.prs.changed(&list[5]));
    list[0].source_commit = "commit-next".into();
    app.handle(Msg::News(News::List(Ok(list.clone()))));
    assert!(app.prs.changed(&list[0]));
    assert_eq!(app.prs.since(&list[0]), Some("commit-412"));
    app.press(Button::PrTab(PrTab::Changes));
    assert!(!app.prs.changed(&list[0]));
    assert_eq!(app.prs.since(&list[0]), Some("commit-412"));
    // Changes that were compared before the new commits arrived are out of date.
    app.handle(Msg::News(News::Files { id: 412, head: "commit-412".into(), scope: crate::diff::Scope::Branch, files: Ok(vec![]) }));
    assert!(!app.review().files.is_empty());
}

#[test]
fn screenshots_new_session() {
    let mut d = demo("new");
    let mut press = |code, modifiers| d.app.handle(Msg::Input(Event::Key(KeyEvent::new(code, modifiers))));
    press(KeyCode::Char('g'), KeyModifiers::CONTROL);
    for key in [KeyCode::Char('n'), KeyCode::Right].into_iter().chain("214".chars().map(KeyCode::Char)) {
        press(key, KeyModifiers::NONE);
    }
    check("new-session", &mut d.app);
}

#[test]
fn screenshots_comment() {
    let mut d = demo("comment");
    let path = d.app.worktree().join("src/Orders/CheckoutService.cs");
    d.app.open_file_now(path);
    let mut t = Terminal::new(TestBackend::new(SIZE.width, SIZE.height)).unwrap();
    t.draw(|f| ui::draw(&mut d.app, f, true)).unwrap();
    d.app.file.as_mut().unwrap().marked = Some((8, 9));
    press(&mut d.app, &[KeyCode::Enter]);
    d.app.handle(Msg::Input(Event::Paste("What if the card belongs to someone else?\n\nAdd a test where the code is real but another customer bought it.".into())));
    check("comment", &mut d.app);
}

#[test]
fn screenshots_ticket() {
    let mut d = demo("ticket");
    d.app.command(KeyEvent::new(KeyCode::Char('i'), KeyModifiers::NONE));
    check("ticket", &mut d.app);
}

#[test]
fn screenshots_next() {
    let mut d = demo("next");
    // Running, but not in another terminal.
    d.app.live.get_mut("a").unwrap().background = true;
    d.app.command(KeyEvent::new(KeyCode::Char('i'), KeyModifiers::NONE));
    press(&mut d.app, &[KeyCode::Char('N')]);
    check("next", &mut d.app);
}

#[test]
fn knows_what_comes_next() {
    use crate::app::{Act, Place};
    use crate::plan::Plan;
    let mut d = demo("next-step");
    let app = &mut d.app;
    app.live.get_mut("a").unwrap().background = true;
    let plan = |text: &str| Some(Plan::read(text));
    // Claude finished phase 2, so the same session carries on.
    let n = app.next_step("214");
    assert_eq!((n.act, n.command.as_str()), (Act::Tell("a".into()), "Phase 2 looks good. Start phase 3"));
    assert!(n.notes[0].1.contains("Phase 2 has 1 check with no result noted"));
    // Part way through, or busy.
    app.work.get_mut("214").unwrap().plan = plan(&PLAN.replacen("[ ]", "[x]", 1));
    assert_eq!(app.next_step("214").command, "Carry on with phase 3");
    app.live.get_mut("a").unwrap().status = Status::Working;
    assert_eq!(app.next_step("214").act, Act::Open("a".into()));
    app.live.get_mut("a").unwrap().status = Status::Ready;
    // Everything built, then with a pull request, then merged.
    app.work.get_mut("214").unwrap().plan = plan(&PLAN.replace("[ ]", "[x]"));
    assert_eq!(app.next_step("214").command, "/cs-pr");
    app.work.get_mut("214").unwrap().merged = true;
    assert_eq!(app.next_step("214").act, Act::Tidy);
    app.work.get_mut("214").unwrap().merged = false;
    // Not signed off.
    let draft = PLAN.replace("[x]", "[ ]").replace("**Approved**", "**Draft**");
    app.work.get_mut("214").unwrap().plan = plan(&draft);
    assert_eq!(app.next_step("214").act, Act::ReadPlan);
    // Signed off, with no session to build it, so a new one goes where the plan is.
    app.work.get_mut("214").unwrap().plan = plan(&PLAN.replace("[x]", "[ ]"));
    app.sessions.retain(|s| s.id != "a");
    let n = app.next_step("214");
    assert_eq!((&n.act, n.command.as_str()), (&Act::Start(Some(Kind::Implement)), "/cs-implement 214"));
    assert!(matches!(&n.places[0], Place::Existing(p) if p.ends_with("214-gift-cards")) && n.notes.is_empty());
    app.dialog = Some(Dialog::Next(n));
    // A new worktree wouldn't have the plan.
    press(app, &[KeyCode::Char('w')]);
    assert!(matches!(&app.dialog, Some(Dialog::Next(n)) if n.notes.len() == 1));
    // Letters are only the command while editing it.
    press(app, &[KeyCode::Char('e'), KeyCode::Char(' '), KeyCode::Char('w'), KeyCode::Enter]);
    assert!(matches!(&app.dialog, Some(Dialog::Next(n)) if n.command == "/cs-implement 214 w" && n.place == 1 && !n.editing));
    press(app, &[KeyCode::Esc]);
    assert!(app.dialog.is_none());
    // Research that's going on doesn't stop you planning.
    let n = app.next_step("231");
    assert_eq!(n.command, "/cs-plan 231");
}

#[test]
fn a_tickets_page_leads_to_its_plan_and_changes_and_back() {
    let mut d = demo("ticket-page");
    let draw = |a: &mut App| {
        let mut t = Terminal::new(TestBackend::new(SIZE.width, SIZE.height)).unwrap();
        t.draw(|f| ui::draw(a, f, true)).unwrap();
        t.backend().buffer().content.iter().map(|c| c.symbol()).collect::<String>()
    };
    d.app.select("d".into(), false);
    d.app.click_ticket("214".into());
    assert!(d.app.on_ticket());
    assert_eq!(d.app.current().map(|s| s.ticket.as_str()), Some("214"));
    // Starts on the phase that was finished last.
    assert_eq!(d.app.ticket.as_ref().unwrap().at, 1);
    assert!(draw(&mut d.app).contains("2 of 3 checks passed"));
    press(&mut d.app, &[KeyCode::Down, KeyCode::Char('p')]);
    assert!(d.app.file.as_ref().is_some_and(|f| f.path.ends_with("docs/work/214-gift-cards/plan.md")));
    press(&mut d.app, &[KeyCode::Esc]);
    assert!(d.app.on_ticket());
    press(&mut d.app, &[KeyCode::Char('d')]);
    assert!(d.app.reviewing);
    press(&mut d.app, &[KeyCode::Esc]);
    assert!(d.app.on_ticket());
    press(&mut d.app, &[KeyCode::Down, KeyCode::Down, KeyCode::Down]);
    assert_eq!(d.app.ticket.as_ref().unwrap().at, 3);
    // Clicking it again closes it, and the session comes back.
    d.app.click_ticket("214".into());
    assert!(d.app.on_ticket());
    press(&mut d.app, &[KeyCode::Esc]);
    assert!(d.app.ticket.is_none());
}

#[test]
fn comments_need_a_line_and_stay_until_sent() {
    let mut d = demo("comments");
    d.app.review_now();
    let mut t = Terminal::new(TestBackend::new(SIZE.width, SIZE.height)).unwrap();
    t.draw(|f| ui::draw(&mut d.app, f, true)).unwrap();
    let text = |t: &str| t.chars().map(KeyCode::Char).collect::<Vec<_>>();
    let seen = d.app.seen.clone();
    // On a file's heading. The words used to run as keys, and the spaces marked files as seen.
    press(&mut d.app, &[KeyCode::Enter]);
    press(&mut d.app, &text("why is this here"));
    assert!(matches!(&d.app.dialog, Some(Dialog::Comment(w)) if w.text() == "why is this here"));
    press(&mut d.app, &[KeyCode::Tab]);
    assert_eq!(d.app.review().notes.len(), 1);
    assert_eq!(d.app.seen, seen);
    // Enter on it opens it again. Leaving with Esc changes nothing.
    let on_note = |a: &mut App| {
        let r = a.review();
        r.cursor = r.rows().iter().position(|r| matches!(r.at, crate::review::At::Note(..))).unwrap();
    };
    on_note(&mut d.app);
    press(&mut d.app, &[KeyCode::Enter]);
    press(&mut d.app, &text(" at all"));
    press(&mut d.app, &[KeyCode::Esc]);
    assert_eq!(d.app.review().notes[0].text, "why is this here");
    press(&mut d.app, &[KeyCode::Enter]);
    press(&mut d.app, &text(" now"));
    d.app.handle(Msg::Input(Event::Key(KeyEvent::new(KeyCode::Char('j'), KeyModifiers::CONTROL))));
    press(&mut d.app, &text("please"));
    press(&mut d.app, &[KeyCode::Tab]);
    assert_eq!(d.app.review().notes.iter().map(|n| n.text.as_str()).collect::<Vec<_>>(), ["why is this here now\nplease"]);
    // Its session is open in another terminal, so sending can't work and nothing is lost.
    let id = d.app.selected.clone().unwrap();
    d.app.terms.remove(&id);
    press(&mut d.app, &[KeyCode::Up, KeyCode::Enter]);
    press(&mut d.app, &text("and this"));
    press(&mut d.app, &[KeyCode::Enter]);
    assert_eq!(d.app.review().notes.len(), 2);
    press(&mut d.app, &[KeyCode::Char('S')]);
    assert_eq!((d.app.review().notes.len(), d.app.waiting()), (2, 0));
    assert!(d.app.reviewing);
}

const CHAT: &str = "\
\x1b[1m ❯ Carry on with phase 2\x1b[0m

 \x1b[38;2;143;209;158m●\x1b[0m \x1b[1mEdit\x1b[0m(src/Orders/CheckoutService.cs)
   ⎿  Added 5 lines

 \x1b[38;2;143;209;158m●\x1b[0m \x1b[1mBash\x1b[0m(dotnet test --filter Checkout)
   ⎿  Passed: 14, Failed: 0

 ● Phase 2 is done. Checkout now takes a gift card first and charges
   the rest to the customer's card.

   - An expired or empty gift card is ignored.
   - The order records how much each one paid.

   Shall I start phase 3, refunds?
";

const DESCRIPTION: &str = "\
## What changed

Customers can pay for some or all of an order with a **gift card**. Checkout uses the gift card
first and charges the rest to their payment card.

## Test steps

- [x] Unit tests for checkout pass
- [ ] Pay for an order that costs more than the gift card holds
";

const PLAN: &str = "\
# 214: Gift cards at checkout

| Status | **Approved** 2026-12-18 by Ed |
| --- | --- |
| Branch | `feature/214-giftCards` |

## Goal

Customers can pay for some or all of an order with a **gift card**.

## Decisions

| Question | Decision | Why |
| --- | --- | --- |
| More than one card per order? | No, one for now | Nobody has asked for it, and refunds get much harder |
| What if it doesn't cover the order? | Charge the rest to the payment card | Customers expect it |

## Phases

### Phase 1: Store gift cards and their balances

- [x] Add the table and its migration
- [x] Read and spend a balance

**Checks**
- `dotnet test tests/GiftCards`: all pass ✅ 9 passed

### Phase 2: Take the gift card off first at checkout

- [x] Spend the gift card, then charge what's left
- [x] Show what came off on the receipt

**Checks**
- `dotnet test tests/Orders`: all pass ✅ 12 passed
- An order the card covers in full charges nothing ✅ charged 0.00
- Manual: pay for a book with a gift card in the shop

```csharp
var fromGift = Math.Min(giftCard.Balance, order.Total);
```

### Phase 3: Put the money back for refunds

- [ ] Work out how much of the refund came from the card
- [ ] Add it back to the balance

**Checks**
- `dotnet test tests/Refunds`: all pass

### Phase 4: Show the balance in the account page

- [ ] Add it under saved cards

## Changes during implementation

- 2026-12-21: A used-up card is kept, so refunds have somewhere to go
";

const REFUNDS: &str = "\
namespace Paperback.Refunds;

public sealed class RefundService(IPayments payments, IGiftCards giftCards)
{
    public async Task RefundAsync(Order order)
    {
        // A gift card gets back what it paid, and the payment card gets the rest
        var spent = await giftCards.SpentOnAsync(order.Id);
        foreach (var use in spent)
        {
            await giftCards.AddAsync(use.Card, use.Amount);
        }

        var fromCard = order.Total - spent.Sum(use => use.Amount);
        await payments.RefundAsync(order.Id, fromCard);
    }
}
";

const CODE_BEFORE: &str = "\
namespace Paperback.Orders;

public sealed class CheckoutService(IPayments payments)
{
    public async Task<Receipt> PayAsync(Order order, Card card)
    {
        await payments.ChargeAsync(card, order.Total);
        return new Receipt(order.Id, order.Total);
    }
}
";

const CODE_AFTER: &str = "\
namespace Paperback.Orders;

public sealed class CheckoutService(IPayments payments, IGiftCards giftCards)
{
    public async Task<Receipt> PayAsync(Order order, Card card, string? giftCode)
    {
        // Use the gift card first, then charge what's left
        var giftCard = await giftCards.FindAsync(giftCode);
        var fromGift = Math.Min(giftCard?.Balance ?? 0, order.Total);

        await giftCards.SpendAsync(giftCard, fromGift);
        await payments.ChargeAsync(card, order.Total - fromGift);
        return new Receipt(order.Id, order.Total, fromGift);
    }
}
";

/// The demo with pipelines on show: a deploy that's waiting for you, and an earlier one that failed.
fn demo_pipes(name: &str) -> Demo {
    use crate::app::{Overview, PipeNews};
    use crate::pipes::*;
    let mut d = demo_prs(name);
    let (app, now) = (&mut d.app, crate::app::now());
    let minutes = |m: i64| now - m * 60 - 20;
    let run = |id: u64, pipeline: u64, number: &str, state, ago: i64| Run {
        id,
        pipeline,
        number: number.into(),
        state,
        branch: "main".into(),
        commit: format!("commit-{id}"),
        by: "Priya Shah".into(),
        started: minutes(ago),
        finished: if state == State::Running { 0 } else { minutes(ago - 30) },
    };
    let step = |stage: &str, name: &str, state, secs: i64, log| Step {
        id: format!("{stage}-{name}"),
        job: "Deploy".into(),
        name: name.into(),
        state,
        started: minutes(40),
        finished: if state == State::Running { 0 } else { minutes(40) + secs },
        log,
    };
    let stage = |name: &str, state, secs: i64, steps: Vec<Step>| Stage {
        key: name.into(),
        name: name.into(),
        state,
        started: if secs > 0 { now - secs } else { 0 },
        finished: if secs > 0 && state != State::Running { now } else { 0 },
        approvals: if state == State::Waiting { vec![Approval { id: format!("ask-{name}"), yours: Some(true), since: minutes(38) }] } else { vec![] },
        steps,
        error: if state == State::Failed { "The command timed out after 120 seconds".into() } else { String::new() },
    };
    use State::*;
    let working = vec![step("h", "Download the build", Passed, 18, None), step("h", "Update the database", Running, 0, None), step("h", "Deploy the site", NotStarted, 0, None)];
    let live = vec![
        stage("Clean workspace", Passed, 12, vec![]),
        stage("Test 1", Passed, 401, vec![]),
        stage("Test 2", Passed, 415, vec![]),
        stage("Demo", Passed, 422, vec![]),
        stage("Northside Books", Waiting, 0, vec![]),
        stage("Mill Lane Books", Waiting, 0, vec![]),
        stage("Harbour Books", Running, 134, working),
        stage("Shared services", NotStarted, 0, vec![]),
    ];
    let broken = vec![
        step("m", "Download the build", Passed, 18, None),
        step("m", "Check the settings", Passed, 9, None),
        step("m", "Update the database", Failed, 151, Some(12)),
        step("m", "Deploy the site", Skipped, 0, None),
    ];
    let failed = vec![stage("Clean workspace", Passed, 12, vec![]), stage("Test 1", Passed, 390, vec![]), stage("Mill Lane Books", Failed, 189, broken)];
    let names = ["Build", "Deploy to production", "Deploy to testing", "PR build", "Update settings"];
    let deploys = vec![run(87, 2, "20261222.2", Running, 64), run(86, 2, "20261220.1", Passed, 2900), run(85, 2, "20261217.1", Failed, 7300), run(84, 2, "20261213.1", Passed, 13000), run(83, 2, "20261210.3", Cancelled, 17300)];
    let mut recent = vec![run(90, 1, "4.13.0", Running, 3), run(89, 4, "20261222.7", Passed, 22), run(88, 3, "20261222.1", Passed, 185), run(70, 5, "20261221.1", Failed, 1500)];
    recent.extend(deploys.clone());
    recent.sort_by_key(|r| std::cmp::Reverse(r.id));
    let pipelines = names.iter().enumerate().map(|(i, n)| Pipeline { id: i as u64 + 1, name: (*n).into() }).collect();
    app.handle(Msg::Pipes(PipeNews::Overview(Ok(Overview { pipelines, recent, live: vec![(87, live)] }))));
    app.press(Button::PipeList);
    app.handle(Msg::Pipes(PipeNews::Runs(2, Ok(deploys))));
    app.handle(Msg::Pipes(PipeNews::Stages(85, Ok(failed))));
    let build = |n: &str| Build { number: n.into(), branch: "main".into(), commit: n.into() };
    app.handle(Msg::Pipes(PipeNews::Build(87, Ok(build("4.12.0")))));
    app.handle(Msg::Pipes(PipeNews::Build(85, Ok(build("4.11.1")))));
    let change = |pr: &str, title: &str, author: &str| Change { pr: pr.into(), title: title.into(), author: author.into() };
    let added = vec![change("412", "214: Gift cards at checkout", "Priya Shah"), change("409", "231: Faster search", "Tom Reed"), change("398", "240: Email receipts", "Alex Hill")];
    for (stage, was) in [("Northside Books", "4.11.2"), ("Mill Lane Books", "4.11.0")] {
        let i = Inside { was: build(was), now: build("4.12.0"), added: added.clone(), lost: vec![], migrations: vec!["AddGiftCards".into(), "IndexOrders".into()] };
        app.handle(Msg::Pipes(PipeNews::Inside(87, Some(stage.into()), Ok(Some(i)))));
    }
    let line = |mark, text: &str| (mark, text.to_string());
    let log = vec![
        line(Mark::Heading, "Starting: Update the database"),
        line(Mark::Plain, "Applying AddWishLists"),
        line(Mark::Plain, "Applying IndexCustomers"),
        line(Mark::Plain, "Creating index IX_Customers_Email"),
        line(Mark::Warning, "Waiting for a lock on Customers"),
        line(Mark::Error, "The command timed out after 120 seconds"),
        line(Mark::Plain, "IndexCustomers was rolled back"),
        line(Mark::Error, "The step exited with code 1"),
    ];
    app.handle(Msg::Pipes(PipeNews::Log(85, 12, Ok(log))));
    d
}

#[test]
fn screenshots_pipelines() {
    check("pipelines", &mut demo_pipes("pipes").app);
}

#[test]
fn screenshots_pipeline_approval() {
    let mut d = demo_pipes("pipes-approve");
    press(&mut d.app, &[KeyCode::Char('A'), KeyCode::Enter]);
    check("pipeline-approval", &mut d.app);
}

#[test]
fn screenshots_pipeline_log() {
    let mut d = demo_pipes("pipes-log");
    d.app.select_run(Some(85));
    press(&mut d.app, &[KeyCode::Enter]);
    check("pipeline-log", &mut d.app);
}

#[test]
fn approves_only_after_you_say_yes() {
    use crate::app::PipeNews;
    let mut d = demo_pipes("pipes-yes");
    let app = &mut d.app;
    let now = |app: &App| match &app.dialog {
        Some(Dialog::Approve(a)) => Some((a.items.iter().map(|i| i.ticked).collect::<Vec<_>>(), a.asking, a.sending)),
        _ => None,
    };
    // It starts on the stage that's waiting for you, with only that one ticked.
    press(app, &[KeyCode::Char('A')]);
    assert_eq!(now(app), Some((vec![true, false], None, false)));
    // Nothing but y sends it, and y does nothing until it has asked.
    press(app, &[KeyCode::Char('y'), KeyCode::Enter, KeyCode::Enter, KeyCode::Char(' ')]);
    assert_eq!(now(app), Some((vec![true, false], Some(true), false)));
    press(app, &[KeyCode::Esc]);
    assert_eq!(now(app), Some((vec![true, false], None, false)));
    // Typing a comment with a y in it isn't a yes either.
    press(app, &[KeyCode::Enter, KeyCode::Char('n'), KeyCode::Char('c'), KeyCode::Char('y'), KeyCode::Enter]);
    assert_eq!(now(app), Some((vec![true, false], None, false)));
    // With nothing ticked there's nothing to ask.
    press(app, &[KeyCode::Char(' '), KeyCode::Enter]);
    assert_eq!(now(app), Some((vec![false, false], None, false)));
    press(app, &[KeyCode::Char(' '), KeyCode::Char('X'), KeyCode::Char('y')]);
    assert_eq!(now(app), Some((vec![true, false], Some(false), true)));
    app.handle(Msg::Pipes(PipeNews::Answered { run: 87, approve: false, done: vec!["Northside Books".into()], problem: None }));
    assert!(now(app).is_none());
    // A run that isn't waiting has nothing to approve.
    app.select_run(Some(85));
    press(app, &[KeyCode::Char('A')]);
    assert!(app.dialog.is_none());
}

#[test]
fn pipelines_leave_your_session_where_it_was() {
    let mut d = demo_pipes("pipes-back");
    let app = &mut d.app;
    assert_eq!((app.pipes.all_for_you(), app.pipes.run), (2, Some(87)));
    let s = screen(app);
    assert!(s.contains("Pipelines 2") && s.contains("Update the database, step 2 of 3"));
    // A failed stage opens at its first error, and Esc goes back a step at a time.
    app.select_run(Some(85));
    press(app, &[KeyCode::Tab]);
    assert!(matches!(app.pipes.log_rows()[app.pipes.row], crate::app::LogRow::Line(2, 5)));
    press(app, &[KeyCode::Char('n')]);
    assert!(matches!(app.pipes.log_rows()[app.pipes.row], crate::app::LogRow::Line(2, 7)));
    press(app, &[KeyCode::Esc, KeyCode::Esc]);
    assert!(!app.pipes.on && !app.prs.on);
    assert_eq!(app.selected.as_deref(), Some("a"));
    assert!(screen(app).contains("Pipelines 2"));
}

/// The demo with everything fetched, back on sessions, with the menu open and its files listed.
fn demo_any(name: &str) -> Demo {
    let mut d = demo_pipes(name);
    d.app.press(Button::PrList(false));
    d.app.select("a".into(), false);
    d.app.open_any();
    let files = ["src/Orders/GiftCard.cs", "src/Orders/CheckoutService.cs", "docs/work/214-gift-cards/plan.md", "src/Catalogue/Pipe.cs"];
    d.app.handle(Msg::FileList(d.app.worktree(), files.map(String::from).to_vec()));
    d
}

fn typed(app: &mut App, text: &str) {
    press(app, &text.chars().map(KeyCode::Char).collect::<Vec<_>>());
}

fn first(app: &App) -> Option<crate::app::Go> {
    let Some(Dialog::Any(a)) = &app.dialog else { return None };
    a.shown.get(a.at).map(|f| f.go.clone())
}

#[test]
fn screenshots_anything() {
    let mut d = demo_any("any");
    typed(&mut d.app, "gift");
    let hit = |place: &str, text: &str| (place.to_string(), text.to_string());
    let found = vec![hit("src/Orders/CheckoutService.cs:8", "var giftCard = await giftCards.FindAsync(giftCode);"), hit("docs/work/214-gift-cards/plan.md:24", "- [ ] Refund to the gift card first")];
    d.app.handle(Msg::Found("gift".into(), found));
    check("anything", &mut d.app);
}

#[test]
fn typing_a_tab_takes_you_to_it() {
    use crate::app::Go;
    let mut d = demo_any("any-tabs");
    let app = &mut d.app;
    let mut go = |text: &str| {
        app.open_any();
        app.handle(Msg::FileList(app.worktree(), vec!["src/pipelines/Pipelines.cs".into()]));
        typed(app, text);
        press(app, &[KeyCode::Enter]);
        (app.pipes.on, app.prs.on, app.reviewing, app.dialog.is_none())
    };
    // Whatever else has the same name, the tab comes first.
    assert_eq!(go("pipelines"), (true, false, false, true));
    assert_eq!(go("prs"), (false, true, false, true));
    assert_eq!(go("pull req"), (false, true, false, true));
    assert_eq!(go("sessions"), (false, false, false, true));
    assert_eq!(go("changes"), (false, false, true, true));
    assert_eq!(go("chat"), (false, false, false, true));
    assert_eq!(go("PIPE"), (false, false, false, false));
    app.dialog = None;
    // Without Azure DevOps there's nowhere to go.
    app.prs.remote = None;
    app.open_any();
    typed(app, "pipelines");
    assert!(!matches!(first(app), Some(Go::Tab(_))));
}

#[test]
fn finds_anything_and_opens_it() {
    use crate::app::Go;
    let mut d = demo_any("any-find");
    let app = &mut d.app;
    // It starts with what's waiting for you.
    assert_eq!(first(app), Some(Go::Session("c".into())));
    typed(app, "gcard");
    assert_eq!(first(app), Some(Go::File("src/Orders/GiftCard.cs".into())));
    press(app, &[KeyCode::Backspace; 5]);
    typed(app, "412");
    press(app, &[KeyCode::Enter]);
    assert_eq!((app.prs.on, app.prs.selected), (true, Some(412)));
    app.open_any();
    typed(app, "vote");
    press(app, &[KeyCode::Enter]);
    assert!(matches!(app.dialog, Some(Dialog::Vote { .. })));
    app.dialog = None;
    app.open_any();
    typed(app, "to production");
    press(app, &[KeyCode::Enter]);
    assert_eq!((app.pipes.on, app.pipes.selected), (true, Some(2)));
    // Tab narrows it to one kind.
    app.open_any();
    press(app, &[KeyCode::Tab; 4]);
    typed(app, "b");
    let Some(Dialog::Any(a)) = &app.dialog else { panic!() };
    assert!(!a.shown.is_empty() && a.shown.iter().all(|f| matches!(f.go, Go::Pipeline(_))));
}

#[test]
fn two_taps_of_shift_open_the_menu() {
    use ratatui::crossterm::event::{KeyEventKind, ModifierKeyCode};
    let mut d = demo("shift");
    let app = &mut d.app;
    let key = |app: &mut App, code, kind| app.handle(Msg::Input(Event::Key(KeyEvent::new_with_kind(code, KeyModifiers::NONE, kind))));
    let shift = KeyCode::Modifier(ModifierKeyCode::LeftShift);
    let tap = |app: &mut App, code| {
        key(app, code, KeyEventKind::Press);
        key(app, code, KeyEventKind::Release);
    };
    // Typing two capitals isn't a double tap.
    tap(app, shift);
    tap(app, KeyCode::Char('A'));
    tap(app, shift);
    assert!(app.dialog.is_none());
    tap(app, shift);
    assert!(matches!(app.dialog, Some(Dialog::Any(_))));
}

/// Opens the settings, with a plan and an extra session type to show.
fn with_settings(app: &mut App) {
    let mut s = (*settings::get()).clone();
    s.set(Id::Options, Some("--model opus"), false).unwrap();
    s.set(Id::Chrome, Some("off"), false).unwrap();
    settings::put_in_use(s);
    app.prefix = true;
    press(app, &[KeyCode::Char(',')]);
}

#[test]
fn screenshots_settings() {
    let mut d = demo("settings");
    with_settings(&mut d.app);
    check("settings", &mut d.app);
}

#[test]
fn screenshots_settings_preview() {
    let mut d = demo("settings-preview");
    with_settings(&mut d.app);
    d.app.settings_preview = true;
    // On to the ticket folder, past the session types.
    press(&mut d.app, &[KeyCode::Char(']'), KeyCode::Char(']'), KeyCode::Down, KeyCode::Down, KeyCode::Down, KeyCode::Down, KeyCode::Down]);
    assert_eq!(d.app.settings.as_ref().unwrap().at, SettingRow::Set(Id::PhaseWord));
    check("settings-preview", &mut d.app);
}

#[test]
fn settings_change_what_coded_does() {
    let mut d = demo("settings-keys");
    let app = &mut d.app;
    let text = |t: &str| t.chars().map(KeyCode::Char).collect::<Vec<_>>();
    let screen = |a: &mut App| {
        let mut t = Terminal::new(TestBackend::new(SIZE.width, SIZE.height)).unwrap();
        t.draw(|f| ui::draw(a, f, true)).unwrap();
        t.backend().buffer().content.iter().map(|c| c.symbol()).collect::<String>()
    };
    let open = |a: &mut App, id| a.show_settings(Some(SettingRow::Set(id)));
    // A switch, and back to how it was.
    app.show_settings(None);
    press(app, &[KeyCode::Enter]);
    assert!(!settings::get().on(Id::Alerts) && screen(app).contains("1 changed by you"));
    press(app, &[KeyCode::Char('r')]);
    assert!(settings::get().on(Id::Alerts) && !screen(app).contains("changed by"));
    // Typed, with a mistake to put right.
    open(app, Id::Folder);
    press(app, &[KeyCode::Enter]);
    press(app, &[KeyCode::Backspace; 9]);
    press(app, &text("../x"));
    press(app, &[KeyCode::Enter]);
    assert!(screen(app).contains("inside the repository"));
    press(app, &[KeyCode::Esc]);
    assert_eq!(settings::get().text(Id::Folder), "docs/work");
    // A key that would do something elsewhere on the page is only a letter here.
    open(app, Id::NextPr);
    press(app, &[KeyCode::Enter]);
    press(app, &[KeyCode::Backspace; 6]);
    press(app, &text("/ship {ticket}"));
    press(app, &[KeyCode::Enter]);
    assert_eq!(settings::get().text(Id::NextPr), "/ship {ticket}");
    app.live.get_mut("a").unwrap().background = true;
    app.work.get_mut("214").unwrap().plan = Some(crate::plan::Plan::read(&PLAN.replace("[ ]", "[x]")));
    assert_eq!(app.next_step("214").command, "/ship 214");
    // Without a command there's no next step, and it says where to put one.
    let mut s = (*settings::get()).clone();
    s.set(Id::NextPr, Some(""), false).unwrap();
    settings::put_in_use(s);
    app.prefix = true;
    press(app, &[KeyCode::Char('N')]);
    assert!(app.settings.is_none() && app.dialog.is_none() && app.toast.as_ref().unwrap().0.contains("Settings has it"));
    // A new type of session, with its colour and command.
    app.show_settings(Some(SettingRow::AddType));
    press(app, &[KeyCode::Enter]);
    press(app, &text("Review"));
    press(app, &[KeyCode::Enter, KeyCode::Enter]);
    press(app, &text("code-review"));
    press(app, &[KeyCode::Enter]);
    assert_eq!(Kind::from_command("/code-review").map(Kind::label).as_deref(), Some("Review"));
    app.prefix = true;
    press(app, &[KeyCode::Char('n')]);
    assert!(screen(app).contains(" Review "));
    press(app, &[KeyCode::Esc]);
    app.show_settings(Some(SettingRow::Type(3)));
    press(app, &[KeyCode::Char('x')]);
    assert_eq!(settings::get().types().len(), 3);
    // The first key.
    app.toast = None;
    open(app, Id::Prefix);
    press(app, &[KeyCode::Right, KeyCode::Esc]);
    assert!(app.settings.is_none() && screen(app).contains("Ctrl-A then"));
    app.handle(Msg::Input(Event::Key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL))));
    assert!(app.prefix);
    press(app, &[KeyCode::Char('?')]);
    assert!(screen(app).contains("After Ctrl-A"));
}

#[test]
fn settings_are_found_in_the_anything_menu() {
    let mut d = demo("settings-search");
    let app = &mut d.app;
    app.open_any();
    press(app, &"phase is".chars().map(KeyCode::Char).collect::<Vec<_>>());
    let Some(Dialog::Any(a)) = &app.dialog else { panic!() };
    assert_eq!((a.shown[a.at].name.as_str(), a.shown[a.at].place.as_str()), ("A phase is called", "Phase"));
    press(app, &[KeyCode::Enter]);
    assert_eq!(app.settings.as_ref().unwrap().at, SettingRow::Set(Id::PhaseWord));
    // From the page, only settings. Going anywhere else closes it.
    press(app, &[KeyCode::Char('/')]);
    assert!(matches!(&app.dialog, Some(Dialog::Any(a)) if a.shown.len() == settings::ALL.len() + 7 && a.shown.iter().all(|f| f.sort == Sort::Setting)));
    press(app, &[KeyCode::Tab]);
    press(app, &"tidy up".chars().map(KeyCode::Char).collect::<Vec<_>>());
    press(app, &[KeyCode::Enter]);
    assert!(app.settings.is_none());
}

/// Every setting's page and preview, at every size, with every choice.
#[test]
fn settings_and_previews_fit_any_window() {
    let mut d = demo("settings-sizes");
    let app = &mut d.app;
    for (w, h) in [(60, 14), (90, 24), (120, 30), (200, 60)] {
        for preview in [false, true] {
            app.settings_preview = preview;
            app.show_settings(None);
            for _ in 0..45 {
                press(app, &[KeyCode::Down]);
                let row = app.settings.as_ref().unwrap().at;
                let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
                t.draw(|f| ui::draw(app, f, true)).unwrap();
                assert!(app.settings.as_ref().unwrap().drawn.iter().any(|(_, r)| *r == row), "{row:?} isn't on screen at {w}x{h}");
            }
        }
    }
}

/// Tickets on three boards, some of them yours.
fn with_items(app: &mut App) {
    let now = crate::app::now();
    app.prs.remote = Some(Remote { org: "https://dev.azure.com/acme".into(), project: "Paperback".into(), repo: "Paperback".into() });
    let item = |id: u64, title: &str, kind: &str, status: (&str, Category), who: &str, board: &str, hours: i64| Item {
        id,
        title: title.into(),
        kind: kind.into(),
        status: crate::items::Status { name: status.0.into(), category: status.1 },
        who: Some(who).filter(|w| !w.is_empty()).map(|w| Person { name: w.into(), unique: format!("{}@example.com", w.to_lowercase()) }),
        yours: who == "Ed",
        board: format!("Paperback\\{board}"),
        area: "Paperback".into(),
        changed: now - hours * 3600 - 30,
        rank: id as f64,
    };
    let (new, active, resolved) = (("New", Category::ToDo), ("Active", Category::Doing), ("Resolved", Category::Resolved));
    let list = vec![
        item(214, "Gift cards at checkout", "User Story", active, "Ed", "Now", 1),
        item(231, "Faster search", "User Story", active, "Ed", "Now", 3),
        item(198, "Stock alerts", "User Story", resolved, "Ed", "Now", 26),
        item(219, "Refund emails", "User Story", new, "", "Up next", 49),
        item(240, "Totals wrong with two cards", "Bug", new, "", "Up next", 90),
        item(236, "Wish lists", "User Story", new, "", "Up next", 140),
        item(221, "Export orders as CSV", "User Story", new, "", "Later", 500),
        item(187, "Sort books by series", "User Story", new, "", "Later", 900),
        item(226, "Loyalty points", "User Story", active, "Priya", "Now", 4),
        item(233, "Basket on phones", "User Story", active, "Tom", "Now", 5),
        item(205, "Reading lists", "User Story", resolved, "Sam", "Now", 24),
    ];
    let all = [new, active, resolved, ("Closed", Category::Closed), ("Removed", Category::Removed)];
    let statuses: Vec<_> = all.iter().map(|(n, c)| crate::items::Status { name: n.to_string(), category: *c }).collect();
    let project = crate::items::Project { statuses: ["User Story", "Bug"].map(|k| (k.to_string(), statuses.clone())).into(), boards: ["Paperback", "Paperback\\Now", "Paperback\\Up next", "Paperback\\Later"].map(String::from).into() };
    let said = |author: &str, days: i64, text: &str| Comment { author: author.into(), when: now - days * 86400 - 30, text: text.into() };
    let details = crate::items::Details {
        item: list[3].clone(),
        changed_by: "Priya".into(),
        priority: Some(2),
        description: "When a refund goes through, email the customer to say how much came back and where it went. At the moment they only find out from their bank.".into(),
        steps: String::new(),
        criteria: "- An email goes out within a minute of the refund\n- It says how much went back on a gift card, and how much to the bank card\n- Customers can turn these emails off".into(),
        links: vec![crate::items::Link { what: "Predecessor".into(), id: 214, pr: false, item: Some(list[0].clone()) }],
        comments: vec![said("Priya", 2, "Support get about ten calls a week about this."), said("Sam", 1, "Can we reuse the receipt template?")],
        comments_problem: None,
    };
    app.handle(Msg::Items(ItemNews::List(Ok(list), project, "ed@example.com".into())));
    app.handle(Msg::Items(ItemNews::Details(219, Ok(Box::new(details)))));
}

#[test]
fn screenshots_tickets() {
    let mut d = demo("tickets");
    with_items(&mut d.app);
    d.app.show_item(219);
    check("tickets", &mut d.app);
}

#[test]
fn screenshots_start_work() {
    let mut d = demo("start-work");
    let mut s = (*settings::get()).clone();
    s.set(Id::StartBoard, Some("Now"), false).unwrap();
    settings::put_in_use(s);
    with_items(&mut d.app);
    d.app.show_item(219);
    press(&mut d.app, &[KeyCode::Char('s')]);
    check("start-work", &mut d.app);
}

#[test]
fn tickets_are_changed_only_once_you_say_and_stop_if_someone_got_there_first() {
    let mut d = demo("ticket-changes");
    let app = &mut d.app;
    with_items(app);
    app.show_item(219);
    let sessions = app.sessions.len();
    let screen = |a: &mut App| {
        let mut t = Terminal::new(TestBackend::new(SIZE.width, SIZE.height)).unwrap();
        t.draw(|f| ui::draw(a, f, true)).unwrap();
        t.backend().buffer().content.iter().map(|c| c.symbol()).collect::<String>()
    };
    let sending = |a: &App| matches!(&a.dialog, Some(Dialog::Item(i)) if i.sending);
    // Nothing goes until Enter, and then Esc can't take it back.
    press(app, &[KeyCode::Char('s'), KeyCode::Esc]);
    assert!(app.dialog.is_none());
    press(app, &[KeyCode::Char('s')]);
    let Some(Dialog::Item(i)) = &app.dialog else { panic!() };
    let Edit::Start { change, command, .. } = &i.edit else { panic!() };
    let change = change.clone();
    assert_eq!((&change.who, change.status.as_deref(), &change.board, command.as_str()), (&Some(Assign::You), Some("Active"), &None, "/cs-plan 219"));
    press(app, &[KeyCode::Enter]);
    assert!(sending(app));
    press(app, &[KeyCode::Esc]);
    assert!(sending(app) && app.sessions.len() == sessions);
    // Tom had it first, so no session starts.
    let tom = Person { name: "Tom".into(), unique: "tom@example.com".into() };
    let taken = Item { who: Some(tom), status: crate::items::Status { name: "Active".into(), category: Category::Doing }, ..app.items.known(219).unwrap().clone() };
    app.handle(Msg::Items(ItemNews::Changed(219, change.clone(), Ok(Outcome::Moved(Box::new(taken.clone()), "Tom".into())))));
    assert!(screen(app).contains("219 has changed since you looked") && app.sessions.len() == sessions);
    press(app, &[KeyCode::Enter]);
    assert!(app.dialog.is_none() && app.items.known(219).unwrap().who == taken.who);
    // A new status, refused and then taken.
    press(app, &[KeyCode::Char('t'), KeyCode::Down, KeyCode::Down, KeyCode::Tab]);
    press(app, &"Live now".chars().map(KeyCode::Char).collect::<Vec<_>>());
    press(app, &[KeyCode::Enter, KeyCode::Enter]);
    assert!(sending(app));
    app.handle(Msg::Items(ItemNews::Changed(219, change, Err("Rule Error".into()))));
    assert!(!sending(app) && screen(app).contains("Azure DevOps said no: Rule Error"));
    press(app, &[KeyCode::Esc]);
    let closed = Item { status: crate::items::Status { name: "Closed".into(), category: Category::Closed }, ..taken };
    let to = crate::items::Change { status: Some("Closed".into()), ..Default::default() };
    app.handle(Msg::Items(ItemNews::Changed(219, to, Ok(Outcome::Done(Box::new(closed))))));
    assert!(app.toast.as_ref().unwrap().0 == "219 is Closed." && app.items.list.iter().flatten().all(|i| i.id != 219));
}

#[test]
fn tickets_can_be_found_by_name_and_closed_once_merged() {
    let mut d = demo("ticket-names");
    let app = &mut d.app;
    with_items(app);
    let text = |t: &str| t.chars().map(KeyCode::Char).collect::<Vec<_>>();
    // In a new session.
    app.prefix = true;
    press(app, &[KeyCode::Char('n'), KeyCode::Down]);
    press(app, &text("wish"));
    press(app, &[KeyCode::Enter]);
    let Some(Dialog::New(n)) = &app.dialog else { panic!() };
    assert_eq!((n.ticket.as_str(), n.about(), n.claim, n.can_claim()), ("236", "Wish lists", false, true));
    // Marked as yours first, if you ask.
    press(app, &[KeyCode::Down, KeyCode::Down, KeyCode::Down, KeyCode::Char(' '), KeyCode::Enter]);
    assert!(matches!(&app.dialog, Some(Dialog::Item(i)) if i.sending && i.item.id == 236));
    app.dialog = None;
    // In the anything menu.
    app.open_any();
    press(app, &text("loyalty"));
    press(app, &[KeyCode::Enter]);
    assert!(app.items.on && app.items.selected == Some(226));
    // One board at a time, with the first of what's left picked.
    press(app, &[KeyCode::Char('B')]);
    press(app, &text("lat"));
    press(app, &[KeyCode::Enter]);
    assert_eq!((app.items.showing().as_str(), app.items.selected), ("Later", Some(187)));
    app.show_item(214);
    assert_eq!((app.items.showing().as_str(), app.items.selected), ("All", Some(214)));
    // Merged, but still open there.
    app.work.get_mut("214").unwrap().merged = true;
    press(app, &[KeyCode::Char('i')]);
    assert!(app.on_ticket() && !app.items.on);
    press(app, &[KeyCode::Char('t')]);
    let Some(Dialog::Item(i)) = &app.dialog else { panic!() };
    assert!(matches!(i.edit, Edit::Status { at: 3, .. }) && i.item.id == 214);
}

#[test]
fn tickets_fit_any_window() {
    let mut d = demo("ticket-sizes");
    let app = &mut d.app;
    with_items(app);
    app.show_item(219);
    for (w, h) in [(60, 14), (90, 24), (200, 60)] {
        for k in ['s', 't', 'a', 'b', 'c', 'B', '/', '?'] {
            press(app, &[KeyCode::Char(k)]);
            if k == '?' {
                app.command(KeyEvent::new(KeyCode::Char('?'), KeyModifiers::NONE));
            }
            let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
            t.draw(|f| ui::draw(app, f, true)).unwrap();
            press(app, &[KeyCode::Esc]);
        }
    }
    // And the pages for tickets and new sessions, which show more with these about.
    app.command(KeyEvent::new(KeyCode::Char('n'), KeyModifiers::NONE));
    press(app, &[KeyCode::Down, KeyCode::Char('s')]);
    let mut t = Terminal::new(TestBackend::new(60, 14)).unwrap();
    t.draw(|f| ui::draw(app, f, true)).unwrap();
}

/// Gives the selected chat a terminal that runs a script, and waits for it to say something.
fn with_shell(d: &mut Demo, script: &str, until: &str) {
    let mut t = Terminal::new(TestBackend::new(SIZE.width, SIZE.height)).unwrap();
    t.draw(|f| ui::draw(&mut d.app, f, true)).unwrap();
    let (pane, dir) = (d.app.areas.main, d.app.worktree());
    let tx = d.app.sender();
    let term = Term::start("sh", &["-c".to_string(), script.into()], &dir, (pane.height, pane.width), move |ended| {
        if ended {
            let _ = tx.send(Msg::ShellEnded(0));
        }
    })
    .unwrap();
    let began = Instant::now();
    while !term.contents().contains(until) {
        assert!(began.elapsed() < Duration::from_secs(10), "the demo terminal never said {until}");
        std::thread::sleep(Duration::from_millis(20));
    }
    let id = d.app.selected.clone().unwrap();
    d.app.shells.insert(id, Shell::new(term, dir));
    d.app.command(KeyEvent::new(KeyCode::Char('`'), KeyModifiers::NONE));
}

const SHELL: &str = "\x1b[38;2;143;209;158m➜\x1b[0m  \x1b[38;2;127;209;193m214-gift-cards\x1b[0m \x1b[38;2;138;184;255mgit:(\x1b[38;2;255;157;148mfeature/214-giftCards\x1b[38;2;138;184;255m)\x1b[0m dotnet watch --project src/Web
\x1b[38;2;127;209;193mdotnet watch\x1b[0m Hot reload enabled.
\x1b[38;2;143;209;158minfo\x1b[0m: Now listening on: \x1b[38;2;138;184;255mhttp://localhost:5080\x1b[0m
\x1b[38;2;143;209;158minfo\x1b[0m: Application started. Press Ctrl+C to shut down.
\x1b[38;2;127;209;193mdotnet watch\x1b[0m File updated: src/Orders/CheckoutService.cs
\x1b[38;2;127;209;193mdotnet watch\x1b[0m Hot reload succeeded.
\x1b[38;2;143;209;158minfo\x1b[0m: POST /checkout \x1b[38;2;143;209;158m200\x1b[0m in 84 ms
\x1b[38;2;143;209;158minfo\x1b[0m: GET  /orders/1042 \x1b[38;2;143;209;158m200\x1b[0m in 12 ms
\x1b[38;2;255;157;148mfail\x1b[0m: Unhandled exception while handling POST /refunds/1042
      System.InvalidOperationException: Gift card GC-114 is closed
         at Paperback.Refunds.RefundService.RefundAsync(Order order)
         in src/Refunds/RefundService.cs:3
\x1b[38;2;143;209;158minfo\x1b[0m: POST /refunds/1042 \x1b[38;2;255;157;148m500\x1b[0m in 18 ms
";

fn mouse(app: &mut App, kind: MouseEventKind, x: u16, y: u16) {
    let main = app.areas.main;
    app.handle(Msg::Input(Event::Mouse(MouseEvent { kind, column: main.x + x, row: main.y + y, modifiers: KeyModifiers::NONE })));
}

#[test]
fn screenshots_terminal() {
    let mut d = demo("terminal");
    write(&d.dir, "shell", &SHELL.replace('\n', "\r\n"));
    let script = format!("cat '{}'; sleep 30", d.dir.join("shell").display());
    with_shell(&mut d, &script, "in 18 ms");
    d.app.shells.values_mut().for_each(|s| s.running = Some("dotnet watch".into()));
    let mut t = Terminal::new(TestBackend::new(SIZE.width, SIZE.height)).unwrap();
    t.draw(|f| ui::draw(&mut d.app, f, true)).unwrap();
    // The lines about what went wrong.
    mouse(&mut d.app, MouseEventKind::Down(MouseButton::Left), 4, 8);
    mouse(&mut d.app, MouseEventKind::Drag(MouseButton::Left), 4, 11);
    mouse(&mut d.app, MouseEventKind::Up(MouseButton::Left), 4, 11);
    let picked = d.app.shell().unwrap().picked.as_ref().unwrap();
    assert!(picked.text.starts_with("fail: Unhandled") && picked.text.ends_with("RefundService.cs:3") && picked.lines() == 4);
    check("terminal", &mut d.app);
}

#[test]
fn each_chat_has_its_own_terminal() {
    let mut d = demo("terminals");
    with_shell(&mut d, "echo in src/Orders/GiftCard.cs:3; cat", "GiftCard");
    let screen = |a: &mut App| {
        let mut t = Terminal::new(TestBackend::new(SIZE.width, SIZE.height)).unwrap();
        t.draw(|f| ui::draw(a, f, true)).unwrap();
        t.backend().buffer().content.iter().map(|c| c.symbol()).collect::<String>()
    };
    assert!(d.app.on_shell() && screen(&mut d.app).contains("Typing goes to the terminal"));
    // Keys that mean something elsewhere are only typed here.
    press(&mut d.app, &[KeyCode::Char('q'), KeyCode::Char('d'), KeyCode::Enter]);
    let began = Instant::now();
    while !d.app.shell().unwrap().term.contents().contains("qd\nqd") {
        assert!(began.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(20));
    }
    // A path opens, and Esc comes back here rather than to the chat.
    screen(&mut d.app);
    mouse(&mut d.app, MouseEventKind::Down(MouseButton::Left), 8, 0);
    mouse(&mut d.app, MouseEventKind::Up(MouseButton::Left), 8, 0);
    assert!(d.app.file.as_ref().is_some_and(|f| f.path.ends_with("GiftCard.cs")));
    press(&mut d.app, &[KeyCode::Esc, KeyCode::Esc]);
    assert!(d.app.on_shell());
    // Another session shows its chat, and has no terminal yet. This one is still there afterwards.
    d.app.select("d".into(), false);
    assert!(!d.app.on_shell() && d.app.shell().is_none());
    d.app.select("a".into(), false);
    assert!(!d.app.on_shell() && d.app.shell().is_some());
    // What's running is marked, and quitting says so.
    d.app.shells.values_mut().for_each(|s| s.running = Some("dotnet watch".into()));
    assert!(screen(&mut d.app).contains("Terminal $"));
    d.app.command(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE));
    assert!(!d.app.quit && screen(&mut d.app).contains("dotnet watch  214-gift-cards"));
    press(&mut d.app, &[KeyCode::Char('n')]);
    // Once it ends, you're back at the chat.
    d.app.command(KeyEvent::new(KeyCode::Char('`'), KeyModifiers::NONE));
    let pid = d.app.shell().unwrap().term.pid.unwrap();
    d.app.handle(Msg::ShellEnded(pid));
    assert!(!d.app.on_shell() && d.app.shells.is_empty() && !screen(&mut d.app).contains("Typing goes"));
}

/// The bookshop's AWS, with one shop's reports down and another on an older version.
fn with_aws(d: &mut Demo) {
    use crate::aws::{Account, Closer, Happening, Profile, Runs};
    use crate::envs::{Kind as Sort, State, tests};
    let app = &mut d.app;
    let now = crate::app::now();
    let mut s = settings::Settings::load(Some(d.dir.join("config/settings.toml")), &app.root, None);
    let c = tests::config();
    s.set_aws(&c.parts, &c.groups).unwrap();
    for (key, name) in [("mill-lane", "Mill Lane Books"), ("fern-quill", "Fern & Quill"), ("harbour", "Harbour Books"), ("quay", "Quay Books"), ("reading-room", "The Reading Room")] {
        s.set_own(crate::envs::Own { key: key.into(), name: Some(name.into()), ..Default::default() }).unwrap();
    }
    s.set_profile("shop-readonly").unwrap();
    s.set(Id::Region, Some("eu-west-2"), true).unwrap();
    settings::put_in_use(s);
    let profile = |name: &str, role: &str| Profile { name: name.into(), role: role.into(), region: "eu-west-2".into(), account: "111122223333".into(), sso: true };
    app.aws.profiles = vec![profile("shop-admin", "AdministratorAccess"), profile("shop-readonly", "ReadOnlyAccess")];
    let mut things = tests::shops();
    let (old, new) = ("a41f09c2d3e4f5a6b7c8d9e0f1a2b3c4d5e6f708", "0f1a2b3c4d5e6f708a41f09c2d3e4f5a6b7c8d9e");
    let mut runs = std::collections::HashMap::new();
    for t in &mut things {
        match t.kind {
            Sort::Beanstalk => {
                let fresh = t.name.contains("test") || t.name.contains("demo");
                t.label = if fresh { format!("4.13.0-{new}-1") } else if t.name.contains("harbour") { format!("4.11.2-{old}-1") } else { format!("4.12.0-{old}-1") };
                (t.said, t.changed) = ("healthy".into(), now - if fresh { 7230 } else { 5 * 86400 + 30 });
                if t.name == "shop-mill-lane-reports" {
                    (t.state, t.said) = (State::Bad, "severe".into());
                }
            }
            Sort::Database => (t.said, t.label) = ("available".into(), "postgres 16.4".into()),
            _ => drop(runs.insert(t.name.clone(), Runs { ran: 1, failed: 0 })),
        }
    }
    let account = Account { profile: "shop-readonly".into(), region: "eu-west-2".into() };
    app.handle(Msg::Aws(AwsNews::Things(account.clone(), things, vec![])));
    app.handle(Msg::Aws(AwsNews::Runs(account, Ok(runs))));
    let say = |name: &str, said: &str, causes: &[&str]| (format!("shop-mill-lane{name}"), Closer { said: said.into(), causes: causes.iter().map(|c| c.to_string()).collect() });
    let closer = [
        say("-web", "2 instances, answering in 84 ms, 412 requests a minute", &[]),
        say("-reports", "its only instance isn't healthy", &["94% of memory is in use.", "4 consecutive health checks failed."]),
        say("", "18% busy, 61 connections", &[]),
        say("-totals", "ran 11h ago, took 48s", &[]),
        say("-reminders", "ran 4h ago, took 2s", &[]),
    ];
    let lately = |ago: i64, thing: &str, text: &str, bad| Happening { when: now - ago - 5, thing: format!("shop-mill-lane-{thing}"), text: text.into(), bad };
    let lately = vec![
        lately(720, "reports", "Environment health has transitioned from Ok to Severe. ELB health is failing or not available for all instances.", true),
        lately(1500, "reports", "Environment health has transitioned from Ok to Warning. 88% of memory is in use.", true),
        lately(5 * 86400, "web", "Environment update completed successfully.", false),
        lately(5 * 86400 + 60, "reports", "Environment update completed successfully.", false),
        lately(5 * 86400 + 120, "web", "New application version was deployed to running EC2 instances.", false),
    ];
    app.handle(Msg::Aws(AwsNews::Closer("mill-lane".into(), Box::new(Look { closer: closer.into_iter().collect(), lately, problem: None }))));
}

fn open_aws(app: &mut App) {
    app.command(KeyEvent::new(KeyCode::Char('A'), KeyModifiers::NONE));
}

/// What a search of the reports' logs finds.
fn log_lines() -> crate::aws::Search {
    use crate::aws::{Entry, Level};
    let at = |time: &str| crate::sessions::parse_time(&format!("2026-12-23T{time}")).unwrap() * 1000;
    let e = |time: &str, level, text: &str, more: &[&str]| Entry { when: at(time), level, text: text.into(), more: more.iter().map(|m| m.to_string()).collect() };
    let stack = ["System.OutOfMemoryException: Insufficient memory to continue.", "   at Paperback.Orders.CheckoutService.Total(Order o) in /build/s/src/Orders/CheckoutService.cs:line 9", "   at Paperback.Reports.ReportJob.RunAsync()", "from Paperback.Reports.ReportJob[0]"];
    let entries = vec![
        e("11:46:02", Level::Info, "Building report 7730, 1,204 rows", &[]),
        e("11:48:31", Level::Warn, "Memory is at 88% of what this instance has", &[]),
        e("11:49:10", Level::Error, "Health check timed out after 5 s", &[]),
        e("11:51:57", Level::Info, "Building report 7731, 48,210 rows", &[]),
        e("11:52:04", Level::Error, "Couldn't build report 7731 for sam@shop.example", &stack),
    ];
    crate::aws::Search { entries, bytes: 34_000_000 }
}

/// Answers whichever search was asked for last.
fn find_logs(app: &mut App, found: Result<crate::aws::Search, String>) {
    let id = app.aws.logs.as_ref().unwrap().number();
    app.handle(Msg::Aws(AwsNews::Logs(id, found.map(|s| (vec!["/aws/elasticbeanstalk/shop-mill-lane-reports/var/log/web.stdout.log".into()], s)))));
}

#[test]
fn screenshots_aws() {
    let mut d = demo("aws");
    with_aws(&mut d);
    open_aws(&mut d.app);
    press(&mut d.app, &[KeyCode::Enter]);
    check("aws", &mut d.app);
}

#[test]
fn screenshots_aws_logs() {
    let mut d = demo("aws-logs");
    with_aws(&mut d);
    open_aws(&mut d.app);
    press(&mut d.app, &[KeyCode::Char('L'), KeyCode::Char('E')]);
    find_logs(&mut d.app, Ok(log_lines()));
    press(&mut d.app, &[KeyCode::Enter]);
    check("aws-logs", &mut d.app);
}

#[test]
fn screenshots_aws_settings() {
    let mut d = demo("aws-settings");
    with_aws(&mut d);
    d.app.settings_preview = true;
    d.app.show_settings(Some(SettingRow::AwsPart(1)));
    check("aws-settings", &mut d.app);
}

#[test]
fn screenshots_aws_suggest() {
    let mut d = demo("aws-suggest");
    with_aws(&mut d);
    // As if it hadn't been set up.
    std::fs::remove_file(d.app.root.join(".coded.toml")).unwrap();
    let mut s = settings::Settings::load(Some(d.dir.join("config/settings.toml")), &d.app.root, None);
    s.set(Id::Region, Some("eu-west-2"), true).unwrap();
    settings::put_in_use(s);
    open_aws(&mut d.app);
    assert_eq!(d.app.settings.as_ref().unwrap().at, SettingRow::Suggest);
    press(&mut d.app, &[KeyCode::Enter]);
    let account = crate::aws::Account { profile: "shop-readonly".into(), region: "eu-west-2".into() };
    d.app.handle(Msg::Aws(AwsNews::Things(account, crate::envs::tests::shops(), vec![])));
    check("aws-suggest", &mut d.app);
    // Nothing is saved until you've said whether they're customers.
    press(&mut d.app, &[KeyCode::Enter]);
    assert!(settings::get().aws().parts.is_empty() && d.app.dialog.is_some());
    press(&mut d.app, &[KeyCode::Down, KeyCode::Char(' '), KeyCode::Char('y'), KeyCode::Enter]);
    let s = settings::get();
    assert_eq!((s.aws().parts.len(), s.aws().groups.last().map(|g| (g.name.as_str(), g.live))), (4, Some(("Customers", true))));
}

#[test]
fn aws_shows_whats_wrong_first_and_keeps_customers_errors_back() {
    let mut d = demo("aws-keys");
    // Not set up, so there's no tab.
    assert!(!d.app.aws_here());
    with_aws(&mut d);
    let app = &mut d.app;
    open_aws(app);
    let rows = app.aws.rows();
    let heading = |name: &str, live| AwsRow::Heading { name: name.into(), live };
    assert_eq!(rows[..5], [heading("Need a look", false), AwsRow::Env("mill-lane".into()), AwsRow::Env("harbour".into()), heading("Test", false), AwsRow::Env("test1".into())]);
    // Straight to the part that's broken.
    assert_eq!((app.aws.selected.as_deref(), app.aws.part), (Some("mill-lane"), 1));
    press(app, &[KeyCode::Char('/'), KeyCode::Char('4'), KeyCode::Char('.'), KeyCode::Char('1'), KeyCode::Char('3'), KeyCode::Enter]);
    assert_eq!((app.aws.rows().len(), app.aws.selected.as_deref()), (5, Some("test1")));
    press(app, &[KeyCode::Esc, KeyCode::Char('F'), KeyCode::Char('F')]);
    assert_eq!((app.aws.showing().as_str(), app.aws.selected.as_deref()), ("Demo", Some("demo1")));
    press(app, &[KeyCode::Char('F'), KeyCode::Char('F')]);
    // A live customer's error stays here unless you've allowed it.
    app.select_env("mill-lane".into());
    press(app, &[KeyCode::Char('L')]);
    find_logs(app, Ok(log_lines()));
    assert_eq!(app.aws.logs.as_ref().unwrap().at, 4, "on the newest error");
    press(app, &[KeyCode::Char('c')]);
    assert!(app.dialog.is_none() && app.toast.as_ref().unwrap().0.contains("live customer"));
    let mut s = (*settings::get()).clone();
    s.set(Id::LiveErrors, Some("on"), false).unwrap();
    settings::put_in_use(s);
    press(app, &[KeyCode::Char('c')]);
    let Some(Dialog::Give(g)) = &app.dialog else { panic!() };
    assert!(g.live && g.hidden == 1 && g.text.contains("for <email 1>") && !g.text.contains("sam@"));
    assert!(g.text.contains("From: a live customer, Reports") && !g.text.contains("Mill Lane"), "nor does it say who they are");
    assert!(g.text.contains("4.12.0, built from a41f09c2"));
    // It asks before a search that reads everyone's logs.
    press(app, &[KeyCode::Esc, KeyCode::Char('e')]);
    let l = app.aws.logs.as_ref().unwrap();
    assert!(matches!(l.everywhere, Some(Everywhere::Ask)) && l.words == "Couldn't build report");
    press(app, &[KeyCode::Char('y')]);
    let count = |env: &str, times| crate::aws::Count { group: format!("/aws/elasticbeanstalk/shop-{env}-reports/var/log/web.stdout.log"), whose: String::new(), times, first: 0, last: 0 };
    let id = app.aws.logs.as_ref().unwrap().number();
    app.handle(Msg::Aws(AwsNews::Count(id, Ok((vec![count("bridge", 6), count("mill-lane", 41)], 1)))));
    let Some(Everywhere::Found(all, _)) = &app.aws.logs.as_ref().unwrap().everywhere else { panic!() };
    assert_eq!(all.iter().map(|a| a.0.as_str()).collect::<Vec<_>>(), ["mill-lane", "bridge"]);
    press(app, &[KeyCode::Down, KeyCode::Enter]);
    assert_eq!((app.aws.selected.as_deref(), app.aws.logs.as_ref().unwrap().query.as_str()), (Some("bridge"), "Couldn't build report"));
    // An answer to a search you've moved on from is ignored.
    app.handle(Msg::Aws(AwsNews::Logs(1, Err("late".into()))));
    assert!(app.aws.logs.as_ref().unwrap().found.is_none());
    find_logs(app, Ok(log_lines()));
    press(app, &[KeyCode::Char('o')]);
    assert!(!app.aws.on && app.file.as_ref().unwrap().path.ends_with("src/Orders/CheckoutService.cs"));
    // Signed out, it keeps what it had and offers to sign in.
    let account = crate::aws::Account { profile: "shop-readonly".into(), region: "eu-west-2".into() };
    app.handle(Msg::Aws(AwsNews::Things(account.clone(), vec![], vec!["Error loading SSO Token: Token for shop does not exist".into()])));
    assert!(app.aws.signed_out && app.aws.things.is_some());
    // What an account you've left says doesn't count.
    let other = crate::aws::Account { profile: "shop-admin".into(), ..account };
    app.handle(Msg::Aws(AwsNews::Things(other, vec![], vec![])));
    assert!(app.aws.signed_out);
}

#[test]
fn environments_that_dont_fit_are_put_right_in_settings() {
    let mut d = demo("aws-odd");
    with_aws(&mut d);
    let app = &mut d.app;
    let i = app.env_keys().iter().position(|k| k == "test1").unwrap();
    app.show_settings(Some(SettingRow::AwsEnv(i)));
    press(app, &[KeyCode::Enter, KeyCode::Down, KeyCode::Down, KeyCode::Down]);
    assert_eq!(app.settings.as_ref().unwrap().at, SettingRow::AwsEnvBit(i, Bit::Has(1)));
    // The only one that's spare, then one that's typed wrong.
    press(app, &[KeyCode::Right, KeyCode::Down, KeyCode::Enter, KeyCode::Char('x'), KeyCode::Enter]);
    assert!(app.settings.as_ref().unwrap().problem.as_ref().unwrap().contains("no Database called x"));
    press(app, &[KeyCode::Backspace]);
    app.handle(Msg::Input(Event::Paste("shop-shared-test".into())));
    press(app, &[KeyCode::Enter]);
    let p = app.settings.as_ref().unwrap();
    assert!(p.problem.is_none() && p.typing.is_none());
    assert!(!app.aws.env("test1").unwrap().missing());
    // The second shares it. It's offered, though it's taken.
    let j = app.env_keys().iter().position(|k| k == "test2").unwrap();
    app.show_settings(Some(SettingRow::AwsEnv(j)));
    press(app, &[KeyCode::Enter, KeyCode::Down, KeyCode::Down, KeyCode::Down, KeyCode::Down, KeyCode::Right]);
    press(app, &[KeyCode::Right]);
    let had = |a: &App| a.aws.env("test2").unwrap().parts[2].clone();
    assert_eq!(had(app), app.aws.env("test1").unwrap().parts[2]);
    press(app, &[KeyCode::Char('r')]);
    assert_eq!(had(app), crate::envs::Slot::Missing);
    // A new part starts with a guess, and x takes it away.
    app.show_settings(Some(SettingRow::AddPart));
    press(app, &[KeyCode::Enter, KeyCode::Char('A'), KeyCode::Char('p'), KeyCode::Char('i'), KeyCode::Enter]);
    assert_eq!(settings::get().aws().parts.last().map(|p| (p.name.clone(), p.names.clone())), Some(("Api".into(), "shop-{env}-api".into())));
    press(app, &[KeyCode::Char('x')]);
    assert_eq!(settings::get().aws().parts.len(), 5);
}

#[test]
fn a_merged_ticket_says_where_its_live() {
    let mut d = demo("aws-live");
    with_aws(&mut d);
    let app = &mut d.app;
    app.work.get_mut("214").unwrap().merged = true;
    let have = app.aws.sorted.envs.iter().filter_map(|e| app.aws.label(e)).map(|l| (l.to_string(), l.starts_with("4.13"))).collect();
    app.handle(Msg::Aws(AwsNews::Live("214".into(), have)));
    app.command(KeyEvent::new(KeyCode::Char('i'), KeyModifiers::NONE));
    let mut t = Terminal::new(TestBackend::new(SIZE.width, SIZE.height)).unwrap();
    t.draw(|f| ui::draw(app, f, true)).unwrap();
    let text: String = t.backend().buffer().content.iter().map(|c| c.symbol()).collect();
    for said in ["in 3 of 15 environments", "Customers     0 of 12"] {
        assert!(text.contains(said), "{said}");
    }
}

#[test]
fn aws_fits_any_window() {
    let mut d = demo("aws-sizes");
    with_aws(&mut d);
    let app = &mut d.app;
    let mut s = (*settings::get()).clone();
    s.set(Id::LiveErrors, Some("on"), false).unwrap();
    settings::put_in_use(s);
    for (w, h) in [(60, 14), (90, 24), (124, 30), (200, 60)] {
        let draw = |app: &mut App| {
            let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
            t.draw(|f| ui::draw(app, f, true)).unwrap();
        };
        app.aws.on = false;
        open_aws(app);
        for k in [KeyCode::Enter, KeyCode::Down, KeyCode::Char('L')] {
            draw(app);
            press(app, &[k]);
        }
        find_logs(app, Err("no".into()));
        draw(app);
        find_logs(app, Ok(log_lines()));
        for k in [KeyCode::Enter, KeyCode::Char('c'), KeyCode::Esc, KeyCode::Char('e'), KeyCode::Char('y')] {
            press(app, &[k]);
            draw(app);
        }
        press(app, &[KeyCode::Esc, KeyCode::Esc, KeyCode::Esc]);
        app.command(KeyEvent::new(KeyCode::Char('?'), KeyModifiers::NONE));
        draw(app);
        press(app, &[KeyCode::Esc, KeyCode::Char('P')]);
        draw(app);
        press(app, &[KeyCode::Esc]);
        app.dialog = Some(Dialog::Profiles(0));
        draw(app);
        app.dialog = None;
        // Every AWS setting, with everything opened as it's passed.
        for preview in [false, true] {
            app.settings_preview = preview;
            app.show_settings(Some(SettingRow::Profile));
            for _ in 0..60 {
                press(app, &[KeyCode::Down]);
                let row = app.settings.as_ref().unwrap().at;
                if matches!(row, SettingRow::AwsPart(_) | SettingRow::AwsGroup(_) | SettingRow::AwsEnv(_)) {
                    press(app, &[KeyCode::Enter]);
                }
                draw(app);
                assert!(app.settings.as_ref().unwrap().drawn.iter().any(|(_, r)| *r == row), "{row:?} isn't on screen at {w}x{h}");
            }
            press(app, &[KeyCode::Esc]);
        }
    }
}

#[test]
fn five_tabs_still_say_whos_asking() {
    let mut d = demo("aws-tabs");
    with_aws(&mut d);
    let app = &mut d.app;
    app.prs.remote = Some(Remote { org: "https://dev.azure.com/acme".into(), project: "Paperback".into(), repo: "Paperback".into() });
    let mut t = Terminal::new(TestBackend::new(SIZE.width, SIZE.height)).unwrap();
    t.draw(|f| ui::draw(app, f, true)).unwrap();
    let row: String = (0..44).map(|x| t.backend().buffer()[(x, 2)].symbol().to_string()).collect();
    assert!(row.contains("Pipelines") && row.contains("AWS") && row.contains('?'), "{row}");
}

#[test]
fn a_log_that_customers_share_is_kept_from_claude_until_its_lines_are_told_apart() {
    let mut d = demo("aws-shared");
    with_aws(&mut d);
    let app = &mut d.app;
    let set_web = |app: &mut App, only: &str| {
        let mut s = (*settings::get()).clone();
        let web = crate::envs::Part { logs: "shop".into(), only: only.into(), ..s.aws().parts[0].clone() };
        s.set_part(Some(0), Some(web)).unwrap();
        settings::put_in_use(s);
        app.select_env("test1".into());
        open_aws(app);
        press(app, &[KeyCode::Char('L')]);
        find_logs(app, Ok(log_lines()));
    };
    // Test 1 isn't live, but its log has everyone's lines in it.
    set_web(app, "");
    let e = app.aws.env("test1").unwrap().clone();
    assert_eq!(app.mixed_with(&e, 0).len(), 14);
    press(app, &[KeyCode::Char('c')]);
    assert!(app.dialog.is_none() && app.toast.as_ref().unwrap().0.contains("live customer"));
    press(app, &[KeyCode::Char('e')]);
    assert!(app.aws.logs.as_ref().unwrap().everywhere.is_none());
    app.aws.on = false;
    set_web(app, "Account={tenant}");
    assert!(app.mixed_with(&e, 0).is_empty());
    press(app, &[KeyCode::Char('c')]);
    assert!(matches!(&app.dialog, Some(Dialog::Give(g)) if !g.live && g.text.contains("From: Test 1, Web")));
}
