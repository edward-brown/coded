mod alerts;
mod app;
mod diff;
mod files;
mod markdown;
mod naming;
mod paths;
mod pipes;
mod prs;
mod repo;
mod review;
#[cfg(test)]
mod screenshots;
mod sessions;
mod term;
mod tidy;
mod ui;
mod viewer;

use anyhow::{Result, bail};
use app::{App, Msg};
use ratatui::crossterm::event::{
    self, DisableBracketedPaste, DisableFocusChange, DisableMouseCapture, EnableBracketedPaste, EnableFocusChange, EnableMouseCapture, KeyboardEnhancementFlags,
    PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use ratatui::crossterm::{execute, terminal};
use std::io::stdout;
use std::path::PathBuf;
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

const HELP: &str = "\
coded: your Claude Code sessions, their worktree files and a file viewer in one window

Usage: coded [options] [folder] [-- claude options]

  folder            Any folder in a git repository. Defaults to the current one.
  -- claude options Passed to every claude that coded starts, e.g. -- --model opus

  --no-alerts       Don't show a notification when a session needs you
  -h, --help        Show this help
  -V, --version     Show the version

Inside, press Ctrl-G and then a key from the bar at the bottom.
Ctrl-G twice sends one Ctrl-G to Claude.";

fn main() -> Result<()> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let extra = args.iter().position(|a| a == "--").map(|i| {
        let e = args.split_off(i);
        e[1..].to_vec()
    });
    let (mut folder, mut alerts) = (None, true);
    for a in args {
        match a.as_str() {
            "-h" | "--help" => return Ok(println!("{HELP}")),
            "-V" | "--version" => return Ok(println!("coded {}", env!("CARGO_PKG_VERSION"))),
            "--no-alerts" => alerts = false,
            a if a.starts_with('-') => bail!("unknown option {a}. See coded --help."),
            _ => folder = Some(PathBuf::from(a)),
        }
    }
    let folder = folder.map_or_else(std::env::current_dir, Ok)?;
    let worktrees = match repo::worktrees(&folder) {
        Ok(w) if !w.is_empty() => w,
        Ok(_) => bail!("no worktrees found for {}", folder.display()),
        Err(e) => bail!("{} isn't in a git repository coded can read ({e})", folder.display()),
    };
    run(worktrees, extra.unwrap_or_default(), alerts)
}

fn restore() {
    let _ = execute!(stdout(), PopKeyboardEnhancementFlags, DisableBracketedPaste, DisableFocusChange, DisableMouseCapture);
    ratatui::restore();
}

fn run(worktrees: Vec<repo::Worktree>, extra: Vec<String>, alerts: bool) -> Result<()> {
    // A panic in a background thread mustn't scribble over the screen.
    let main_thread = std::thread::current().id();
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if std::thread::current().id() == main_thread {
            restore();
            hook(info);
        }
    }));
    let mut terminal = ratatui::try_init()?;
    if terminal::supports_keyboard_enhancement().unwrap_or(false) {
        execute!(stdout(), PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES))?;
    }
    execute!(stdout(), EnableBracketedPaste, EnableFocusChange, EnableMouseCapture)?;
    let result = main_loop(&mut terminal, worktrees, extra, alerts);
    restore();
    result
}

fn main_loop(
    terminal: &mut ratatui::DefaultTerminal,
    worktrees: Vec<repo::Worktree>,
    extra: Vec<String>,
    alerts: bool,
) -> Result<()> {
    const FRAME: Duration = Duration::from_millis(16);
    const TICK: Duration = Duration::from_secs(1);
    const SPIN: Duration = Duration::from_millis(100);
    let (mut app, rx) = App::new(worktrees, extra);
    app.alerts = alerts;
    app.load_layout();
    app.load_seen();
    app.load_looked();
    let tx = app.sender();
    std::thread::spawn(move || {
        while let Ok(e) = event::read() {
            if tx.send(Msg::Input(e)).is_err() {
                return;
            }
        }
    });
    let var = |k| std::env::var(k).unwrap_or_default();
    let true_colour = matches!(var("COLORTERM").as_str(), "truecolor" | "24bit") || var("TERMINAL_EMULATOR").contains("JetBrains");
    let mut mouse = true;
    let mut last_tick = Instant::now();
    let began = Instant::now();
    while !app.quit {
        app.frame = (began.elapsed().as_millis() / SPIN.as_millis()) as usize;
        terminal.draw(|f| ui::draw(&mut app, f, true_colour))?;
        let drawn = Instant::now();
        // Wait for something to happen, then gather everything that arrives within one frame.
        let mut wait = if app.animating() { SPIN } else { TICK };
        loop {
            match rx.recv_timeout(wait) {
                Ok(m) => app.handle(m),
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
            }
            wait = FRAME.saturating_sub(drawn.elapsed());
            if wait.is_zero() || app.quit {
                break;
            }
        }
        if last_tick.elapsed() >= TICK {
            last_tick = Instant::now();
            app.tick();
        }
        if app.mouse != mouse {
            mouse = app.mouse;
            if mouse {
                execute!(stdout(), EnableMouseCapture)?;
            } else {
                execute!(stdout(), DisableMouseCapture)?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn changelog_covers_this_version() {
        let newest = include_str!("../CHANGELOG.md").lines().find_map(|l| l.strip_prefix("## ")).unwrap_or("");
        let version = newest.split(' ').next();
        assert_eq!(version, Some(env!("CARGO_PKG_VERSION")), "Cargo.toml and the top of CHANGELOG.md must agree");
    }
}
