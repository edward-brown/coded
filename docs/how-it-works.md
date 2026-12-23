# How it works

What coded reads, what it writes, and how the code is laid out.

## What it reads and writes

- coded reads your repository with git queries. It only changes it to remove worktrees you pick, and to
  fetch and check out pull requests. Everything else comes from `claude`.
- Pull requests come from `az repos pr`, and their comments from `az devops invoke`, which it only uses
  to read. coded itself only writes three things to Azure DevOps:
  your vote, your answer to an approval, and changes you make to a ticket. They all wait for you to confirm.
- Tickets come from `az boards`, and are changed with `az boards work-item update`. Their comments and the project's
  statuses come from `az rest`, which is only used to read them.
- Pipelines come from `az pipelines`, and their stages, logs and approvals from `az rest`. Answering an
  approval uses `az rest` too, as `az` has no command for it.
- AWS comes from the `aws` command, with the profile you pick. `READS` in `src/aws.rs` is every command it can run, and none of
  them change anything. Signing in runs `aws sso login`. coded never reads or keeps your keys. [More about AWS](aws.md)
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
- Pane sizes, which changes you've seen, which board you're showing, which pull request commits you've looked at and what your files looked
  like at your last reply are kept in `~/.local/state/coded`.
- Your settings are in `~/.config/coded/settings.toml`. A repository's are in its `.coded.toml`, which coded only writes
  when you choose to save there. What you've agreed to run from one is kept in `~/.local/state/coded`.
- Quitting coded ends the sessions it opened, which can be resumed next time, and the terminals, which can't.
- A chat's terminal runs `$SHELL`. `ps` says what's running in it.

## Working on it

[CHANGELOG.md](../CHANGELOG.md) lists what changed in each version.

| File | Holds |
| --- | --- |
| `src/app.rs` | state, keys, mouse, background updates |
| `src/ui.rs` | drawing |
| `src/sessions.rs` | finding sessions |
| `src/naming.rs` | names, tickets and types from commands |
| `src/settings.rs` | the settings, their files and what a repository may set |
| `src/app/settings.rs`, `src/ui/settings.rs` | the settings page and its preview |
| `src/term.rs` | running `claude` or a shell in the main pane |
| `src/app/shell.rs` | each chat's own terminal |
| `src/files.rs` | file explorer |
| `src/viewer.rs` | file viewer |
| `src/markdown.rs` | Markdown preview |
| `src/diff.rs` | comparing files |
| `src/plan.rs`, `src/app/ticket.rs`, `src/ui/ticket.rs` | how far a ticket has got, and its page |
| `src/chats.rs`, `src/app/chats.rs`, `src/ui/chats.rs` | searching old chats |
| `src/question.rs` | spotting when Claude ends on a question |
| `src/since.rs`, `src/app/replies.rs` | what has changed since you replied |
| `src/review.rs` | the list of changes, what you've seen and comments |
| `src/items.rs` | tickets from Azure DevOps, and changing them |
| `src/app/items.rs`, `src/ui/items.rs` | the tickets tab: keys, searching and drawing |
| `src/prs.rs` | pull requests from Azure DevOps |
| `src/app/prs.rs`, `src/ui/prs.rs` | keys and drawing for pull requests |
| `src/app/any.rs`, `src/ui/any.rs` | the anything menu |
| `src/comment.rs`, `src/ui/comment.rs` | writing a comment beside its lines |
| `src/app/next.rs` | what comes next for a ticket |
| `src/follow.rs` | finding commented lines again after a change |
| `src/app/outbox.rs` | sending comments once Claude can take them |
| `src/pipes.rs` | pipelines, runs and approvals from Azure DevOps |
| `src/app/pipes.rs`, `src/ui/pipes.rs` | keys and drawing for pipelines |
| `src/aws.rs` | asking AWS, reading logs, and hiding what's private in them |
| `src/envs.rs` | which things in AWS make up which environment |
| `src/app/aws.rs`, `src/ui/aws.rs` | keys and drawing for AWS |
| `src/repo.rs` | git queries |
| `src/paths.rs` | finding paths in text, and the files they mean |
| `src/tidy.rs` | checking and removing worktrees |
| `src/alerts.rs` | notifications |
| `src/screenshots.rs` | the screenshots, and the tour in the README |

`cargo test` runs the tests. It also redraws the screenshots, on a made-up project, and fails if the
saved ones no longer match the app. To update them:

    UPDATE_SCREENSHOTS=1 cargo test screenshots
