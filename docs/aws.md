# AWS

How each of your environments is doing, what version it runs, what's in its logs, and whether a ticket is live yet.

![Environments on the left with the ones that need a look first, and a closer look at one whose reports are down](screenshots/aws.svg)

coded only ever looks. It has no way to change, restart or deploy anything in AWS, whatever your profile is allowed to do.

- [Setting it up](#setting-it-up)
- [Your environments](#your-environments)
- [Logs](#logs)
- [Giving an error to Claude](#giving-an-error-to-claude)
- [Is my ticket live yet?](#is-my-ticket-live-yet)
- [The file](#the-file)
- [What it needs, and what it costs](#what-it-needs-and-what-it-costs)

## Setting it up

You need version 2 of the [AWS command line](https://docs.aws.amazon.com/cli/latest/userguide/getting-started-install.html)
and a profile in `~/.aws/config`, which `aws configure sso` makes. One that can only look is safest.

coded needs to know which names in AWS go together. Open the AWS section of the [settings](settings.md) and choose **Work it
out from the names in AWS**. Pick a profile, sign in with your browser if it asks, and it suggests a pattern for each
thing your environments have.

![Patterns that coded found, beside the environments they give and what they miss](screenshots/aws-suggest.svg)

`{env}` is the part that's different for each environment, so `shop-{env}-web` finds `shop-bridge-web` and
`shop-harbour-web`. Untick any that are wrong, say whether the environments that aren't for testing belong to real
customers, and press Enter.

If each environment has several customers, use `{tenant}` as well: `shop-api-{env}-{tenant}` finds `shop-api-prod-bridge`,
and each customer gets a line of their own. A part with only `{env}` in it, such as `shop-email-{env}`, is shared by everyone
there. The environment is taken to be a single word, so `prod-mill-lane` is Mill Lane in prod.

This is saved in the repository's `.coded.toml`. Once you commit it, the rest of your team only have to pick a profile.
Which profile you use is kept with your own settings, for that repository only.

### Putting it right

![The AWS settings: parts and groups with how many each finds, and what the one you're on matches](screenshots/aws-settings.svg)

The number beside each pattern is how many environments it finds, in amber if some don't have one. `p` shows what fits and
what doesn't, and changes as you type.

- **Parts** are what each environment has. They can be Elastic Beanstalk environments, ECS services, Lambda functions, or RDS
  and Aurora databases. A pattern with no `{env}` is one thing that they all share.
- **Groups** are the headings in the list, such as Test and Customers. The first that fits wins. Turn on **Real customers**
  for the ones that are live.
- **Environments** lists what was found. Enter on one changes its name, says which thing it uses where the patterns don't
  fit, or leaves it out. Left and Right go through the names that fit nothing yet, and two environments can share one.

A thing on its own isn't taken for an environment, unless it's the first of your parts.

## Your environments

Ctrl-G `A` opens the AWS tab. Whatever needs a look comes first: anything that's down or failing, then any on an
older version than most of their group.

| Mark | Means |
| --- | --- |
| `●` | fine |
| `▲` | a warning, or an older version |
| `✗` | not healthy, or a function that failed every time it ran in the last day |
| `◐` | being changed |
| `○` | AWS doesn't say |

| Key | Does |
| --- | --- |
| Up, Down | move |
| Enter | go to the environment's parts, then to a part's logs |
| `L` | logs |
| `/` | search by name, version or group |
| `F` | show one group |
| `w` | open it in AWS |
| `P` | use another profile |
| `R` | refresh. It also refreshes every minute while you're looking |
| Esc | back |

Beanstalk says why something is unhealthy only if the environment has enhanced health turned on.

## Logs

![A part's logs, with an error opened to show where it came from](screenshots/aws-logs.svg)

`L`, or Enter on a part, shows errors from the last hour with the newest at the bottom.

| Key | Does |
| --- | --- |
| Enter | the rest of a line, such as where an error came from |
| `E` | everything, or only errors |
| `t` | the last hour, day or week |
| `/` | search. Every word has to be there |
| `o` | open the file it came from, at that line |
| `c` | [give it to Claude](#giving-an-error-to-claude) |
| `e` | whether every other environment has had it in the last day |

Times are in UTC. Lambda's logs are found by themselves, and so are Beanstalk's if it sends them to CloudWatch. For anything
else, or if yours go somewhere of their own, put the log group in the part's **Logs** setting, such as `/shop/{env}/web`.

If several customers or parts write to one log group, say which lines are whose in **Only lines where**. It's a field that's in
each line, and what it has to be, such as `Account={tenant}`. Capitals don't matter. Until you do, the title says how many share
the log, and if any of them are live its errors are kept from Claude.

## Giving an error to Claude

`c` puts an error in front of Claude, with the version and the commit it was built from. You see all of it first, and it's
yours to send.

Emails, IP addresses, ids, long numbers, passwords and keys are swapped for the likes of `<email 1>`. coded can't spot names, so
read it before you send it.

Errors from an environment that's marked live don't go to Claude at all unless you turn on **Let Claude see live errors**.
A repository can't turn that on for you. Even then, it says "a live customer" rather than which one.

## Is my ticket live yet?

Once a ticket is merged, [its page](tickets.md#where-a-ticket-is-up-to) says which environments have it. coded finds the
commit that put the finished plan on the main branch, then checks whether each version was built after it.

To tell which commit a version is, it tries the Azure DevOps build with that number, then a commit in the version's label,
such as `4.12.0-<commit>`, then a git tag. If none of those work, it says it can't tell rather than guessing.

## The file

```toml
[aws]
region = "eu-west-2"

[aws.parts]
Web = { beanstalk = "shop-{env}-web" }
Reports = { beanstalk = "shop-{env}-reports", logs = "/shop/{env}/reports" }
Database = { database = "shop-{env}" }
"Nightly totals" = { lambda = "shop-{env}-totals" }

# When everyone in an environment writes to one log
Api = { beanstalk = "shop-api-{env}-{tenant}", logs = "shop-{env}", only = { Account = "{tenant}" } }

[aws.groups]
Test = { envs = ["test*"] }
Customers = { envs = ["*"], live = true }

[aws.envs.test1]
name = "Ours"
Database = "shop-shared-test"
Reports = false

[aws.envs.old-shop]
leave_out = true
```

A part is one of `beanstalk`, `ecs`, `lambda` or `database`. Put commas between patterns if there's more than one way to
write it. `false` means an environment hasn't got one. Your customers' names may end up in this file, so think about who can
read the repository.

## What it needs, and what it costs

AWS's own `ReadOnlyAccess` policy allows everything here. If you'd rather give it less, it uses these:

- `elasticbeanstalk:DescribeEnvironments`, `DescribeEnvironmentHealth` and `DescribeEvents`
- `lambda:ListFunctions`
- `rds:DescribeDBClusters` and `DescribeDBInstances`
- `ecs:ListClusters`, `ListServices` and `DescribeServices`
- `cloudwatch:GetMetricData`
- `logs:DescribeLogGroups`, `StartQuery`, `GetQueryResults` and `StopQuery`

If your profile isn't allowed one, coded says which and shows the rest.

Looking at environments costs next to nothing. AWS charges for searching logs by how much it has to read, so coded only does
it when you open them, says how much was read each time, and asks before looking in every environment.
