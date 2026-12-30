# 0043. The judge worker keeps 3 llama.cpp slots; the slow warm-up came with the host, not the 4th slot

- Status: Accepted
- Date: 2026-12-30
- Discussion: https://github.com/katlasik/mnemozyne/issues/122
- Supersedes: [0042](0042-judge-worker-keeps-three-llama-slots.md)
- Amends: [0041](0041-judge-worker-runs-one-background-job-at-a-time.md)

## Context

[0042](0042-judge-worker-keeps-three-llama-slots.md) went back from 4 llama.cpp slots to 3 because the warm-up had
grown from 57 s to 172 s after the 4th slot came in. That reason turned out wrong. With 3 slots again, and a
llama-server command line identical to the fast starts (`-c 24576 -np 3`, same Ollama version and config), the
warm-up still took 145 s (11:08 on 2026-12-30) and 156 s (11:53):

| Task start | Slots | Host memory (`inference compute`) | Speech prompt, per 1024-token chunk | `prompts read in` |
|---|---|---|---|---|
| 08:34, 09:39 | 3 | 61.4 GiB | 8 / 10 / 11 / 13 s | 57 s |
| 10:24, 10:39 | 4 | 61.7 GiB | 13 / 26 / 38 / 50 s | 144–172 s |
| 11:08, 11:53 | 3 | 61.7 GiB | 11 / 21 / 33 / 42 s | 145–156 s |

Every slow start ran on a host reporting a different total memory than the fast ones, whatever the slot count. The
judge runs on ARM64 Fargate, which gives no choice of Graviton generation, so the two kinds of host are most likely
Graviton 2 and a newer one, and on the slow kind prefill slows down as the context grows. The logs did not name the
CPU, so this is a strong correlation, not yet a proof.

## Decision

- **Ollama keeps 3 slots** (`OLLAMA_NUM_PARALLEL=3`): the judge, fact and speech prompts. On the evidence we have, the
  4th slot did not slow the warm-up, but 3 slots cost nothing either.
- **The worker reads the judge prompt again after every job that is neither a verdict nor a background job** (a
  correct-answer sentence, a suggestion), one at a time, in the background, as 0042 decided. With the judge prompt still in
  its slot this costs about a second and makes that slot the newest, so the next such prompt takes another one. If it
  was pushed out, it is back about 20 s later. Background jobs never trigger it: they run one at a time and always
  find their own slot ([0041](0041-judge-worker-runs-one-background-job-at-a-time.md)).
- **The judge logs its CPU at start**: the `Features` and `CPU part` lines of `/proc/cpuinfo` and `lscpu`'s vendor
  and model name, before Ollama starts. So each fast or slow warm-up can be matched to the host it ran on.

## Consequences

- The warm-up takes ~1 minute or ~2.5 minutes depending on the host Fargate picks. Once the CPU lines confirm which
  host is slow, we decide separately whether the judge's llama.cpp build can use the newer cores' features, or what
  else would make the slow hosts acceptable.
- A suggestion or a correct-answer sentence can still push the judge prompt out. A verdict within the ~20 s it takes
  to read it again reads its prompt uncached (or waits for the re-read's slot).
- Up to 4 requests can reach Ollama at once (2 jobs, 1 background job, 1 re-read) for 3 slots, so one may wait in
  Ollama for a slot, usually about a second.
- A prompt family added later still needs its own slot or the re-read (0041).
