# Tickets and plans

How coded names sessions after their ticket, shows how far each ticket has got, and starts what comes next.

This fits a way of working where each ticket has a folder in `docs/work`, with a plan split into phases. The folder, the
file names, what a ticket looks like, what a phase is called and every command below can be changed in the
[settings](settings.md). If you don't work like that at all, coded still groups sessions by the ticket number in their branch or worktree.

## Where a ticket is up to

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

![A ticket's phases, the checks for one of them, what changed from the plan and its sessions](screenshots/ticket.svg)

- Up and Down move between phases, to see their tasks and checks. It opens on the one finished last.
- `p` opens the plan at that phase, `d` opens the changes and Enter opens the session.
- Clicking an open ticket again closes it in the list.
- Once it's merged, it says which of your [AWS environments](aws.md#is-my-ticket-live-yet) have it.
- If it's an open ticket in Azure DevOps, its status there is shown too, and `t` changes it. Once it's merged, `t`
  offers to close it. See [Azure DevOps tickets](azure-devops.md#tickets).

coded reads `docs/work/214-anything/plan.md`. If several worktrees have a copy, it takes the one with the most
ticked, then the one in the ticket's own worktree. It needs a **Status** row
or line that starts with "Approved", and headings such as `### Phase 2: Name` with ticked tasks (`- [x]`)
under them. A phase is finished when all its tasks are ticked. Under **Checks**, `✅` or `❌` after a check says
how it went.

## The next step

Press `N` on a ticket's page, or Ctrl-G `N` anywhere, and coded works out what comes next. Nothing happens
until you press Enter.

![The next step, with the message it would send to the session that's building the ticket](screenshots/next.svg)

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

## Session names

A session that ran one of these is shown as "[ticket] - [short description] - [type]":

| Command | Type | Colour |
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

These are my own skills. Set yours, and add more types, under [session types](settings.md#session-types).

Tickets are numbers to start with. They can be like `ABC-123` instead, or either. Letters can be small in a branch or
folder, but have to be capitals in a session's title, so "sha-256" isn't taken for one.

Archived sessions are hidden, whether they were archived in Claude Code or in JetBrains Air.
