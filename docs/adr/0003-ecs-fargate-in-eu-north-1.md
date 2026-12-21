# 0003. Run on ECS Fargate (ARM) in eu-north-1, with Whisper and the judge scaling to zero

- Status: Accepted
- Date: 2026-12-19, compressed 2026-12-21
- Discussion: https://github.com/katlasik/mnemozyne/issues/1

## Context

The first plan ran everything on one always-on EC2 `c7i.xlarge` (Whisper and Ollama on its CPU): about $200 a month,
most of it for an idle machine. People play a few hours a day at most, and only speech-to-text and judging need much
CPU; the rest of the app is light.

The AWS account is on the free plan, which AWS locks to its home region, `eu-north-1`, through service control
policies; other regions are denied.

## Options

1. Always-on EC2: simple, about $200 a month.
2. ECS Fargate on ARM: a small always-on app service, and Whisper and the judge as separate services that run only
   while there is work. Recommended.

## Decision

- We run on **ECS Fargate on ARM (Graviton)** in **`eu-north-1`**.
- The **app** is one always-on service. **Whisper** and the **judge** are separate worker services that scale between
  0 and N tasks on the length of their job queues ([0004](0004-whisper-and-judge-requests-over-sqs.md)).
- All images are built for `linux/arm64` and kept in ECR.

## Consequences

- Cost follows play time; idle workers cost nothing.
- The first game after a quiet period waits for workers to start (about 2–3 minutes, est.); a warm-up job sent when a
  game opens overlaps most of it with the start screen.
- More services and images to run than with one machine.
- Prices are estimates and not checked for `eu-north-1`. The free plan may refuse some services or sizes (for example
  Fargate with 4 vCPU); if the first apply hits such a limit, the account moves to the paid plan.
