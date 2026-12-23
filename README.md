<h1 align="center">
  <img src="docs/logo/header.svg" alt="coded. Every session and its files, in one window" width="800">
</h1>

<p align="center">
  A terminal app for running several Claude Code sessions at once, each in its own git worktree.
</p>

<p align="center">
  <a href="#install">Install</a> ·
  <a href="#getting-started">Getting started</a> ·
  <a href="docs/guide.md">Guide</a> ·
  <a href="docs/tickets.md">Tickets</a> ·
  <a href="docs/azure-devops.md">Azure DevOps</a> ·
  <a href="docs/aws.md">AWS</a> ·
  <a href="docs/settings.md">Settings</a> ·
  <a href="CHANGELOG.md">Changelog</a>
</p>

![A tour of coded: the session list and chat, a ticket's progress, what Claude has changed since the last reply, a comment beside the code, the lines changing after it, and a deploy waiting for approval](docs/screenshots/tour.svg)

## Why

Once you have a few sessions going in different worktrees, your editor is usually looking at the wrong one, and
you lose track of which session is stuck waiting for you.

In coded, picking a session takes its files and changes with it. The chat is the real `claude`, so everything
you're used to still works.

- **See who needs you.** Sessions waiting for an answer come first, and you get a notification.
- **Review as you go.** Read every change in one scroll, or only what's new since you last replied.
- **Comment on the code.** Press Enter on a line, say what's wrong, and it goes straight to Claude.
- **Follow it up.** Your comments stay beside the code and say whether those lines have changed since.
- **Know where each ticket is.** See its phase and checks, and start the next step with one key.
- **Find anything.** One menu for sessions, files, text and actions, and a search through every old chat.
- **Finish the job.** Review pull requests, approve deploys from Azure DevOps, and see what's live in AWS.

## Install

You need [Rust](https://rustup.rs) 1.88 or later, git and [Claude Code](https://code.claude.com/docs). coded is
made for macOS and also runs on Linux.

```sh
git clone https://github.com/edward-brown/coded.git
cd coded
./install.sh
```

This builds coded and puts it on your path, adding `~/.cargo/bin` to `~/.zshrc` if it has to. Run it again after
pulling to update.

## Getting started

```sh
cd path/to/your/repo
coded
```

Sessions you already have in that repository are there to pick from. You can click almost everything. For the
keyboard, press <kbd>Ctrl</kbd>+<kbd>G</kbd> and then:

| Key | Does |
| --- | --- |
| <kbd>1</kbd> to <kbd>9</kbd> | switch to that session |
| <kbd>Space</kbd> | search for anything |
| <kbd>n</kbd> | start a session |
| <kbd>d</kbd> | see its changes |
| <kbd>c</kbd> | go back to the chat |
| <kbd>s</kbd> | search old chats |
| <kbd>?</kbd> | list every key |

The bottom bar always shows what you can press next.

## A closer look

### Read only what's new

When Claude stops for review, **Since you replied** shows what it has done since your last message, with that
message at the top.

![What Claude changed after being told to start phase 3, with that message at the top](docs/screenshots/since.svg)

### Say what's wrong, then check it

Comments go to Claude with the file and line numbers. Afterwards they stay where you wrote them, with what the
lines were and what they are now.

![A sent comment whose line has changed since, one still waiting, and one finished with](docs/screenshots/follow-up.svg)

### Run things yourself

Each chat has a terminal of its own in the same worktree. Pick out an error, and it goes in Claude's prompt.
[More about terminals](docs/guide.md#your-own-terminal)

![A server running in a chat's terminal, with the lines about an error picked](docs/screenshots/terminal.svg)

### Keep track of the ticket

If you plan work in phases, coded reads the plan and shows how far it has got. <kbd>N</kbd> works out what comes
next, and shows you before doing it. [More about tickets](docs/tickets.md)

![The next step for a ticket, with the message it would send](docs/screenshots/next.svg)

### Find that thing you decided last month

Search what you and Claude said in every session, and copy it into the chat you're in.

![Searching old chats for "keep the cache", with the conversation around the first match](docs/screenshots/chats.svg)

### See it through to live

Pick a ticket and start work on it, review pull requests with your team's comments beside the code, then watch the
pipeline and approve its stages.
[More about Azure DevOps](docs/azure-devops.md)

![A deploy's stages, two of them waiting for approval](docs/screenshots/pipelines.svg)

### Know what's live, and what's broken

See how each AWS environment is doing and what it runs, look through its logs, and hand an error to Claude. coded works out
your environments from the names of what's there, and only ever looks. [More about AWS](docs/aws.md)

![Environments, with one whose reports are down](docs/screenshots/aws.svg)

## Good to know

- **It starts out set up for how I work.** The ticket features expect plans in `docs/work` and the names of my own
  skills. <kbd>Ctrl</kbd>+<kbd>G</kbd> <kbd>,</kbd> opens [the settings](docs/settings.md), where you can change them to yours or
  turn them off.
- **Tickets, pull requests and pipelines are Azure DevOps only.** They don't show up for other repositories.
- **Quitting ends the sessions it opened.** You can pick them up again next time, but not what's running in their
  terminals.
- **It relies on some undocumented files.** Claude Code's session files can change, so names or worktrees may go
  wrong after an update until coded catches up.
- **coded itself never commits, pushes or deletes a branch.** Claude can, as usual, when you let it.
  [What it reads and writes](docs/how-it-works.md)

## More

- [Guide](docs/guide.md): everything it does, and every key
- [Tickets and plans](docs/tickets.md): progress, the next step and session names
- [Settings](docs/settings.md): what you can change, for yourself or a whole team
- [Azure DevOps](docs/azure-devops.md): tickets, pull requests and pipelines
- [AWS](docs/aws.md): environments, versions, logs and whether a ticket is live
- [How it works](docs/how-it-works.md): what it reads and writes, and working on the code

---

<p align="center"><sub>coded isn't made by or affiliated with Anthropic.</sub></p>
