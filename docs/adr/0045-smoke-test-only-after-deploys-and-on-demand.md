# 0045. The smoke test runs only after deploys and on demand

- Status: Accepted
- Date: 2026-12-30
- Discussion: https://github.com/katlasik/mnemozyne/issues/131
- Amends: [0029](0029-smoke-test-in-github-actions.md)

## Context

[0029](0029-smoke-test-in-github-actions.md) runs `smoke.yml` after every deploy of test, on demand, and hourly on
weekdays from 8:00 to 17:00 Warsaw time. Every run sends a verdict, which since
[0038](0038-judge-on-an-on-demand-16-vcpu-fargate-task.md) starts the 16 vCPU judge task, and the judge then stays up
for 15 minutes after its last job. The hourly runs alone start it about 10 times a day, roughly $15–20 a month of the
account's limited Free plan credits, only to check that test still works.

## Decision

We will drop the hourly schedule. `smoke.yml` runs after every successful deploy of test (`workflow_run` of "Deploy
test") and on demand (`workflow_dispatch`, which the bot may also start). Everything else in
[0029](0029-smoke-test-in-github-actions.md) stays.

## Consequences

- The judge no longer starts every hour just for checking, so its cost follows deploys and games.
- A problem on test that appears between deploys (an expired secret, a stuck worker, an outage) is found only by the
  next deploy, an on-demand run or a player, not within an hour.
- An open `smoke` issue closes only after the next green run, so it can stay open until the next deploy or a manual
  run.
