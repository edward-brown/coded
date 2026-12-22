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
| `n` | new session |
| `c` | back to the chat |
| `e` | the Files tab (arrows, Enter) |
| `d` | the Changes tab |
| `/` | find a file |
| `f` | find text in every file |
| `b` | hide or show the left side |
| `s` | search all sessions |
| `w` | show a different worktree's files |
| `t` | tidy up worktrees |
| `a` | show or hide archived sessions |
| `p` | switch a Markdown file between preview and source |
| `m` | hand the mouse back to the terminal, to select text |
| `?` | list all the keys |
| `q` | quit |

Ctrl-G twice sends one Ctrl-G to Claude. Drag the dividers to resize the panes. coded remembers the
sizes.

Options after `--` go to every `claude` that coded starts: `coded -- --model opus`.

### Starting a session

![The new session form, with a skill, a ticket and where to start](docs/screenshots/new-session.svg)

Pick a skill, type the ticket number and press Enter. Claude starts with that skill straight away.

- If the ticket already has a worktree, the session starts there. Otherwise it gets a new one. **Where**
  changes that.
- The description names the session and its worktree. It's filled in for you if the ticket has a
  folder in `docs/work`.

### Alerts

You get a desktop notification when a session finishes or needs an answer, unless you're looking at
it. `coded --no-alerts` turns them off.

### Viewing files

Files open with syntax colours and refresh as Claude edits them. Arrows, Page Up/Down, `g` and `G`
scroll, and Esc goes back to the chat. A green bar marks lines that are new or changed.

![A C# file with a green bar beside the lines the session changed](docs/screenshots/code.svg)

Press `d`, or click **Changes** at the top, to see what was removed and added in place. Files keep
opening that way until you switch back.

![The same file with removed lines in red and added lines in green](docs/screenshots/changes.svg)

In an open file:

| Key | Does |
| --- | --- |
| `d` | show its changes in place, or not |
| `n`, `N` | next and previous change, or match if you're searching |
| `]`, `[` | next and previous changed file |
| `f` | find text |
| drag, or `v` and arrows | select lines |
| Enter | comment on the selected lines |
| Backspace | back to the file you came from |

Click a path such as `CheckoutService.cs:12` to open it at that line, in a file or in the chat. Part of
a path is enough. Links in a Markdown preview work too.

### Reviewing changes

The **Changes** tab on the left lists every changed file, and the main pane shows them all in one
scroll. It updates as Claude works.

![Every changed file in one scroll, one marked as seen and one with a comment](docs/screenshots/review.svg)

| Key | Does |
| --- | --- |
| `n`, `N` | next and previous change |
| `]`, `[` | next and previous file |
| Space | mark the file as seen, and go to the next one |
| Left, Right | fold and unfold a file |
| Enter | comment on the line, or on lines you've dragged over or picked with `v` |
| `x` | delete the comment under the cursor |
| `S` | put all your comments in the chat, ready to send |
| `o` | open the file at this line |
| `u` | switch between everything on the branch and what isn't committed |

A seen file stays folded until its changes are different. Comments stay beside the code until you press
`S`, but they're lost if you quit first.

### Commenting on a file

Select some lines, press Enter and type a note. It goes into the session's prompt with the file, line
numbers and first line, but isn't sent. Add as many as you like, then press Enter in the chat to send
them together.

![Two selected lines of code, and a comment about them](docs/screenshots/comment.svg)

### Markdown

Markdown opens as a preview. Press `p` for the source.

![A plan in Markdown, with its task list, tables and code block laid out](docs/screenshots/markdown.svg)

### Tidying worktrees

Ctrl-G `t` lists your worktrees and whether each one is merged, including pull requests that were
squashed. Pick some and press Enter to remove them.

- Branches are never deleted.
- A worktree is kept if it has uncommitted files, a session open in it, a lock, or commits that aren't
  on any branch.
- Removing one also deletes files git ignores, such as build output and `.env`.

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

- coded reads your repository with git queries. The only change it makes itself is removing worktrees
  you pick. Everything else comes from `claude`.
- `claude agents --json` says which sessions are running and what they're doing.
- Names and worktrees come from Claude Code's session files in `~/.claude/projects`. Their format
  isn't documented and can change, so if names or worktrees go wrong after a Claude Code update,
  look at `src/sessions.rs` first.
- A session's worktree is the folder it's in now. If that's the main folder, it's the last worktree
  the session edited or ran a command in.
- A session already open in another terminal isn't opened again, because two copies would write to
  the same session file.
- Claude Code locks the worktrees it makes and leaves the lock when a session ends. coded only
  ignores such a lock once that session's process has gone.
- Pane sizes, and which changes you've seen, are kept in `~/.local/state/coded`.
- Quitting coded ends the sessions it opened. They can be resumed next time.

## Working on it

[CHANGELOG.md](CHANGELOG.md) lists what changed in each version.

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
| `src/diff.rs` | comparing files |
| `src/review.rs` | the list of changes, what you've seen and comments |
| `src/repo.rs` | git queries |
| `src/paths.rs` | finding paths in text, and the files they mean |
| `src/tidy.rs` | checking and removing worktrees |
| `src/alerts.rs` | notifications |
| `src/screenshots.rs` | the screenshots in this file |

`cargo test` runs the tests. It also redraws the screenshots, on a made-up project, and fails if the
saved ones no longer match the app. To update them:

    UPDATE_SCREENSHOTS=1 cargo test screenshots

coded isn't made by or affiliated with Anthropic.
