# 0020. Keep one Whisper and one judge task running all the time

- Status: Accepted
- Date: 2026-12-23
- Discussion: https://github.com/katlasik/mnemozyne/issues/68
- Amends: [0004](0004-whisper-and-judge-requests-over-sqs.md)

## Context

[0004](0004-whisper-and-judge-requests-over-sqs.md) scales each worker service from 0 when jobs wait and back to 0
after 15 minutes without jobs. On test, a cold judge is far slower than that decision assumed (measured on
2026-12-22, #68):

- the task takes about 5 minutes from the first job to its first log line (the alarm, Spot capacity, the image);
- the judge then reads each prompt once before taking jobs (#69): on 4 ARM vCPUs about 2.5 minutes for the judge
  and fact prompts and more than 10 minutes for the speech prompt (~5.5k tokens at ~8 tokens/s).

So the first answer after a pause works only after about 20 minutes, and every request until then ends in a 504
from API Gateway, which gives up after 30 s. Since the workers go back to 0 after 15 idle minutes, every pause in
testing starts this again. A second task started by the scale-out alarm while the first is still warming up has to
warm up as well.

## Decision

- Each worker service (Whisper and judge) keeps **at least one task running** all the time (`min_workers = 1` in
  `infra/envs/test/scaling.tf`). They stay on Fargate Spot ([0014](0014-fargate-spot.md)).
- The scaling alarms of [0004](0004-whisper-and-judge-requests-over-sqs.md) stay: jobs waiting add a task, up to 2;
  15 minutes without jobs take the service back to 1.
- This is for now, while test is being made to work. Going back to 0 needs a faster cold start (for example shorter
  prompts or a faster judge) and is a new decision.

## Consequences

- A game no longer waits for a cold worker, except after a deploy or a Spot interruption, when the new task warms up
  for about 15 minutes.
- Test costs more: one 4 vCPU / 16 GB judge and one 4 vCPU / 8 GB Whisper task around the clock, about $75 a month
  on Fargate Spot (est.), on top of [0009](0009-test-environment.md)'s app task.
- The warm-up job the app sends when a game opens has little left to do; it stays, as it starts a task again if Spot
  stopped one.
