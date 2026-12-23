# Guide

Everything coded does, and every key. For tickets, see [Tickets and plans](tickets.md). For pull requests and
pipelines, see [Azure DevOps](azure-devops.md). For what you can change, see [Settings](settings.md).

- [Keys](#keys)
- [Options](#options)
- [The session list](#the-session-list)
- [What the marks mean](#what-the-marks-mean)
- [Starting a session](#starting-a-session)
- [Your own terminal](#your-own-terminal)
- [Alerts](#alerts)
- [The anything menu](#the-anything-menu)
- [Searching old chats](#searching-old-chats)
- [Viewing files](#viewing-files)
- [Markdown](#markdown)
- [Reviewing changes](#reviewing-changes)
- [Commenting](#commenting)
- [Tidying worktrees](#tidying-worktrees)

## Keys

Click a session, ticket, folder or file, or press Ctrl-G and then:

| Key | Does |
| --- | --- |
| `1`-`9` | switch to the session with that number |
| Space | the anything menu |
| `x` | open every ticket, or close them all |
| `n` | new session |
| `c` | back to the chat |
| `` ` `` | this chat's [terminal](#your-own-terminal), and back |
| `i` | how far this session's ticket has got |
| `N` | this ticket's next step |
| `e` | the Files tab (arrows, Enter) |
| `d` | the Changes tab |
| `T` | [tickets](azure-devops.md#tickets), and back to sessions |
| `A` | [AWS](aws.md), and back to sessions |
| `r` | pull requests, and back to sessions |
| `o` | a pull request's overview |
| `l` | pipelines, and back to sessions |
| `/` | find a file |
| `f` | find text in every file |
| `b` | hide or show the left side |
| `s` | search old chats |
| `w` | show a different worktree's files |
| `t` | tidy up worktrees |
| `a` | show or hide archived sessions |
| `p` | switch a Markdown file between preview and source |
| `m` | hand the mouse back to the terminal, to select text |
| `,` | [settings](settings.md) |
| `?` | list all the keys |
| `q` | quit |

Ctrl-G twice sends one Ctrl-G to Claude. If something else uses it, [settings](settings.md) has other keys to pick from. Drag the dividers to resize the panes. coded remembers the
sizes.

## Options

These are for one run. To have them every time, use the [settings](settings.md).

| Option | Does |
| --- | --- |
| `--no-alerts` | no desktop notifications |
| `--no-chrome` | start sessions without Claude in Chrome |
| `--double-shift` | open [the anything menu](#the-anything-menu) by tapping Shift twice |
| `-- …` | pass the rest to `claude`, such as `-- --model opus` |

**Chrome.** Sessions start with `--chrome`, so you can ask Claude to open and control your browser. It needs
the [Claude in Chrome extension](https://code.claude.com/docs/en/chrome), and `/chrome` in a session shows
whether it's connected. The browser tools take up some of each session's context, so `coded --no-chrome`
leaves them out, or you can turn it off in the settings.

## The session list

- **Happening now** has the sessions that are working or asking you something, with those asking first.
- **Everything else** has the rest under their tickets. Click a ticket to open it and
  see [how far it has got](tickets.md#where-a-ticket-is-up-to). Click again to close it.
- A session moves between the two as it starts and stops. When the one you're on stops, its ticket opens
  so you don't lose it.
- The ticket is worked out as in [session names](tickets.md#session-names). For sessions that didn't run one
  of those skills, it comes from the worktree or branch.

## What the marks mean

- A turning spinner means Claude is working. `?` means it has asked you something, or needs permission,
  and can't carry on until you answer. Sessions that have finished or aren't running have no mark.
- `…` means Claude stopped, but its last message ended on a question, which is shown underneath. This goes
  when you reply, when its ticket is merged, or after a day. It's worked out from the words, so it can be
  wrong either way.

![A session that stopped on "Shall I start phase 3?", listed between one that's stuck and one that's working](screenshots/question.svg)

- `$` means something is running in the session's [terminal](#your-own-terminal).
- `▸` and `▾` open and close a ticket. The number beside a closed one is how many sessions it holds.
- `new` and `edited` files, and the green bars, compare the worktree with the commit where it
  branched from the main branch. Uncommitted work is included.

## Starting a session

![The new session form, with a skill, a ticket and where to start](screenshots/new-session.svg)

Pick a [session type](settings.md#session-types), type the ticket's number, or words from its title if it's in Azure DevOps, and press Enter. Claude starts with that type's command straight away.

- If the ticket already has a worktree, the session starts there. Otherwise it gets a new one, or uses the main folder if you've chosen that in the settings. **Where**
  changes that.
- The description names the session and its worktree. It's filled in for you if the ticket has a
  folder in `docs/work`.

## Your own terminal

Each chat has a terminal of its own, for running tests or keeping a server going. Press Ctrl-G `` ` ``, or click
**Terminal** at the top, and do the same to go back to the chat.

![A server running in a chat's terminal, with the lines about an error picked to give to Claude](screenshots/terminal.svg)

- It's your usual shell, opened in the chat's worktree. Claude can't see it.
- It keeps going while you're in the chat or another session. `$` beside a session means something is running in its
  terminal.
- Drag over some lines and press Enter to put them in Claude's prompt. Add your question, then send it.
- Click a path such as `RefundService.cs:24` to open it at that line. Esc comes back.
- The mouse wheel, or Shift with Page Up and Page Down, goes back through what has scrolled away.
- Changing session always shows the chat, so you don't type a message to Claude into a shell.
- `exit` closes it. Quitting coded closes them all, and asks first if anything is running.
- A worktree with a terminal open in it can't be tidied away.

It opens where the chat's files are at the time. If Claude moves to a new worktree afterwards, the terminal stays
where it was, and the top of it says so.

## Alerts

You get a desktop notification when a session finishes or needs an answer, unless you're looking at
it. If Claude finished on a question, the notification says what it is. `coded --no-alerts` turns them off.

## The anything menu

Ctrl-G Space searches everything at once: sessions, tickets, pull requests, pipelines, files, text inside files, actions
and settings.

![Searching for "gift" finds a session, a pull request, files and lines of text](screenshots/anything.svg)

- Before you type, it shows what's waiting for you, then recent sessions and the tabs.
- Type a tab's name to go there: Sessions, Tickets, PRs, Pipelines, AWS, Changes, Files or Chat.
- Tab narrows it to one kind. Up and Down move, Enter opens and Esc closes.
- Files match on a few letters of their name, so `gcs` finds `GiftCardStore.cs`. Text needs three letters or
  more.
- Files and text come from the worktree you're on.
- The first time you open it, it fetches your tickets, pull requests and pipelines so it can search them.

**Tapping Shift twice.** Start coded with `--double-shift` to open the menu that way too. To always have it,
turn it on under **Keys** in the [settings](settings.md) and restart coded.

- Your terminal has to support the Kitty keyboard protocol. coded tells you if it doesn't.
- To see Shift, coded asks the terminal to report every key. It then can't see characters you type with
  Option, such as `#` on a UK Mac keyboard, or accents made with two keys. Pasting them still works.
- In Rider, double Shift is Search Everywhere, so Rider may take it first.

## Searching old chats

Ctrl-G `s` searches what you and Claude said in every session, including archived ones.

![Searching for "keep the cache" finds three sessions, with what was said around the first match](screenshots/chats.svg)

- It finds messages with all your words in them. Ones with the words together come first, then the newest.
  Session titles count too.
- Enter opens the session. Claude Code can't jump to the message, so scroll up or search there.
- Ctrl-Y copies what was said into the prompt of the chat you're in, for you to add to and send.
- Tab narrows it to the ticket you're on.
- It only covers what was said, not the commands Claude ran or the files it read. Claude Code deletes old
  sessions after a while, and those can't be found.

## Viewing files

Files open with syntax colours and refresh as Claude edits them. Arrows, Page Up/Down, `g` and `G`
scroll, and Esc goes back to the chat. A green bar marks lines that are new or changed.

![A C# file with a green bar beside the lines the session changed](screenshots/code.svg)

Press `d`, or click **Changes** at the top, to see what was removed and added in place. Files keep
opening that way until you switch back.

![The same file with removed lines in red and added lines in green](screenshots/changes.svg)

In an open file:

| Key | Does |
| --- | --- |
| `d` | show its changes in place, or not |
| `n`, `N` | next and previous change, or match if you're searching |
| `]`, `[` | next and previous changed file |
| `f` | find text |
| drag, or `v` and arrows | select lines |
| Enter | comment on the selected lines |
| `S` | send the comments you've kept |
| Backspace | back to the file you came from |

Click a path such as `CheckoutService.cs:12` to open it at that line, in a file or in the chat. Part of
a path is enough. Links in a Markdown preview work too.

## Markdown

Markdown opens as a preview. Press `p` for the source.

![A plan in Markdown, with its tables and task list laid out](screenshots/markdown.svg)

## Reviewing changes

The **Changes** tab on the left shows the changed files as folders, and the main pane shows them all in
one scroll. It updates as Claude works.

![Every changed file in one scroll, one marked as seen and one with a comment](screenshots/review.svg)

| Key | Does |
| --- | --- |
| `n`, `N` | next and previous change |
| `]`, `[` | next and previous file |
| Space | mark the file as seen, and go to the next one |
| Left, Right | fold and unfold a file |
| Enter | comment on the line, or on lines you've dragged over or picked with `v` |
| `c`, `C` | next and previous comment |
| Enter on a comment | change it, or say more if you've sent it |
| `v` on a sent comment | mark it as finished with, or not |
| `x` | take away the comment under the cursor |
| `S` | send the comments you've kept |
| `o` | open the file at this line |
| `u` | switch between everything on the branch, what isn't committed and what's new since you replied |

In the list on the left:

- Click a folder to open or close it. With the keys in the list (Tab gets you there), Left and Right close
  and open the folders around the file you're on.
- A folder shows how many of its files you've seen, such as `3/7`. Once you've seen them all it gets a `✓`
  and closes. Click it to look again.
- A closed folder shows its total lines added and removed.
- Going to a file opens the folder it's in.
- In a pull request, `1 open` or `┃1` beside a file means it has one open discussion.

A seen file stays folded until its changes are different.

**Since you replied** shows only what Claude has changed since your last message, which is handy when it
stops for review after each phase.

![What Claude changed after being told to start phase 3, with that message at the top](screenshots/since.svg)

- It works by session, so two sessions in one worktree each count from your last message to them. If both
  are changing files, it can't tell whose changes are whose.
- A message sent while Claude is working doesn't restart the count. Answering a question doesn't either.
- If Claude merges the main branch, files that only changed there are left out.
- To compare, coded records the worktree as you press Enter. It keeps that in
  `~/.local/state/coded/replies`, never in your repository, and replaces it at your next reply. Files that git
  ignores aren't recorded.
- Before your first message in a session that coded has seen, there's nothing to compare with.

## Commenting

Select some lines in a file, or go to a line in **Changes**, then press Enter. A box opens under the lines.

![Writing a comment under the two lines it's about, in the changes](screenshots/writing.svg)

- Enter sends it to Claude straight away, with the file, line numbers and first line. You stay where you
  are, so you can carry on reading. The settings can swap this with Tab.
- Tab keeps it beside the code in **Changes** instead. `S` sends everything you've kept in one message.
  Comments you haven't sent are lost if you quit.
- Ctrl-J starts a new line. Alt-Enter and Shift-Enter do too, in terminals that report them.
- Enter on a comment you've kept opens it again to change or send, and `x` deletes it.

If Claude is working, it reads your comment at its next step. If it's asking you something, or you have a
half-written message in the chat, your comment waits until that's done, and the bottom bar says so.

**Following up.** Once a comment has been sent, it stays beside its lines in **Changes**:

![A sent comment whose line has changed since, with what it was and is now, one still waiting and one finished with](screenshots/follow-up.svg)

| Shows | Means |
| --- | --- |
| sent, not changed yet | the lines and the three either side are the same as when you wrote it |
| changed nearby | the lines are the same, but something close to them has changed |
| changed since | the lines themselves have changed, with what they were and are now underneath |
| done | you've marked it as finished with |

- The bottom bar counts the ones to check, and `c` goes to the next.
- The comment follows its lines if they move up or down the file.
- Any change counts, whoever made it. Only you can tell whether it answers the comment.
- Sent comments are forgotten when you quit coded.

Comments on a pull request work differently, because other people see them. See [Pull requests](azure-devops.md#pull-requests).

![Two selected lines of code, and a comment about them](screenshots/comment.svg)

## Tidying worktrees

Ctrl-G `t` lists your worktrees and whether each one is merged, including pull requests that were
squashed. Pick some and press Enter to remove them.

- Branches are never deleted.
- A worktree is kept if it has uncommitted files, a session open in it, a lock, or commits that aren't
  on any branch.
- Removing one also deletes files git ignores, such as build output and `.env`.
