# Azure DevOps

Pull requests and pipelines, for repositories whose `origin` is in Azure DevOps. Without that, coded leaves both
out. It doesn't work with GitHub's.

## Pull requests

Click **PRs**, or press Ctrl-G `r`, to see the open ones in Azure DevOps that you've been
added to by name or opened yourself.

![Pull requests in three groups, and the first one's votes, checks, description and discussion](screenshots/pull-requests.svg)

This needs the [Azure CLI](https://learn.microsoft.com/cli/azure/install-azure-cli), signed in, with
its DevOps extension:

    az extension add --name azure-devops
    az login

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
see its last 30 runs. It needs the same setup as pull requests, and you have to have signed in with
`az login`.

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
