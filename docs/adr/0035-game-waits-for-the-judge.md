# 0035. A game also waits for a judge worker to be up

- Status: Accepted
- Date: 2026-12-29
- Discussion: https://github.com/katlasik/mnemozyne/issues/95

## Context

With the judge on a GPU instance that stops when idle ([0034](0034-judge-on-a-spot-gpu-instance-that-stops-when-idle.md)),
the first game after a pause waits ~3–5 min for the instance to launch and load its model. Speech is prepared by the
prepare worker, which stays on Fargate and is always on, so under
[0025](0025-game-starts-when-its-first-question-is-prepared.md) the game would start before the judge is up, and the
player's first answer would fail after the 120 s the app waits for a verdict. The maintainer chose to have the game
wait until everything it needs is up rather than keep the player on "judging…" for minutes.

0034 also has the app start the judge by setting its service's desired count to 1. That doesn't work: while the judge
is down, its idle alarm is in ALARM, CloudWatch repeats its scaling action every minute, and that action sets the
desired count back to 0 until the app's job reaches the SQS metrics, 1–3 minutes later. By then the alarm for waiting
jobs starts the judge anyway.

## Decision

This refines 0025: **a game starts once its first question is prepared and a judge worker is up.**

- The judge counts as up when a judge worker answered the app's warm-up job within the last 10 minutes. A worker
  answers jobs only once its model is loaded, and 10 minutes is shorter than the 15 minutes without a job after which
  the idle alarm stops it, so a worker that answered then is still there.
- Until then, `/api/questions/ready` reports no question ready, and the progress bar stops at 99%. Each call while
  the judge is not up sends a warm-up, unless one still waits for its reply.
- A warm-up waits up to 8 minutes for its reply, long enough for a cold start, so a cold start sends one per queue.
- When the judge runs in the app's own process, nothing changes: the start screen already waits for its model.
- This amends 0034: **the app doesn't start the judge itself.** The warm-up job waits on `judge-jobs`, and the alarm
  for waiting jobs starts the judge service, which launches the instance. The app needs no ECS permission.

## Consequences

- The first game after a pause shows "preparing" for the length of a cold start, and its first verdict comes as fast
  as the rest.
- A cold start begins 1–3 minutes after the game opens, when the warm-up shows up in the SQS metrics. If that delay
  matters next to the launch itself, the app could raise the judge's scaling minimum to 1 while a game waits (the idle
  alarm can't go below it), at the cost of a new crate and an instance left running if the app dies in between.
- A Spot instance taken back mid-game is not noticed until the next round: the answers in between wait for a new one
  and may fail.
- The hourly smoke test ([0029](0029-smoke-test-in-github-actions.md)) waits for the judge the same way when it starts a
  game, so its limit for preparing has to allow a cold start.
