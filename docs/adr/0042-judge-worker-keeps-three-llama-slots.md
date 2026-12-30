# 0042. The judge worker keeps 3 llama.cpp slots and reads the judge prompt again after every other foreground job

- Status: Superseded by [0043](0043-judge-keeps-three-slots-slow-prefill-came-with-the-host.md)
- Date: 2026-12-30
- Discussion: https://github.com/katlasik/mnemozyne/issues/122
- Amends: [0041](0041-judge-worker-runs-one-background-job-at-a-time.md)

## Context

[0041](0041-judge-worker-runs-one-background-job-at-a-time.md) gave Ollama a 4th llama.cpp slot
(`OLLAMA_NUM_PARALLEL=4`) for the questions page's suggestions. On test, the worker's warm-up then took 172 s (10:24
on 2026-12-30, and the 10:39 task was as slow) instead of 57 s (08:34 and 09:39) on the same 16 vCPU task. Ollama
started llama-server with the same arguments except `-c 32768 -np 4` instead of `-c 24576 -np 3`. No job ran during
the warm-up. Reading the speech prompt (~4740 tokens) took 2 min 40 s instead of 53 s, and each 1024-token chunk took
longer than the one before:

| Slots | 1st chunk | 2nd | 3rd | 4th |
|---|---|---|---|---|
| 3 | 8 s | 10 s | 11 s | 13 s |
| 4 | 13 s | 26 s | 38 s | 50 s |

A game waits for the warm-up after a cold start ([0037](0037-game-waits-for-the-judge.md)), so the 4th slot added
about 2 minutes to it, and every prompt read uncached costs up to 3 times as long. We did not find out why
llama.cpp gets slower with the bigger context; 3 slots were fast on every task before.

With 3 slots, a prompt whose own slot is busy, or that shares nothing with what the slots hold, takes the least
recently used free slot. That can be the judge prompt's (slot 0): a suggestion, and also the correct-answer sentence
of a wrong answer that runs while a background job holds the fact slot.

## Decision

- **Ollama keeps 3 slots** (`OLLAMA_NUM_PARALLEL=3`): the judge, fact and speech prompts.
- **The worker reads the judge prompt again after every job that is neither a verdict nor a background job** (a
  correct-answer sentence, a suggestion), one read at a time, in the background. With the judge prompt still in its
  slot this costs about a second and makes that slot the newest, so the next such prompt takes another slot. If it
  was pushed out, it is back about 20 s later.
- Background jobs never trigger the re-read: they run one at a time and always find their own slot (0041).

## Consequences

- A cold start is back to ~1 minute of warm-up.
- A suggestion or a correct-answer sentence can still push the judge prompt out. A verdict within the ~20 s it takes
  to read it again reads its prompt uncached (or waits for the re-read's slot). This needs a wrong answer during the
  backfill, or the questions page while a game runs.
- Up to 4 requests can reach Ollama at once (2 jobs, 1 background job, 1 re-read) for 3 slots, so one may wait in
  Ollama for a slot, usually about a second.
- A prompt family added later still needs its own slot or the re-read (0041).
