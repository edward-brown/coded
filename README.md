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

Click a session, ticket, folder or file, or press Ctrl-G and then:

| Key | Does |
| --- | --- |
| `1`-`9` | switch to the session with that number |
| Space | the anything menu |
| `x` | open every ticket, or close them all |
| `n` | new session |
| `c` | back to the chat |
| `i` | how far this session's ticket has got |
| `N` | this ticket's next step |
| `e` | the Files tab (arrows, Enter) |
| `d` | the Changes tab |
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
| `?` | list all the keys |
| `q` | quit |

Ctrl-G twice sends one Ctrl-G to Claude. Drag the dividers to resize the panes. coded remembers the
sizes.

Options after `--` go to every `claude` that coded starts: `coded -- --model opus`.

**Chrome.** Sessions start with `--chrome`, so you can ask Claude to open and control your browser. It needs
the [Claude in Chrome extension](https://code.claude.com/docs/en/chrome), and `/chrome` in a session shows
whether it's connected. The browser tools take up some of each session's context, so `coded --no-chrome`
leaves them out.

### The anything menu

Ctrl-G Space searches everything at once: sessions, pull requests, pipelines, files, text inside files and
actions.

![Searching for "gift" finds a session, a pull request, files and lines of text](docs/screenshots/anything.svg)

- Before you type, it shows what's waiting for you, then recent sessions and the tabs.
- Type a tab's name to go there: Sessions, PRs, Pipelines, Changes, Files or Chat.
- Tab narrows it to one kind. Up and Down move, Enter opens and Esc closes.
- Files match on a few letters of their name, so `gcs` finds `GiftCardStore.cs`. Text needs three letters or
  more.
- Files and text come from the worktree you're on.
- The first time you open it, it fetches your pull requests and pipelines so it can search them.

**Tapping Shift twice.** Start coded with `--double-shift` to open the menu that way too. To always have it,
add this to `~/.zshrc`:

    alias coded='coded --double-shift'

- Your terminal has to support the Kitty keyboard protocol. coded tells you if it doesn't.
- To see Shift, coded asks the terminal to report every key. It then can't see characters you type with
  Option, such as `#` on a UK Mac keyboard, or accents made with two keys. Pasting them still works.
- In Rider, double Shift is Search Everywhere, so Rider may take it first.

### Searching old chats

Ctrl-G `s` searches what you and Claude said in every session, including archived ones.

![Searching for "keep the cache" finds three sessions, with what was said around the first match](docs/screenshots/chats.svg)

- It finds messages with all your words in them. Ones with the words together come first, then the newest.
  Session titles count too.
- Enter opens the session. Claude Code can't jump to the message, so scroll up or search there.
- Ctrl-Y copies what was said into the prompt of the chat you're in, for you to add to and send.
- Tab narrows it to the ticket you're on.
- It only covers what was said, not the commands Claude ran or the files it read. Claude Code deletes old
  sessions after a while, and those can't be found.

### The session list

- **Happening now** has the sessions that are working or asking you something, with those asking first.
- **Everything else** has the rest under their tickets. Click a ticket to open it and
  see [how far it has got](#where-a-ticket-is-up-to). Click again to close it.
- A session moves between the two as it starts and stops. When the one you're on stops, its ticket opens
  so you don't lose it.
- The ticket is worked out as in [session names](#session-names) below. For sessions that didn't run one
  of those skills, it comes from the worktree or branch.

### Where a ticket is up to

Beside each ticket in the list is how far it has got, read from its `plan.md`:

| Shows | Means |
| --- | --- |
| researched | it has a `research.md` but no plan yet |
| needs sign-off | the plan's status isn't "Approved" |
| ready to build | approved, and nothing is ticked |
| `■■■□` phase 3 of 4 | which phase is next, with finished ones in green |
| built | every phase is finished |
| PR open | it has an open pull request. This shows once your pull requests have been fetched |
| merged | the finished plan is on the main branch, as last fetched |

Click the ticket, or press Ctrl-G `i`, for the whole picture:

![A ticket's phases, the checks for one of them, what changed from the plan and its sessions](docs/screenshots/ticket.svg)

- Up and Down move between phases, to see their tasks and checks. It opens on the one finished last.
- `p` opens the plan at that phase, `d` opens the changes and Enter opens the session.
- Clicking an open ticket again closes it in the list.

coded reads `docs/work/214-anything/plan.md`. If several worktrees have a copy, it takes the one with the most
ticked, then the one in the ticket's own worktree. It needs a **Status** row
or line that starts with "Approved", and headings such as `### Phase 2: Name` with ticked tasks (`- [x]`)
under them. A phase is finished when all its tasks are ticked. Under **Checks**, `✅` or `❌` after a check says
how it went.

### The next step

Press `N` on a ticket's page, or Ctrl-G `N` anywhere, and coded works out what comes next. Nothing happens
until you press Enter.

![The next step, with the message it would send to the session that's building the ticket](docs/screenshots/next.svg)

| Where it's up to | The next step |
| --- | --- |
| nothing yet, or researched | run `/cs-plan` |
| needs sign-off | read the plan |
| ready to build | run `/cs-implement` in a new session, which starts from the plan and nothing else |
| part way through | tell the session that's building it to start the next phase |
| built | run `/cs-pr` |
| PR open | go to the pull request |
| merged | tidy up the worktree |

- `e` changes the command or message first.
- `f` switches between the session that's there and a new one, and `w` changes where a new one goes.
- If the session is busy or asking you something, Enter takes you to it instead.
- It points out checks in the last phase that failed or have no result.

### Starting a session

![The new session form, with a skill, a ticket and where to start](docs/screenshots/new-session.svg)

Pick a skill, type the ticket number and press Enter. Claude starts with that skill straight away.

- If the ticket already has a worktree, the session starts there. Otherwise it gets a new one. **Where**
  changes that.
- The description names the session and its worktree. It's filled in for you if the ticket has a
  folder in `docs/work`.

### Alerts

You get a desktop notification when a session finishes or needs an answer, unless you're looking at
it. If Claude finished on a question, the notification says what it is. `coded --no-alerts` turns them off.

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
| `S` | send the comments you've kept |
| Backspace | back to the file you came from |

Click a path such as `CheckoutService.cs:12` to open it at that line, in a file or in the chat. Part of
a path is enough. Links in a Markdown preview work too.

### Reviewing changes

The **Changes** tab on the left shows the changed files as folders, and the main pane shows them all in
one scroll. It updates as Claude works.

![Every changed file in one scroll, one marked as seen and one with a comment](docs/screenshots/review.svg)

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

![What Claude changed after being told to start phase 3, with that message at the top](docs/screenshots/since.svg)

- It works by session, so two sessions in one worktree each count from your last message to them. If both
  are changing files, it can't tell whose changes are whose.
- A message sent while Claude is working doesn't restart the count. Answering a question doesn't either.
- If Claude merges the main branch, files that only changed there are left out.
- To compare, coded records the worktree as you press Enter. It keeps that in
  `~/.local/state/coded/replies`, never in your repository, and replaces it at your next reply. Files that git
  ignores aren't recorded.
- Before your first message in a session that coded has seen, there's nothing to compare with.

### Pull requests

Click **PRs**, or press Ctrl-G `r`, to see the open ones in Azure DevOps that you've been
added to by name or opened yourself.

![Pull requests in three groups, and the first one's votes, checks, description and discussion](docs/screenshots/pull-requests.svg)

This needs the [Azure CLI](https://learn.microsoft.com/cli/azure/install-azure-cli), signed in, with
its DevOps extension:

    az extension add --name azure-devops
    az login

**Changes** compares the commits without checking anything out. Your team's comments sit beside their
lines.

![A pull request's changes, with a discussion and an unposted comment beside the code](docs/screenshots/pull-request-changes.svg)

| Key | Does |
| --- | --- |
| Tab | next tab: Overview, Changes, Claude |
| `]`, `[` | next and previous pull request. In Changes, the next and previous file |
| `r` | have Claude review it with `/cs-pr-review` |
| `S` | hand your comments to Claude to post |
| `V` | vote. It asks you to confirm |
| `u` | switch between everything and what's new since you last looked |
| `w` | open it on the web |
| `R` | refresh. It also refreshes every two minutes |

The other keys in Changes are the same as when you're reviewing a session.

- `S` puts your comments in Claude's prompt with instructions to post them word for word. Nothing is
  posted until you press Enter there. Claude needs the Azure DevOps MCP server to do it.
- **All files**, `o`, `r` and `S` check the pull request out in `.claude/worktrees/pr-<number>`. Ctrl-G
  `t` tidies it up afterwards.
- Pull requests that only a group you're in was added to aren't listed.

| Mark | Means |
| --- | --- |
| `◆` | needs your vote |
| `↻` | has new commits since you looked at its changes |
| `✓` | you approved it. On your own, a reviewer did and nobody objects |
| `◷` | you're waiting for the author. On your own, a reviewer is waiting for you |
| `✗` | rejected |
| `○` | your own, with no votes yet |

### Pipelines

Click **Pipelines**, or press Ctrl-G `l`, to see this repository's pipelines in Azure DevOps. Pick one to
see its last 30 runs. It needs the same setup as pull requests, and you have to have signed in with
`az login`.

![A deploy's stages, two of them waiting for approval](docs/screenshots/pipelines.svg)

| Key | Does |
| --- | --- |
| Tab | next tab: Stages, Log, What's in it |
| Up, Down | move between stages, or through the log |
| Enter | open a stage's log. In the log, open or close a step |
| `n`, `N` | next and previous error in the log |
| `]`, `[` | next and previous run |
| `}`, `{` | next and previous pipeline |
| `A` | approve or reject the stages waiting for you |
| `c` | on a stage that failed, ask Claude why |
| `w` | open the run on the web |
| `R` | refresh. It also refreshes by itself |

**Approving.** `A` lists the stages in this run that are waiting for you, with the one you're on ticked.

![Approving a stage, with the changes it would make](docs/screenshots/pipeline-approval.svg)

- Space ticks a stage, and `c` adds a comment. Enter approves what's ticked and `X` rejects it. Either way
  it asks first, and only `y` sends it.
- It shows the build on each environment now and what the new one changes. That comes from the last 12 runs
  of **this** pipeline, so it doesn't know about a different pipeline that deploys to the same place.
- If the new build is older than what's there, it says what you'd lose.
- Database changes are new Entity Framework files in a `Migrations` folder.
- Each approval is sent once. If one fails it stops there and says so.

**Logs.** A failed stage opens at its first error. `c` starts a session in the main folder with the last 150
lines in Claude's prompt, for you to read and send.

![A failed step's log, open at the error](docs/screenshots/pipeline-log.svg)

Once you've opened Pipelines or the anything menu, you get a notification when a stage needs your approval.

coded can't start, cancel or re-run a pipeline.

| Mark | Means |
| --- | --- |
| `?` | waiting for approval, or for another check |
| turning spinner | running |
| `✓` | passed. Amber if it had warnings or only passed in part |
| `✗` | failed |
| `⊘` | cancelled |
| `-` | skipped |
| `○` | not started |

### Commenting

Select some lines in a file, or go to a line in **Changes**, then press Enter. A box opens under the lines.

![Writing a comment under the two lines it's about, in the changes](docs/screenshots/writing.svg)

- Enter sends it to Claude straight away, with the file, line numbers and first line. You stay where you
  are, so you can carry on reading.
- Tab keeps it beside the code in **Changes** instead. `S` sends everything you've kept in one message.
  Comments you haven't sent are lost if you quit.
- Ctrl-J starts a new line. Alt-Enter and Shift-Enter do too, in terminals that report them.
- Enter on a comment you've kept opens it again to change or send, and `x` deletes it.

If Claude is working, it reads your comment at its next step. If it's asking you something, or you have a
half-written message in the chat, your comment waits until that's done, and the bottom bar says so.

**Following up.** Once a comment has been sent, it stays beside its lines in **Changes**:

![A sent comment whose line has changed since, with what it was and is now, one still waiting and one finished with](docs/screenshots/follow-up.svg)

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

Comments on a pull request work differently, because other people see them. See [Pull requests](#pull-requests).

![Two selected lines of code, and a comment about them](docs/screenshots/comment.svg)

### Markdown

Markdown opens as a preview. Press `p` for the source.

![A plan in Markdown, with its tables and task list laid out](docs/screenshots/markdown.svg)

### Tidying worktrees

Ctrl-G `t` lists your worktrees and whether each one is merged, including pull requests that were
squashed. Pick some and press Enter to remove them.

- Branches are never deleted.
- A worktree is kept if it has uncommitted files, a session open in it, a lock, or commits that aren't
  on any branch.
- Removing one also deletes files git ignores, such as build output and `.env`.

## What the marks mean

- A turning spinner means Claude is working. `?` means it has asked you something, or needs permission,
  and can't carry on until you answer. Sessions that have finished or aren't running have no mark.
- `…` means Claude stopped, but its last message ended on a question, which is shown underneath. This goes
  when you reply, when its ticket is merged, or after a day. It's worked out from the words, so it can be
  wrong either way.

![A session that stopped on "Shall I start phase 3?", listed between one that's stuck and one that's working](docs/screenshots/question.svg)

- `▸` and `▾` open and close a ticket. The number beside a closed one is how many sessions it holds.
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
- Under a ticket, only the type is shown.
- Only coded shows these names. The sessions themselves aren't renamed.

These are my own skills. To use yours, change the names in `src/naming.rs` and the colours in
`src/ui.rs`.

The skill that reviews pull requests is named in `src/app/prs.rs`.

Archived sessions are hidden, whether they were archived in Claude Code or in JetBrains Air.

## How it works

- coded reads your repository with git queries. It only changes it to remove worktrees you pick, and to
  fetch and check out pull requests. Everything else comes from `claude`.
- Pull requests come from `az repos pr`, and their comments from `az devops invoke`, which it only uses
  to read. coded itself only writes two things to Azure DevOps:
  your vote, and your answer to an approval. Both wait for you to confirm.
- Pipelines come from `az pipelines`, and their stages, logs and approvals from `az rest`. Answering an
  approval uses `az rest` too, as `az` has no command for it.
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
- Pane sizes, which changes you've seen, which pull request commits you've looked at and what your files looked
  like at your last reply are kept in `~/.local/state/coded`.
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
| `src/plan.rs`, `src/app/ticket.rs`, `src/ui/ticket.rs` | how far a ticket has got, and its page |
| `src/chats.rs`, `src/app/chats.rs`, `src/ui/chats.rs` | searching old chats |
| `src/question.rs` | spotting when Claude ends on a question |
| `src/since.rs`, `src/app/replies.rs` | what has changed since you replied |
| `src/review.rs` | the list of changes, what you've seen and comments |
| `src/prs.rs` | pull requests from Azure DevOps |
| `src/app/prs.rs`, `src/ui/prs.rs` | keys and drawing for pull requests |
| `src/app/any.rs`, `src/ui/any.rs` | the anything menu |
| `src/comment.rs`, `src/ui/comment.rs` | writing a comment beside its lines |
| `src/app/next.rs` | what comes next for a ticket |
| `src/follow.rs` | finding commented lines again after a change |
| `src/app/outbox.rs` | sending comments once Claude can take them |
| `src/pipes.rs` | pipelines, runs and approvals from Azure DevOps |
| `src/app/pipes.rs`, `src/ui/pipes.rs` | keys and drawing for pipelines |
| `src/repo.rs` | git queries |
| `src/paths.rs` | finding paths in text, and the files they mean |
| `src/tidy.rs` | checking and removing worktrees |
| `src/alerts.rs` | notifications |
| `src/screenshots.rs` | the screenshots in this file |

`cargo test` runs the tests. It also redraws the screenshots, on a made-up project, and fails if the
saved ones no longer match the app. To update them:

    UPDATE_SCREENSHOTS=1 cargo test screenshots

coded isn't made by or affiliated with Anthropic.
