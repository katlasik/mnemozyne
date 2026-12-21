# 0007. Judge answers with a small local model in Ollama

- Status: Accepted
- Date: 2026-12-19, compressed 2026-12-21
- Discussion: https://github.com/katlasik/mnemozyne/issues/1

## Context

Each answer needs a judging call ([0002](0002-llm-does-all-text-processing.md)), and the same model also writes the
spoken form of lines and the correct-answer sentences. Groq's free tier (10 requests a minute, 100 a day) is too
small for about 40 calls per game. A paid hosted API would cost cents a month, but sends answers outside AWS.

## Options

1. A small model in Ollama inside AWS: nothing leaves AWS; CPU inference takes about 1–3 s per answer (est.).
2. A paid hosted OpenAI-compatible API: faster, data leaves AWS.

## Decision

- On AWS the LLM is a small model in **Ollama**, in the judge worker: Ollama and the worker in one container, the
  model baked into the image ([0004](0004-whisper-and-judge-requests-over-sqs.md)).
- Which model is still to be chosen; the judge image isn't built until it is.
- A hosted OpenAI-compatible API stays available as a setting for other deployments
  ([0005](0005-external-services-behind-traits.md)).

## Consequences

- Answers and transcripts stay inside AWS.
- The model choice is a separate decision; a bigger model means a bigger, slower-starting worker.
