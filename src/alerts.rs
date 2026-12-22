//! Desktop notifications, and opening web addresses.
use std::process::{Command, Stdio};

/// Shows a notification. Does nothing if the system has no way to.
pub fn notify(title: &str, text: &str) {
    if cfg!(target_os = "macos") {
        // The words go in as arguments, so nothing in a session's name can run as script.
        let script = ["on run argv", "display notification (item 2 of argv) with title (item 1 of argv) sound name \"Glass\"", "end run"];
        let mut args: Vec<&str> = script.iter().flat_map(|l| ["-e", *l]).collect();
        args.extend([title, text]);
        run("osascript", &args);
    } else {
        run("notify-send", &["--app-name=coded", "--", title, text]);
    }
}

pub fn open_web(address: &str) {
    run(if cfg!(target_os = "macos") { "open" } else { "xdg-open" }, &[address]);
}

fn run(program: &str, args: &[&str]) {
    let child = Command::new(program).args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    if let Ok(mut c) = child {
        std::thread::spawn(move || c.wait());
    }
}
