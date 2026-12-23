# Settings

Ctrl-G `,` opens the settings. Everything takes effect at once, apart from double Shift, which needs a restart.

![The settings, with sections on the left and two changed from the usual](screenshots/settings.svg)

- [Changing one](#changing-one)
- [The preview](#the-preview)
- [Session types](#session-types)
- [Settings for a repository](#settings-for-a-repository)
- [The files](#the-files)

## Changing one

| Key | Does |
| --- | --- |
| Up, Down | move, on into the next section |
| `[`, `]` | previous and next section |
| Enter | turn it on or off, go to the next choice, or type |
| Left, Right | previous and next choice |
| `r` | put it back to what it was before you changed it |
| `p` | show or hide the preview |
| `/` | search the settings |
| Tab | save to your own settings, or this repository's |
| Esc | close |

With the mouse, click a setting to pick it and again to change it.

[The anything menu](guide.md#the-anything-menu) finds settings too, with what they're set to. Type part of a name,
such as `chrome`, and Enter takes you to it. Its **Settings** tab lists them all.

## The preview

`p` shows an example of what the setting you're on does. It's hidden until you ask for it, and coded remembers
which you chose.

For tickets it uses your own. **Folder** lists the tickets it can find, and the settings for plans show how one of
your plans reads with them, so you can see at once if they're wrong.

![Tickets and plans, with the preview showing what coded reads from a plan](screenshots/settings-preview.svg)

## Session types

Sessions are named and coloured by the command or skill they ran. Research, Plan and Implement are there to start
with, set to my own skills.

- Enter opens a type, to change its name, colour and commands. A type can have several commands, and a new
  session runs the first.
- `n` adds a type. Give it a command such as `/code-review`, and sessions that ran it get its name and colour.
- `x` takes one away. Research, Plan and Implement are the stages of [a ticket](tickets.md), so `x` only clears their
  commands.

## Settings for a repository

Press Tab to save to `.coded.toml` in the repository's main folder instead. Commit it, and everyone who uses coded there
gets the same tickets, session types and next steps. Your own settings still win.

Because other people can write to that file, it can't do everything:

| Settings | From a repository |
| --- | --- |
| tickets, session types, whether to use Azure DevOps or AWS, and what your AWS environments are made of | used straight away |
| next steps and what reviews a pull request | used once you've agreed, and you're asked again if they change |
| everything else, including options for `claude` and your AWS profile | ignored |

## The files

Yours are in `~/.config/coded/settings.toml`, or under `$XDG_CONFIG_HOME` if you've set that. You can edit either file by
hand, and coded picks up the change. It keeps your comments when it saves. If there's a mistake in a file, coded says
which line, uses none of it and won't write to it until that's put right.

```toml
[general]
chrome = false
claude_options = "--model opus"

[tickets]
looks_like = "ABC-123"
folder = "docs/tickets"

[next]
build = "/implement {ticket}"

[types.implement]
commands = ["implement", "build"]

[types.review]
name = "Review"
colour = "yellow"
commands = ["code-review"]
```

A colour is purple, cyan, pink, yellow, lime, violet, sand or grey, or your own such as `"#ffb000"`.

**General**, under `[general]`:

| Name | On the page | Can be | Unless you change it |
| --- | --- | --- | --- |
| `notifications` | Notifications | `true` or `false` | `true` |
| `mark_questions` | Mark sessions ending in a question | `true` or `false` | `true` |
| `chrome` | Let Claude use Chrome | `true` or `false` | `true` |
| `start_in` | Start in | `"a new worktree"`, `"the main folder"` | `a new worktree` |
| `claude_options` | Extra options for claude | text | nothing |
| `comment_enter` | Enter on a comment | `"sends it straight away"`, `"keeps it for later"` | `sends it straight away` |
| `open_changes` | Open Changes on | `"all on the branch"`, `"not committed"`, `"since you replied"` | `all on the branch` |
| `markdown` | Open Markdown as | `"a preview"`, `"its source"` | `a preview` |
| `ask_before_quitting` | Ask before quitting | `"if a session is open"`, `"always"`, `"never"` | `if a session is open` |

**Tickets and plans**, under `[tickets]`:

| Name | On the page | Can be | Unless you change it |
| --- | --- | --- | --- |
| `track` | Track tickets | `true` or `false` | `true` |
| `looks_like` | A ticket looks like | `"214"`, `"ABC-123"`, `"214 or ABC-123"` | `214` |
| `folder` | Folder | text | `docs/work` |
| `plan` | Plan file | text | `plan.md` |
| `research` | Research file | text | `research.md` |
| `phase_word` | A phase is called | text | `Phase` |
| `approved_word` | Signed off when Status says | text | `Approved` |
| `start_work_board` | Starting work moves it to | text | nothing, so it stays where it is |

**Next steps**, under `[next]`:

| Name | On the page | Can be | Unless you change it |
| --- | --- | --- | --- |
| `plan` | when a ticket is new, or researched | text | the first command of Plan, with the ticket |
| `build` | when a ticket is ready to build | text | the first command of Implement, with the ticket |
| `phase` | when a ticket is between phases | text | `Phase {done} looks good. Start phase {next}` |
| `pull_request` | when a ticket is built | text | `/cs-pr` |

**Azure DevOps**, under `[pull_requests]`:

| Name | On the page | Can be | Unless you change it |
| --- | --- | --- | --- |
| `azure_devops` | Use Azure DevOps | `true` or `false` | `true` |
| `review` | Review one with | text | `/cs-pr-review {pr}` |
| `approval_notifications` | Tell me when one needs approval | `true` or `false` | `true` |

**AWS**, under `[aws]`. [What your environments are made of](aws.md#the-file) goes there too:

| Name | On the page | Can be | Unless you change it |
| --- | --- | --- | --- |
| `show_tab` | Use AWS | `true` or `false` | `true` |
| `region` | Region | text, such as `"eu-west-2"` | the profile's own |
| `live_errors_to_claude` | Let Claude see live errors | `true` or `false` | `false` |

**Look**, under `[look]`:

| Name | On the page | Can be | Unless you change it |
| --- | --- | --- | --- |
| `changes` | Changes | `"green and red"`, `"blue and orange"` | `green and red` |
| `spinner` | Spinner | `true` or `false` | `true` |

**Keys**, under `[keys]`:

| Name | On the page | Can be | Unless you change it |
| --- | --- | --- | --- |
| `first_key` | First key | `"Ctrl-G"`, `"Ctrl-A"`, `"Ctrl-B"`, `"Ctrl-K"`, `"Ctrl-T"`, `"Ctrl-X"` | `Ctrl-G` |
| `double_shift` | Double Shift for the anything menu | `true` or `false` | `false` |

In next steps, `{ticket}` is the ticket and `{title}` its short name. Between phases, `{done}` is the phase that has just
finished and `{next}` is the one to start. In `review`, `{pr}` is the pull request's number.
