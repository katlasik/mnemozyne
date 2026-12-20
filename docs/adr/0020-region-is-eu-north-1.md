# 0020. Region is eu-north-1

- Status: Accepted
- Date: 2026-12-20
- Discussion: https://github.com/katlasik/mnemozyne/pull/13
- Amends: [0003](0003-ecs-fargate-scale-to-zero.md) (region `eu-central-1`)

## Context

0003 named `eu-central-1`. The free-plan AWS account is an AWS-managed project whose service control policies lock it to its home region, `eu-north-1`, and that cannot be changed. Prices quoted in 0003 were for `eu-central-1` and are unverified for `eu-north-1`.

## Decision

We will run everything in `eu-north-1`. Where 0003 says `eu-central-1`, read `eu-north-1`.

## Consequences

- The bootstrap script and README use `eu-north-1`.
- The ~$35–50/month estimate in 0003 is not priced for `eu-north-1` and must be rechecked.
- Other docs that still name `eu-central-1` are updated separately.
