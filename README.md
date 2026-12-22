# coded

Your Claude Code sessions, their worktree files and a file viewer in one terminal window.

![A list of sessions coloured by type, the selected session's files, and its chat](docs/screenshots/chat.svg)

If you run several Claude Code sessions in git worktrees, your editor is usually looking at the wrong
one. In coded, picking a session also switches the file explorer to the worktree it's working in. The
main pane shows either the session's chat, which is the real `claude`, or the file you opened.

## Install

You need [Rust](https://rustup.rs) 1.88 or later, git, and
[Claude Code](https://code.claude.com/docs) on your path. It's made for macOS and also runs on Linux.

    git clone https://github.com/edward-brown/coded.git
    cd coded
    ./install.sh

This builds coded and puts it on your path, adding `~/.cargo/bin` to `~/.zshrc` if it has to. Run it
again after pulling or changing the code.

## Use

    cd path/to/your/repo
    coded

Click a session, folder or file, or press Ctrl-G and then:

| Key | Does |
| --- | --- |
| `1`-`9` | switch to that session |
| `c` | back to the chat |
| `e` | move to the file explorer (arrows, Enter) |
| `/` | find a file |
| `n` | new session in its own new worktree. Tab switches to the main folder |
| `s` | search all sessions |
| `w` | show a different worktree's files |
| `a` | show or hide archived sessions |
| `p` | switch a Markdown file between preview and source |
| `m` | hand the mouse back to the terminal, to select text |
| `q` | quit |

Ctrl-G twice sends one Ctrl-G to Claude.

Options after `--` go to every `claude` that coded starts: `coded -- --model opus`.

### Viewing files

Files open with syntax colours and refresh as Claude edits them. Arrows, Page Up/Down, `g` and `G`
scroll, and Esc goes back to the chat. A green bar marks lines that are new or changed.

![A C# file with a green bar beside the lines the session changed](docs/screenshots/code.svg)

Markdown opens as a preview. Press `p` for the source.

![A plan in Markdown, with its task list, tables and code block laid out](docs/screenshots/markdown.svg)

## What the marks mean

- `◆` your turn, `●` working, `○` not running.
- `new` and `edited` files, and the green bars, compare the worktree with the commit where it
  branched from the main branch. Uncommitted work is included.

## Session names

A session that ran one of these skills is shown as "[ticket] - [short description] - [type]":

| Skill | Type | Colour |
| --- | --- | --- |
| `/cs-research` | Research | purple |
| `/cs-plan` | Plan | cyan |
| `/cs-implement` | Implement | pink |

- If a session ran more than one, the last one you typed counts.
- The ticket is the number you typed after the skill, or else the one in the branch or worktree name.
- The description comes from the ticket's folder in `docs/work`, such as
  `docs/work/214-gift-cards`, or else the session's own name.
- Other sessions keep their own names, in white.
- Only coded shows these names. The sessions themselves aren't renamed.

These are my own skills. To use yours, change the names in `src/naming.rs` and the colours in
`src/ui.rs`.

Archived sessions are hidden, whether they were archived in Claude Code or in JetBrains Air.

## How it works

- coded only reads your repository with git queries. Changes to it come from `claude`.
- `claude agents --json` says which sessions are running and what they're doing.
- Names and worktrees come from Claude Code's session files in `~/.claude/projects`. Their format
  isn't documented and can change, so if names or worktrees go wrong after a Claude Code update,
  look at `src/sessions.rs` first.
- A session's worktree is the folder it's in now. If that's the main folder, it's the last worktree
  the session edited or ran a command in.
- A session already open in another terminal isn't opened again, because two copies would write to
  the same session file.
- Quitting coded ends the sessions it opened. They can be resumed next time.

## Working on it

| File | Holds |
| --- | --- |
| `src/app.rs` | state, keys, mouse, background updates |
| `src/ui.rs` | drawing |
| `src/sessions.rs` | finding sessions |
| `src/naming.rs` | names and types from skills |
| `src/term.rs` | running `claude` in the main pane |
| `src/files.rs` | file explorer |
| `src/viewer.rs` | file viewer |
| `src/markdown.rs` | Markdown preview |
| `src/repo.rs` | git queries |
| `src/screenshots.rs` | the screenshots in this file |

`cargo test` runs the tests. It also redraws the screenshots, on a made-up project, and fails if the
saved ones no longer match the app. To update them:

    UPDATE_SCREENSHOTS=1 cargo test screenshots

coded isn't made by or affiliated with Anthropic.
