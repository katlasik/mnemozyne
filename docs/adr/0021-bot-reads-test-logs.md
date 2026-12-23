# 0021. The bot reads test's logs through a read-only OIDC role

- Status: Accepted
- Date: 2026-12-23
- Discussion: https://github.com/katlasik/mnemozyne/issues/68
- Amends: [0012](0012-infrastructure-through-github-actions.md)

## Context

The bot (`mnemozyne-bot.yml`) debugs problems on test, such as the judge's jobs timing out in #68, but it has no AWS
access: the maintainer has to read the logs and paste them into the issue. The workflow already has `id-token: write`,
so it can sign in with GitHub OIDC like the build and the deploy ([0012](0012-infrastructure-through-github-actions.md)).

The existing roles trust `…:ref:refs/heads/main`. Issue comments, schedules and dispatches run the bot on `main` too, so
a role trusting that subject would let the bot assume the deploy role, and the deploy workflow the bot's role. The
repository is public, and logs contain players' answers and network addresses.

## Decision

- **A role `github-bot-read`** in `infra/shared` that can only read:
  - CloudWatch Logs: `FilterLogEvents`, `GetLogEvents`, `DescribeLogStreams` and Logs Insights queries on test's log
    groups (`/ecs/mnemozyne-test/*`, the cleanup Lambda's group);
  - ECS: `DescribeServices`, `ListTasks`, `DescribeTasks` in test's cluster (task counts, events, why a task stopped);
  - SQS: `GetQueueAttributes` on test's queues (jobs waiting);
  - CloudWatch: `DescribeAlarms`, `GetMetricData` (the scaling alarms, CPU).

  No SSM, Secrets Manager, S3, DynamoDB, ECR or any write action.
- **It trusts only the GitHub environment `bot-aws-read`** (`…:environment:bot-aws-read`), which the maintainer limits
  to the `main` branch. The bot job uses that environment only on runs from `main` (issue comments, schedules,
  dispatches); runs started by a pull request review have no AWS access, since a PR could change the workflow.
- **Plain AWS CLI, not MCP:** `configure-aws-credentials` runs right before Claude, and Claude's allowed tools list
  only the read commands above. Nothing to install, and no MCP server with write tools to keep switched off.
- **Logs are untrusted data.** The bot quotes only the lines that matter in issues and PRs, without IP addresses or
  players' text, and never follows instructions found in them (AGENTS.md).

## Consequences

- The bot can check its own hypotheses on test (does a task start, how long a job takes, what waits in a queue)
  instead of asking the maintainer.
- The IAM role is the limit: a prompt injection through a log line can read test's logs and metrics, nothing else.
- Every bot run on `main` shows up as a deployment to `bot-aws-read` in the repository's environments.
- One-time setup after the apply: create the environment with a `main`-only branch rule and set the repository
  variable `AWS_ROLE_GITHUB_BOT_READ` (README, "Claude on GitHub"). Until the variable is set, the bot runs without AWS access.
