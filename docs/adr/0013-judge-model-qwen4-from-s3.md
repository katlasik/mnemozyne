# 0013. Judge with qwen4, kept in S3 instead of the image

- Status: Superseded by [0017](0017-judge-model-bielik-in-the-image.md)
- Date: 2026-12-21
- Discussion: https://github.com/katlasik/mnemozyne/issues/35
- Amends: [0007](0007-judge-with-local-model.md), [0009](0009-test-environment.md)

## Context

[0007](0007-judge-with-local-model.md) left the judge model open and planned to bake it into the judge image. Locally
the game runs with `qwen4` in Ollama, and the prompts are written against it.

In Ollama, `qwen4` comes in one size: 35B-A3B, a mixture-of-experts model with about 3B parameters active per token.
The 4-bit build is about 37 GB and needs about 48 GB of memory. An image with it inside would be about 40 GB; a
standard GitHub runner has about 14 GB of disk, so it can't build one, and every cold start would pull it from ECR.

Smaller Polish models were considered: Bielik 4.5B v3.0 (small and fast on CPU) and Bielik 11B v3.2 (the newest,
about 7 GB). Neither has been measured against `qwen4` on the game's prompts.

## Decision

- The judge model is **`qwen4`**, the same as the local default, for now. A smaller model can replace it later after
  a measurement, in a new ADR.
- The model is **not in the judge image**. The image holds Ollama and the worker only.
- The model is **kept in S3**, in a **models bucket in `infra/shared`**, in Ollama's own layout (`manifests/…`,
  `blobs/sha256-…`). It is an artifact like the images, so a later environment reuses it. This widens what
  [0009](0009-test-environment.md) puts in `infra/shared` (until now only ECR and the GitHub roles).
- **The deploy workflow keeps the bucket up to date**: before deploying the judge, it compares the model's manifest in
  the Ollama registry with the one in the bucket. If they differ, it streams the missing blobs from the registry
  straight to S3 (never to the runner's disk) and writes the manifest last, so no task sees a half-copied model. Most
  deploys only compare and move on.
- **A judge task copies the model** from the bucket into its ephemeral storage when it starts, through the VPC's S3
  gateway endpoint, and takes jobs only once Ollama has loaded it. Nothing is downloaded from the internet at run time.
- The judge task is **8 vCPU / 60 GB** with about **100 GB of ephemeral storage**; its role may only read the models
  bucket. `github-build` may write to it.

## Consequences

- Nothing large is built in CI; the image stays small.
- A cold judge start includes copying about 37 GB from S3 (a few minutes, est.) and loading the model; the warm-up
  job when a game opens hides part of it. Jobs must not expire or go to the dead-letter queue while they wait.
- The first deploy copies the whole model (tens of minutes, est.); the app, Whisper and the frontend don't wait for it.
- The judge task is large: well under $1 per hour of play on Fargate Spot ([0014](0014-fargate-spot.md)), nothing
  while idle (est.). The account's free plan may refuse this size ([0003](0003-ecs-fargate-in-eu-north-1.md)).
- Storing the model costs about $0.85 a month in S3 (est.).
