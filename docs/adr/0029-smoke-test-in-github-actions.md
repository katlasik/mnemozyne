# 0029. Smoke test of test in GitHub Actions

- Status: Accepted
- Date: 2026-12-27
- Discussion: https://github.com/katlasik/mnemozyne/issues/86

## Context

Whether test works was only known when the maintainer played a game and reported back (#68). The bot couldn't check a
fix on test by itself. Most of what a game needs is reachable without a login through the public API: `/api/status`,
`/api/questions`, `/api/judge` (a text answer), `/api/tts` and `/api/answer/<id>` (a spoken answer). API Gateway cuts
every request at 30 s.

CloudWatch Synthetics canaries could do the same in AWS, but they need Terraform, a new IAM role, and their results
live in AWS, where the bot sees them only through more permissions.

## Decision

- **`scripts/smoke.sh <url>`** calls status, questions, judge, tts and a spoken answer, in that order, each within its
  own time limit under 30 s (the spoken answer within the server's 27 s deadline). It prints each call's time and stops
  at the first failure. It waits for `llm` and `speech` first when asked to. It doesn't check what the judge decides,
  only that a verdict comes back: the question is a random one from `/api/questions`, so there is no canary question
  in the database. The spoken answer is a fixed recording of Piper's voice (`scripts/fixtures/smoke-answer.f32`); the
  check asks for a non-empty transcript and a verdict.
- **`.github/workflows/smoke.yml`** runs it against test's URL (repository variable `TEST_URL`) after every successful
  deploy (`workflow_run` of "Deploy test"), hourly on weekdays in office hours, and on demand. Every run first waits up
  to 15 minutes for the LLM, because a judge that has just started reads its prompts first.
- **It only reports.** The deploy stays green; a failed smoke run opens an issue labelled `smoke` ("Test smoke test
  failing"), or comments on the open one, with each check's time and result. The next green run closes it. The issue
  holds no addresses and no secrets.
- **The smoke requests carry `User-Agent: mnemozyne-smoke`.** They don't log in, so they never reach games or stats;
  logs can filter them out by that header.
- **The bot may start the workflow and read its runs** (`gh workflow run smoke.yml`, `gh run list`, `gh run view`,
  `gh run watch`), so it can check a fix on test without waiting for anyone.

## Consequences

- Problems on test show up within an hour on weekdays and right after a deploy, with the times of each step, so a run
  also measures how long a verdict takes.
- Each run costs one or two judge calls and one Whisper call; while a player plays, they compete for the judge's two
  slots ([0026](0026-judge-worker-answers-two-jobs-at-once.md)).
- A judge that answers wrongly isn't caught, since the verdict isn't checked.
- A run during a deploy can fail while the app restarts; the next run then closes the issue.
