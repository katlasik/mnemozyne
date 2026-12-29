# 0038. The judge runs on a 16 vCPU Fargate task that starts on demand

- Status: Accepted
- Date: 2026-12-29
- Discussion: https://github.com/katlasik/mnemozyne/issues/113
- Supersedes: [0036](0036-judge-on-a-spot-gpu-instance-that-stops-when-idle.md),
  [0030](0030-separate-worker-for-speech-preparation.md)
- Amends: [0014](0014-fargate-spot.md), [0020](0020-workers-always-on.md), [0037](0037-game-waits-for-the-judge.md)

## Context

[0036](0036-judge-on-a-spot-gpu-instance-that-stops-when-idle.md) moved the judge onto a Spot GPU instance to cut the
6–7.6 s it takes Bielik 4.5B `Q8_0` on 4 vCPU to read a prompt. That can't run on this AWS account: it is on the Free
plan, which can't be upgraded and lets EC2 launch only `t3`/`t4g` micro and small, `c7i-flex.large` and
`m7i-flex.large`. None has a GPU, and all are smaller than the Fargate judge. The AMI build failed with
`InvalidParameterCombination: The specified instance type is not eligible for Free Tier`. Fargate works.

On a CPU, reading the prompt is limited by compute, so more vCPUs shorten it. Ollama already runs one thread per vCPU
of its task (the judge's log shows `n_threads = 4 / 4` on 4 vCPU). 16 vCPU is Fargate's largest size, and 32 GB is the
least memory it allows with it. Kept running all the time like [0020](0020-workers-always-on.md)'s judge, such a task
would cost four times as much, so it runs only while there are games, as 0036 planned for the GPU instance.

The account's Fargate Spot quota is 30 vCPU, and the credits left can't pay for on-demand Fargate running all the
time. With the app (1 vCPU), Piper (1), Whisper (8) and the prepare worker of
[0030](0030-separate-worker-for-speech-preparation.md) (4) always on, the judge (16) would take exactly 30: a second
Whisper task, or a deploy, which starts the new tasks before it stops the old ones, couldn't launch.

## Decision

- **The judge runs on Fargate Spot with 16 vCPU / 32 GB**, the `arm64` judge image as before
  ([0014](0014-fargate-spot.md), [0017](0017-judge-model-bielik-in-the-image.md)). Ollama uses all 16 vCPU without a
  setting.
- **No prepare worker** (this supersedes [0030](0030-separate-worker-for-speech-preparation.md)): the judge worker on
  16 vCPU makes everything the app prepares again. The background jobs go to `judge-jobs`, the worker reads the judge,
  fact and speech prompts at start, and preparing waits while a verdict does, as in
  [0022](0022-speech-text-prepared-before-the-game.md). `WORKER=prepare`, `PREPARE_JOBS_URL` and the prepare service,
  queue, alarms and log group go.
- **It starts on demand.** The judge service scales between **0 and 1** tasks (this replaces
  [0020](0020-workers-always-on.md) for the judge; Whisper keeps one task running).
  The game's warm-up job waits on `judge-jobs`, the alarm for waiting jobs starts the task, and the game waits until
  the judge answers the warm-up ([0037](0037-game-waits-for-the-judge.md)). The idle alarm of
  [0004](0004-whisper-and-judge-requests-over-sqs.md) takes it back to 0 after 15 minutes without a judge job.
- **The GPU path goes:** the `judge_on_gpu` switch and `gpu.tf`, the `judge-gpu` service, image and ECR repository,
  the AMI workflow and its Packer template, the `github-ami` role and the `/mnemozyne/judge-ami-id` parameter. The
  judge image is built only for `arm64` again.
- **Everything stays on Fargate Spot, within its 30 vCPU quota** ([0014](0014-fargate-spot.md)): the app, Piper and
  Whisper take 10 vCPU all the time, 26 with the judge. So **Whisper runs at most one task** (min 1, max 1), and the
  **Whisper and judge services deploy with a minimum healthy of 0 % and a maximum of 100 %**: a deploy stops the old
  task before it starts the new one. The app and Piper keep the rolling update, so a deploy while a game runs peaks at
  28 vCPU.
- This amends 0037 only where it names the GPU instance: what the game waits for after a pause is the judge's Fargate
  task, and everything else in 0037 holds.

## Consequences

- Reading a prompt should take about a quarter of the 6–7.6 s on 4 vCPU, if it scales with the cores (to be measured
  on test with the `job` and `answer` lines, as in #95).
- The first game after 15 minutes without one waits for a cold start: the warm-up reaching the SQS metrics (1–3 min),
  the alarm, Spot capacity and pulling the ~5 GB image (about 5 min on 4 vCPU in [0020](0020-workers-always-on.md),
  which more vCPUs don't shorten), then the worker reading its prompts, which took ~2.5 min on 4 vCPU (to be measured).
  The questions page's suggestions wait the same way.
- Cost: a 16 vCPU / 32 GB task costs about four times the 4 vCPU / 16 GB judge per hour, but only while there are games
  and for 15 minutes after, instead of around the clock (est., prices not checked for `eu-north-1`).
- The hourly smoke test ([0029](0029-smoke-test-in-github-actions.md)) sends a verdict, so on weekdays it starts the
  judge when it is down and keeps it up for 15 minutes after.
- At 26–28 of the 30 vCPU there is no room for a second Whisper or judge task. Recordings queue for the one Whisper
  worker when several players answer at once, and a deploy restarts Whisper with a gap of a few minutes (its image
  pull and model load), the judge with a full cold start while a game runs. Raising the quota would allow more.
- Without the prepare worker the speech and fact prompts share the judge worker's 3 slots again and can push the judge
  prompt out of its cache, the problem 0030 solved: a verdict then reads the whole ~1950-token prompt. On 16 vCPU that
  should take about a quarter of the ~7 s it took on 4 (to be measured with the slot lines 0030 added to the log). A
  verdict also shares the CPUs with a speech rewrite again.
- Test no longer pays for the always-on 4 vCPU / 16 GB prepare task.
- Spot can stop the task with 2 minutes' notice. A job in hand goes back to SQS after its visibility timeout and waits
  for the next task.
- No second CPU architecture and no machine image to keep up to date.
