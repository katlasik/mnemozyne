# 0008. Judge answers with a small local model in Ollama

- Status: Accepted (part of issue #1, decision 1)
- Date: 2026-12-19
- Discussion: https://github.com/katlasik/mnemozyne/issues/1

## Context

Each answer needs a judging call ([0002](0002-llm-does-all-text-processing.md)). Hosted APIs were considered: Groq's free tier (10 requests/min, 100/day) is too small for ~40 calls per game. A paid hosted API costs cents per month at current volume but sends answers outside AWS.

## Options

1. **Small model in Ollama inside AWS** (judge worker, [0004](0004-whisper-and-judge-requests-over-sqs.md)): nothing leaves AWS; CPU inference takes ~1–3 s per answer (est.).
2. **Paid hosted OpenAI-compatible API**: faster, cheaper compute, data leaves AWS. Still possible via `OpenAiJudge` ([0006](0006-external-services-behind-traits.md)).

Recommended: 1, with 2 kept as a configuration option.

## Decision

We will judge with a small model in Ollama, running as the judge worker inside AWS (option 1). `OpenAiJudge` stays available as a configuration option for other deployments.

## Consequences

- The judge model is baked into the worker image; model choice is a separate, later decision.
