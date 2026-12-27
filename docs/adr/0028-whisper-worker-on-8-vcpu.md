# 0028. The Whisper worker runs on 8 vCPU and uses all of them

- Status: Accepted
- Date: 2026-12-27
- Discussion: https://github.com/katlasik/mnemozyne/issues/68
- Amends: [0006](0006-whisper-on-the-server.md)

## Context

[0006](0006-whisper-on-the-server.md) gave the Whisper worker 4 vCPU, to be measured after launch. The answer lines of
[0027](0027-structured-logging-and-request-tracing.md) measured it: on test every spoken answer spends about 26 s in
Whisper (the job waits 0.02 s in the queue, then runs 26 s), so the verdict starts only when the app is already giving
up after 27 s, under API Gateway's 30 s limit. Answers can't be judged at all.

Locally, on 4 x86 cores with Piper-spoken answers, a transcription takes 34 s, and greedy decoding takes as long as beam
search: the encoder takes all of the time, because it always encodes Whisper's full 30 s window, however short the clip.
Two other ways to speed it up made it worse:

- encoding only as much of the window as the clip needs is 2–5 times faster, but words get misspelled or repeated
  ("Śnieżka Śnieżka Śnieżka"), even with a 15 s window (the longest recording the app accepts)
- flash attention is about 10% slower on the CPU

whisper.cpp also uses at most 4 threads unless told how many, so a bigger task alone would not help.

## Decision

This amends 0006's size: **the Whisper worker runs on 8 vCPU / 16 GB** (16 GB is Fargate's smallest memory for
8 vCPU), and **Whisper uses as many threads as the task has cores**. The model and the full 30 s window stay.

## Consequences

- The encoder scales with the cores, so a transcription should take about 13 s instead of 26 s (est.). A verdict
  (about 8 s next to a speech rewrite, [0026](0026-judge-worker-answers-two-jobs-at-once.md)) then fits within the 27 s.
- Test costs about $30 a month more (est., twice the Whisper task of [0020](0020-workers-always-on.md)).
- If answers are still too slow, the next steps are 16 vCPU (`cpu = 16384`, which needs `memory = 32768`) or a smaller
  model, which is worse at Polish.
