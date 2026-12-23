# Azure DevOps

Tickets, pull requests and pipelines, for repositories whose `origin` is in Azure DevOps. Without that, coded leaves
them all out. It doesn't work with GitHub's.

They need the [Azure CLI](https://learn.microsoft.com/cli/azure/install-azure-cli), signed in, with its DevOps
extension:

    az extension add --name azure-devops
    az login

- [Tickets](#tickets)
- [Pull requests](#pull-requests)
- [Pipelines](#pipelines)

## Tickets

Click **Tickets**, or press Ctrl-G `T`, to see the open work items in the project: yours first, then the ones nobody
has taken, then other people's.

![Tickets in groups, with one's description, what it's done when, links and discussion](screenshots/tickets.svg)

| Key | Does |
| --- | --- |
| Up, Down | move through the list. Page Up and Page Down scroll the ticket |
| `/` | search |
| `B` | show one board |
| `s` | start work on it |
| Enter | open its session, or start work if it hasn't got one |
| `t` | change its status, with a comment if you like |
| `a` | give it to someone, or to nobody |
| `b` | move it to another board |
| `c` | comment on it |
| `i`, `N` | [how far it has got](tickets.md#where-a-ticket-is-up-to), and its next step |
| `x` | open or close the groups |
| `w` | open it on the web |
| `R` | refresh. It also refreshes every two minutes |

**Boards.** Azure DevOps keeps a ticket's place as its iteration, which teams use as boards, backlogs or sprints. `B`
lists them with how many open tickets each has. If your teams have areas of their own, those are listed too, with
everything under them. coded remembers your choice for each repository.

- A board only shows what's on it, not what's on the ones under it.
- With more than 15 tickets that nobody has, their groups start closed. Click one, or press `x`.

**Searching.** Type words from the title, or a ticket's number. Tickets that only mention the words in their
description or discussion come after. You can narrow it down with these, on their own or with other words:

| Type | Shows |
| --- | --- |
| `mine`, `nobody`, `@priya` | who has it |
| `active`, or any other status | what state it's in, if the status is one word |
| `bug`, `story`, `task`, `feature`, `epic` | what type it is |
| `#now` | part of a board's name |

Tab, while you're typing, looks through closed ones too.

**Starting work.** `s` makes the ticket yours, sets it to the first status that means it's being worked on, and starts
a session for its [next step](tickets.md#the-next-step). Space turns either half off.

![Starting work on a ticket: what changes in Azure DevOps, and the session it starts](screenshots/start-work.svg)

It can move the ticket to a board as well, such as the one for what's going on now. Say which under **Starting work
moves it to** in the [settings](settings.md).

**Changing things.** Nothing is sent until you press Enter in the box that says what will change, as the rest of
your team can see it.

- coded looks at the ticket again just before changing it. If someone has moved it, taken it or changed its status
  since you looked, it stops and asks. A change made in the second or so after that can still be missed.
- What you type in a comment shows up as you typed it, not as Markdown.
- Descriptions can't be edited here. `az` would save them as HTML, which spoils ones written in Markdown.

**Elsewhere in coded**

- In the new session form, type words in **Ticket** to find one by its title. **Azure** marks it as yours when the
  session starts, if you tick it.
- A ticket's own page shows its status. Once its work is merged, `t` there offers to close it.
- [The anything menu](guide.md#the-anything-menu) finds tickets too.

It gets up to 1,000 open tickets, which is as many as `az` fetches, taking the ones that changed last.

## Pull requests

Click **PRs**, or press Ctrl-G `r`, to see the open ones in Azure DevOps that you've been
added to by name or opened yourself.

![Pull requests in three groups, and the first one's votes, checks, description and discussion](screenshots/pull-requests.svg)

**Changes** compares the commits without checking anything out. Your team's comments sit beside their
lines.

![A pull request's changes, with a discussion and an unposted comment beside the code](screenshots/pull-request-changes.svg)

| Key | Does |
| --- | --- |
| Tab | next tab: Overview, Changes, Claude |
| `]`, `[` | next and previous pull request. In Changes, the next and previous file |
| `r` | have Claude review it with `/cs-pr-review`, or [your own command](settings.md) |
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

## Pipelines

Click **Pipelines**, or press Ctrl-G `l`, to see this repository's pipelines in Azure DevOps. Pick one to
see its last 30 runs. You have to have signed in with `az login`.

![A deploy's stages, two of them waiting for approval](screenshots/pipelines.svg)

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

![Approving a stage, with the changes it would make](screenshots/pipeline-approval.svg)

- Space ticks a stage, and `c` adds a comment. Enter approves what's ticked and `X` rejects it. Either way
  it asks first, and only `y` sends it.
- It shows the build on each environment now and what the new one changes. That comes from the last 12 runs
  of **this** pipeline, so it doesn't know about a different pipeline that deploys to the same place.
- If the new build is older than what's there, it says what you'd lose.
- Database changes are new Entity Framework files in a `Migrations` folder.
- Each approval is sent once. If one fails it stops there and says so.

**Logs.** A failed stage opens at its first error. `c` starts a session in the main folder with the last 150
lines in Claude's prompt, for you to read and send.

![A failed step's log, open at the error](screenshots/pipeline-log.svg)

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
