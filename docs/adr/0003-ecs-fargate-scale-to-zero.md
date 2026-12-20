# 0003. Run on AWS ECS Fargate, with Whisper and judge scaling to zero

- Status: Accepted (issue #1, decision 1)
- Date: 2026-12-19
- Discussion: https://github.com/katlasik/mnemozyne/issues/1

## Context

The first plan ran everything on one always-on EC2 `c7i.xlarge` (Whisper `large-v3-turbo` and Ollama on its CPU) plus RDS: ~$200/month, ~90% of it the instance being idle. Players use the app a few hours a day at most, and only Whisper and the judge need much CPU.

## Options

1. **Always-on EC2 + RDS** (first plan): simple, ~$200/month.
2. **ECS Fargate (ARM)**: a small always-on app service; Whisper and the judge as separate services that scale between 0 and N tasks. ~$35–50/month for a few hours of play a day (eu-north-1 list prices, unverified). Cold start ~2–3 min after idle.

Recommended: 2.

## Decision

We will run on ECS Fargate (ARM) in `eu-north-1`: a small always-on app service, with Whisper and the judge as separate worker services that scale between 0 and N tasks ([0004](0004-whisper-and-judge-requests-over-sqs.md)). The earlier EC2 drafts on `main` will be replaced.

## Consequences

- Cost follows usage; the first game after idle waits for a cold start, hidden behind a "preparing…" screen.
- More services and images to run; Whisper must move out of the app process (see [0004](0004-whisper-and-judge-requests-over-sqs.md)).
- Region: `eu-north-1` (issue #1, decision 9): the free-plan account is an AWS-managed project whose SCPs lock it to its home region, eu-north-1. Test and PR preview environments: [0013](0013-environments-and-timers.md).
