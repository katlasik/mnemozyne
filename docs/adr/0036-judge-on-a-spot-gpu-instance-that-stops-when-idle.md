# 0036. The judge runs on a Spot GPU instance that stops when idle

- Status: Superseded by [0038](0038-judge-on-an-on-demand-16-vcpu-fargate-task.md)
- Date: 2026-12-29
- Discussion: https://github.com/katlasik/mnemozyne/issues/95

## Context

After [0032](0032-whisper-worker-on-8-vcpu.md), a correct answer takes 11–12 s from the end of recording to the
verdict on test, and about 70% of that is the verdict: Bielik 4.5B `Q8_0` on 4 vCPU reads the last 60–80 tokens of
the prompt in 6–7.6 s and writes the 12–13 tokens of the reply in ~1.3 s. On a CPU, reading the prompt is limited
by compute, so a bigger Fargate task would at best halve it. Fargate has no GPUs.

The maintainer weighed a SageMaker endpoint against a GPU EC2 instance that runs only while there are games, and
chose EC2: the judge worker, Ollama, SQS and the log lines stay as they are, only the machine under the worker
changes, and a stopped instance costs only its disk. The maintainer chose Spot, accepts a wait of a few minutes for
the first game after a pause, and wants the Fargate judge off.

ASG warm pools (instances set up once, then stopped) don't support Spot, so every start launches a fresh instance.
Pulling the ~5 GB judge image on each launch would add 1–2 minutes, so the image comes with the machine image.

## Decision

- **The judge service runs on ECS on EC2**, on an Auto Scaling group of **Spot GPU instances, min 0 / max 1**,
  registered as an ECS capacity provider with managed scaling: when the service wants a task, the group launches an
  instance; when it wants none, the group terminates it. `g4dn.xlarge` (1× T4 16 GB, 4 vCPU / 16 GB) comes first;
  `g4dn.2xlarge` and `g5.xlarge` are fallbacks when Spot has no capacity for it.
- **The task reserves the GPU** (`resourceRequirements: GPU`) and uses `bridge` networking, so it reaches SQS and
  ECR through the instance's public address, like the Fargate tasks do through theirs (tasks in `awsvpc` mode on
  EC2 get no public address). The instance sits in the public subnets with a security group that accepts nothing
  inbound.
- **The judge image is built for `amd64` too.** GPU instances with Spot capacity in eu-north-1 are x86; the
  prepare worker keeps running the `arm64` image on Fargate ([0030](0030-separate-worker-for-speech-preparation.md)).
- **CI builds the machine image (AMI)**: the ECS GPU-optimized Amazon Linux AMI with the judge image already pulled.
  The launch template takes the newest one from an SSM parameter that the build writes. The ECS agent prefers
  cached images, and a deploy's new judge tag shares every layer but the worker binary with the pulled one, so a
  launch downloads only that layer. The AMI is rebuilt when the judge image's base (Ollama or the model) changes,
  and weekly for security updates.
- **The app starts the judge.** When a game opens, next to the warm-up job of
  [0025](0025-game-starts-when-its-first-question-is-prepared.md), and whenever it sends a judge job, the app sets the
  judge service's desired count to 1 if it is 0 (task role: `ecs:UpdateService` on that service). The game shows
  "preparing" until the first question is ready, as it does today.
- **It stops when idle.** The judge service's minimum is 0, not 1 (this replaces
  [0020](0020-workers-always-on.md) for the judge). The idle alarm of [0004](0004-whisper-and-judge-requests-over-sqs.md)
  stays at 15 minutes without a judge job, then the service goes to 0 and the instance is terminated. Its maximum is
  1 task.
- **The Fargate judge is off.** A Terraform variable switches the judge back to Fargate Spot
  ([0014](0014-fargate-spot.md), [0020](0020-workers-always-on.md)), for comparison or if the GPU path fails.
- Whisper and the prepare worker stay on Fargate for now. Moving them onto the same instance is a later decision.

## Consequences

- A verdict should take well under a second of prompt reading on the GPU instead of 6–7.6 s on CPU (to be measured
  on test with the `job` and `answer` lines).
- The first game after 15 minutes without one waits for a launch: about 1–2 min to boot and join the cluster, the
  worker binary layer, and 20–40 s to load the model into VRAM (est., to be measured). Requests to the judge, such
  as the questions page's suggestions, wait the same way.
- Cost: Spot `g4dn.xlarge` in eu-north-1 is about $0.18/h (~$0.003/min, prices of 2026-12-29), only while it runs,
  plus the always-on Fargate judge (~$135/month, est.) goes away. Each AMI keeps a ~50 GB snapshot (~$2–3/month);
  old ones are deleted when a new one is built.
- Spot can take the instance back with 2 minutes' notice. A job in hand goes back to SQS after its visibility
  timeout and waits for the next instance. When Spot has no capacity for any of the three types, games wait.
- The account needs Spot quota for G instances in eu-north-1 ("All G and VT Spot Instance Requests"): at least 4
  vCPU, 8 for the `g4dn.2xlarge` fallback.
- The hourly smoke test ([0029](0029-smoke-test-in-github-actions.md)) sends a verdict, so on weekdays it starts the
  instance when it is down and keeps it up for 15 minutes after. Its time limit for that verdict has to allow a cold
  start.
- Two CPU architectures to build, and a machine image to keep up to date.
