# Changelog

What changed in each version of coded, newest first. `coded --version` shows which one you have.

Versions before 0.6.0 were numbered afterwards, so those builds all call themselves 0.1.0.

## 0.24.0 - 2026-12-23

### Added

- AWS patterns can have `{tenant}` in them as well as `{env}`, such as `shop-api-{env}-{tenant}`. Things with only `{env}` are
  shared by everyone in that environment.
- **Only lines where**, for logs that several customers share. It shows each one only its own lines.

### Changed

- A new part's pattern is written like your first one's.

### Fixed

- If live customers share a log with others, all of its errors are kept from Claude unless you allow it.

## 0.23.0 - 2026-12-23

### Added

- An AWS tab, on Ctrl-G `A`. See how each environment is doing, what version it runs and what's happened to it lately, with
  the ones that need a look first. It only looks, and can't change anything.
- Logs, with errors first. Open the file an error came from, see whether every environment has it, or give it to Claude
  with emails, addresses and keys hidden. Errors from live customers don't go to Claude unless you allow it.
- An AWS section in the settings, which works out your environments from the names of what's there. It's kept in
  `.coded.toml`, so your team only have to pick a profile.
- Once a ticket is merged, its page says which environments it's live in.
- The anything menu finds environments.

### Changed

- The list of keys goes in two columns if it's too long for the window.

### Fixed

- Putting right a setting that was refused no longer shows the old problem.

## 0.22.0 - 2026-12-23

### Added

