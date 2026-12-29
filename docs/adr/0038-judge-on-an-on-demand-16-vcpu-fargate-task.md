# 0038. The judge runs on a 16 vCPU Fargate task that starts on demand

- Status: Accepted
- Date: 2026-12-29
- Discussion: https://github.com/katlasik/mnemozyne/issues/113
- Supersedes: [0036](0036-judge-on-a-spot-gpu-instance-that-stops-when-idle.md)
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

The account's Fargate vCPU quota is 30 on Fargate Spot and a separate 30 on on-demand Fargate. With everything on Spot
([0014](0014-fargate-spot.md)), the app (1), Piper (1), Whisper (8) and the prepare worker (4) already take 14 vCPU,
so the 16 vCPU judge fills the Spot quota exactly: a second Whisper or prepare task, or a deploy (which starts the new
task before stopping the old one), could then not start.

## Decision

- **The judge runs on Fargate Spot with 16 vCPU / 32 GB**, the `arm64` judge image as before
  ([0017](0017-judge-model-bielik-in-the-image.md)). Ollama uses all 16 vCPU without a setting.
- **Only the judge stays on Fargate Spot.** The app, Piper, Whisper and the prepare worker move to on-demand Fargate
  (the `FARGATE` capacity provider, now also the cluster's default), which amends [0014](0014-fargate-spot.md): 14
  vCPU always on, 26 with both workers scaled out, under the on-demand quota of 30. The judge alone uses 16 of the 30
  Spot vCPU.
- **A judge deploy stops the old task first** (minimum healthy 0 %, maximum 100 %), since a second judge next to the
  running one would need 32 Spot vCPU. There is at most one judge anyway. The other services keep starting the new
  task before stopping the old one.
- **It starts on demand.** The judge service scales between **0 and 1** tasks (this replaces
  [0020](0020-workers-always-on.md) for the judge; Whisper and the prepare worker keep one task running and go up to 2).
  The game's warm-up job waits on `judge-jobs`, the alarm for waiting jobs starts the task, and the game waits until
  the judge answers the warm-up ([0037](0037-game-waits-for-the-judge.md)). The idle alarm of
  [0004](0004-whisper-and-judge-requests-over-sqs.md) takes it back to 0 after 15 minutes without a judge job.
- **The GPU path goes:** the `judge_on_gpu` switch and `gpu.tf`, the `judge-gpu` service, image and ECR repository,
  the AMI workflow and its Packer template, the `github-ami` role and the `/mnemozyne/judge-ami-id` parameter. The
  judge image is built only for `arm64` again.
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
- The services fit the quotas: at most 26 of 30 on-demand vCPU and 16 of 30 Spot vCPU. A deploy while nothing is
  scaled out briefly runs both copies of every on-demand task (28 vCPU); while Whisper is scaled out, its new tasks
  may wait for the old ones to stop.
- The app, Piper, Whisper and the prepare worker cost about three times as much per hour on on-demand Fargate
  (Spot is about 70% cheaper, [0014](0014-fargate-spot.md)), but Spot no longer stops them.
- A deploy while the judge runs leaves no judge until the new task has gone through a cold start; answers wait in
  `judge-jobs` meanwhile.
- Spot can stop the task with 2 minutes' notice. A job in hand goes back to SQS after its visibility timeout and waits
  for the next task.
- No second CPU architecture and no machine image to keep up to date.
