# 0026. The judge worker answers two jobs at once

- Status: Accepted
- Date: 2026-12-26
- Discussion: https://github.com/katlasik/mnemozyne/issues/68

## Context

Under [0004](0004-whisper-and-judge-requests-over-sqs.md) a worker takes one job at a time. During a game the app
keeps preparing the round's spoken texts on the judge worker, one job at a time and never while a verdict waits
([0022](0022-speech-text-prepared-before-the-game.md)). A rewrite already running still has to finish first, though,
and on test's 4 vCPUs it takes 15–25 s. A verdict then arrived 35–40 s after the answer, past the 27 s the app can wait
behind API Gateway's 30 s limit, so every answer came back as "could not be judged". Ollama in the judge image already
serves up to 3 requests at once (`OLLAMA_NUM_PARALLEL=3`).

## Decision

This refines 0004 for the judge worker: **it answers up to 2 jobs at once.** Each of its 2 slots takes one job per
receive, as before. Since the app sends at most one preparation job at a time, a verdict always finds a free slot and
never waits behind a rewrite. The Whisper worker keeps one job at a time: its model is behind a lock, and a second job
in hand would only wait for it instead of going to another task.

## Consequences

- A verdict waits for Whisper and its own inference, not for a rewrite in progress.
- The two jobs share the CPUs: during an answer both a verdict and a rewrite run slower (est. ~7–10 s for a verdict
  instead of ~5 s).
- No new queue and no infrastructure change; the visibility timeout still covers each job, since each slot holds one.
- If verdicts are still too slow, the next step is a GPU for the judge, at the same job count.