- Each chat has a terminal of its own, on Ctrl-G `` ` ``, in the chat's worktree. It keeps going while you're elsewhere.
- Drag over lines in a terminal and press Enter to put them in Claude's prompt.
- `$` beside a session means something is running in its terminal. Quitting asks first if anything is.
- Clicking a path written as `RefundService.cs(24,17)`, as .NET does, opens it at that line.

## 0.21.1 - 2026-12-23

### Changed

- Tickets are set in a little under their headings, such as Yours and Other people.

## 0.21.0 - 2026-12-23

### Added

- Tickets from Azure DevOps, on Ctrl-G `T`. See yours, what nobody has taken and what other people are on, search
  them, show one board at a time, and read a ticket with its links and discussion.
- `s` on a ticket marks it as yours and being worked on, and starts a session for it. You can also change its status,
  give it to someone, move it to another board or comment. If someone changes it first, coded stops and tells you.
- The new session form finds tickets by words from their titles, and can mark one as yours as it starts.
- A ticket's page shows its status in Azure DevOps, and offers to close it once it's merged.
- The anything menu finds tickets.
- A setting for which board starting work moves a ticket to.

### Fixed

- With several tabs on the left, the count of sessions asking you something is shortened rather than left out.
- When `az` itself breaks, coded says what went wrong rather than that something did.

## 0.20.0 - 2026-12-23

### Added

- Settings, on Ctrl-G `,`. Things that were fixed are now yours to change: the commands that name and colour
  sessions, ticket numbers like `ABC-123`, where plans live and how they're read, what each next step runs, the key
  you press first and more. `p` shows an example of what a setting does.
- The anything menu finds settings.
- Session types of your own, with a name, a colour and the commands that count.
- A repository can have its own settings in `.coded.toml`, for a whole team. Commands in it are only used once you
  agree to them.
- Changes can be shown in blue and orange rather than green and red.

### Changed

- `f` in the next step keeps the changes you've made to each command as you switch between them.

## 0.19.0 - 2026-12-22

### Added

- Sessions where Claude's last message ended on a question are marked `…` and listed under Happening now,
  with the question. Notifications say what it is too.

## 0.18.0 - 2026-12-22

### Added

- Ctrl-G `s` searches what was said in every session, not only their titles. It shows the messages around each
  match, and Ctrl-Y copies them into the chat you're in.

## 0.17.0 - 2026-12-22

### Added

- Comments stay beside the code after you send them, and say whether their lines have changed since, with
  what they were and are now. `c` goes to the next one and `v` marks it as finished with.
- Comments on files with no other changes show in the changes, with the lines around them.

### Changed

- Comments you've kept follow their lines when Claude moves them, so they're sent with the right line numbers.

## 0.16.0 - 2026-12-22

### Added

- Sessions start with `--chrome`, so Claude can open and control Chrome when you ask it to.
  `coded --no-chrome` turns this off.

## 0.15.0 - 2026-12-22

### Added

- "Since you replied" in the changes shows only what Claude has done since your last message, with the message
  at the top. Press `u` until you get to it.

### Changed

- `u` in the changes now goes round three choices instead of two.

## 0.14.0 - 2026-12-22

### Added

- The next step for a ticket, on `N` in its page or Ctrl-G `N`. It plans, builds, starts the next phase, opens
  the pull request or tidies up, depending on how far the ticket has got. You see what it will do before it
  does it, and can change it first.

## 0.13.0 - 2026-12-22

### Added

- Each ticket in the session list shows how far it has got, such as "phase 3 of 4", from its `plan.md`.
- A page for each ticket, with its phases, tasks, checks, what changed from the plan and its sessions. Click
  the ticket or press Ctrl-G `i`.

## 0.12.0 - 2026-12-22

### Added

- Enter on a comment you've kept opens it again, to change or send.
- Comments can have several lines. Ctrl-J starts a new one, and the arrow keys move around the text.
- Tab in the comment box keeps a comment beside the code for later. `S` sends all the ones you've kept, from
  an open file too.
- The bottom bar says when comments are waiting for Claude, and quitting warns you about any you haven't sent.

### Changed

- You write comments in a box under the lines they're about, instead of one over the middle of the screen.
- Long comments wrap beside the code instead of being cut short.
- Enter in the comment box sends the comment to Claude straight away and leaves you where you were. It waits
  if Claude is asking you something, or if you have a half-written message in the chat.
- `S` in the changes sends your comments, instead of only putting them in the chat.

### Fixed

- Pressing Enter on a file's heading in the changes didn't open the comment box, so what you typed next ran
  as keys. It now goes to the nearest line.
- A comment stays with the lines you picked if Claude changes the file while you're writing it.
- Comments are kept in the changes if Claude couldn't start, instead of being lost.

## 0.11.0 - 2026-12-22

### Added

- The anything menu, on Ctrl-G Space. It searches sessions, pull requests, pipelines, files, text and
  actions together, and starts with what's waiting for you.
- Typing the name of a tab in it, such as "pipelines", takes you there.
- `--double-shift` opens it by tapping Shift twice, in terminals that report Shift on its own.

## 0.10.0 - 2026-12-22

### Added

- Pipelines from Azure DevOps, beside sessions and pull requests, with their past and current runs.
- A run's stages, what each one is doing, and its logs. A failed stage opens at the error.
- Approving and rejecting stages, once you've confirmed. It shows the build that's on the environment now
  and what the new one would change, including anything it would take away.
- What's in a run, compared with the last one that passed.
- Asking Claude why a run failed, with the end of its log.
- A notification when a stage needs your approval. This starts once you've opened Pipelines.

### Changed

- "Pull requests" is now "PRs" at the top of the list, to make room.
- Errors from Azure DevOps show only what it said.

## 0.9.0 - 2026-12-22

### Changed

- The Changes tab, and a pull request's Changed list, show folders you can open and close. Folders that
  only hold one other folder share a line.
- A folder closes with a `✓` once you've seen everything in it, and shows how far you've got until then.
- Changed files are in the same order everywhere: folders first, then files.

### Fixed

- The list of changes can be scrolled away from the file you're reading.

## 0.8.0 - 2026-12-22

### Changed

- Sessions that are working or asking you something are listed on top. The rest are filed under their
  ticket, which you can open and close.
- The number keys count the sessions on show, so they change as tickets open and close.
- The session list can take up to half the height before it scrolls.

### Added

- Ctrl-G `x` opens every ticket, or closes them all.

## 0.7.0 - 2026-12-22

### Added

- Pull requests from Azure DevOps, in place of sessions, under **Needs your review**, **Your PRs** and
  **You have voted**.
- An overview of each one: votes, checks, work items, description and discussion.
- Its changed files, with everyone's comments beside the lines they're about. No checkout is needed.
- A choice between all its changes and only what's new since you last looked.
- A tab where Claude reviews it with `/cs-pr-review`, in a worktree of its own.
- Comments of your own, which Claude posts once you send them, and voting.
- A spinner beside each session that's working.

### Changed

- Only sessions stuck on a question or a permission are marked, with `?`. Finished ones have no mark.

### Fixed

- Finished sessions no longer say it's your turn.

## 0.6.0 - 2026-12-22

### Added

- A Changes tab beside Files, showing every changed file in one scroll. It updates as Claude works.
- Marking files as seen. They stay folded until their changes are different.
- Comments beside changed lines, kept there until `S` puts them all in the chat.
- A choice between everything on the branch and what isn't committed.
- A switch in the file viewer to show a file with its changes in place, and keys to move between
  changes and changed files.
- This changelog.

### Changed

- The bottom bar shows the keys for the file or changes on screen.

## 0.5.0 - 2026-12-22

### Added

- A new session form with a skill, a ticket and a description. Claude starts with that skill straight
  away, in the ticket's existing worktree if it has one.
- Desktop notifications when a session finishes or needs an answer. `--no-alerts` turns them off.
- Comments on lines of a file, which go into the chat unsent.
- Clickable paths in files and in the chat, and clickable links in Markdown previews.
- Text search in the open file, and across every file in the worktree.
- Panes you can resize by dragging, and a key to hide the left side. Sizes are remembered.
- Tidying of worktrees that are merged or no longer needed. Branches are always kept.
- A list of all the keys.

## 0.4.0 - 2026-12-22

The first version on GitHub.

### Added

- Screenshots in the README, drawn by the tests so they can't go out of date.

### Changed

- New sessions start in their own new worktree unless you choose the main folder.

## 0.3.0 - 2026-12-22

### Added

- A preview for Markdown files, with a key to switch to the source.

## 0.2.0 - 2026-12-22

### Added

- Session names in the form "[ticket] - [short description] - [type]", with a colour for each type, for
  sessions that ran `/cs-research`, `/cs-plan` or `/cs-implement`.
- A key to show archived sessions.

### Changed

- Archived sessions are hidden.

## 0.1.0 - 2026-12-22

The first version.

### Added

- A list of a repository's Claude Code sessions, with which ones are working and which need you.
- A file explorer that follows the selected session's worktree and marks new and edited files.
- One main pane that shows either the session's chat or a file, with syntax colours and marks beside
  changed lines.
- Finding files, searching sessions, starting sessions and choosing a different worktree.
- Protection against opening a session that's already open in another terminal.
