# 0017. Judge with Bielik 4.5B, baked into the judge image

- Status: Accepted
- Date: 2026-12-21
- Discussion: https://github.com/katlasik/mnemozyne/issues/35
- Supersedes: [0013](0013-judge-model-qwen4-from-s3.md)
- Amends: [0007](0007-judge-with-local-model.md), [0009](0009-test-environment.md)

## Context

[0013](0013-judge-model-qwen4-from-s3.md) chose `qwen4` (35B-A3B, about 37 GB) for the judge on AWS because it was the
local default and the prompts were written against it. Too big for an image built on a GitHub runner, it was to be
kept in an S3 models bucket and copied into each judge task when it starts.

Since then the local default changed to **Bielik 4.5B v3.0** (`SpeakLeash/bielik-4.5b-v3.0-instruct:Q8_0`, about
5 GB), and the judge and speech prompts were tuned on it (#37, #38). Running `qwen4` on AWS would judge test games with
a different model than local ones.

## Options

- Bielik 4.5B baked into the judge image (chosen).
- Bielik 4.5B kept in S3, as 0013 describes, with a smaller task.
- Keep `qwen4` on AWS (8 vCPU / 60 GB, about 37 GB copied on every cold start).

## Decision

- The judge model on AWS is **the local default, Bielik 4.5B v3.0** (`Q8_0`). When the local default changes, test
  follows it.
- The model is **baked into the `judge` image** next to Ollama and the worker, as [0007](0007-judge-with-local-model.md)
  first planned. The image (about 6 GB) is built on a standard GitHub runner; the model is its own layer, so ECR skips
  it on pushes where it hasn't changed.
- There is **no models bucket** and no copy from the Ollama registry in the deploy workflow; `infra/shared` holds only
  ECR and the GitHub roles again, as in [0009](0009-test-environment.md).
- The judge task starts at **4 vCPU / 16 GB** with the default ephemeral storage. It takes jobs only once Ollama has
  loaded the model. The size is to be measured and changed if answers are slow.

## Consequences

- Test and local games are judged by the same model with the same prompts.
- A cold judge start pulls about 6 GB from ECR and loads the model (a minute or two, est.); the warm-up job when a game
  opens hides part of it.
- The judge task is much smaller than under 0013: a few cents per hour of play on Fargate Spot
  ([0014](0014-fargate-spot.md)), nothing while idle (est.).
- Changing the model means a new judge image; a much bigger model would bring back the question 0013 answered.
