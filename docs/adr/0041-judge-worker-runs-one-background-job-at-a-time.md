# 0041. The judge worker runs one background job at a time, and keeps the judge prompt's slot

- Status: Accepted
- Date: 2026-12-30
- Discussion: https://github.com/katlasik/mnemozyne/issues/122
- Amends: [0026](0026-judge-worker-answers-two-jobs-at-once.md), [0038](0038-judge-on-an-on-demand-16-vcpu-fargate-task.md)

## Context

Since [0038](0038-judge-on-an-on-demand-16-vcpu-fargate-task.md) the background jobs (the spoken texts and
correct-answer sentences the app prepares, and the [0039](0039-texts-prepared-when-a-question-is-saved.md) backfill)
share the judge worker's llama.cpp slots with verdicts. The worker's warm-up puts the judge prompt (~1950 tokens) in
slot 0, the fact prompt in slot 1 and the speech prompt in slot 2. A prompt goes to the slot that shares the longest
beginning with it, and a prompt that shares little with any slot goes to the least recently used free one.

Each app task sends one background job at a time, but jobs from more than one app task (left in the queue by the one
before a restart, or during a deploy) reached the worker two at a time. Slot 2 was busy, so the second speech prompt
got slot 0 and overwrote the judge prompt. Speech prompts then matched slot 0 best and kept landing there, and a
verdict would have read its whole prompt again: ~20 s at the measured ~90 tokens/s instead of ~1 s (#113, on test on
2026-12-30).

The questions page's suggestions (tags, check, rephrase) can do the same: their prompts share only their first tag
with the others, so they take the least recently used free slot, and while the backfill keeps slots 1 and 2 busy that
is slot 0 whenever no verdict ran more recently. A 4th slot alone does not help: once a suggestion holds it, the next
suggestion of another kind again takes the least recently used of the other three.

## Decision

- **The app marks its preparation jobs as background jobs**, and **the judge worker runs at most one of them at a
  time**, next to the 2 jobs at once of [0026](0026-judge-worker-answers-two-jobs-at-once.md). The verdicts, the
  correct-answer sentence of a wrong answer that isn't cached yet and the questions page's suggestions keep both of
  those slots. A slot that takes a background job hands it over to the background lane and takes its next job at once.
  A background job waits for its turn in hand. Once 4 are in hand, a slot that takes one more waits for its turn with
  it, so none waits past the queue's visibility timeout. Each app task sends one at a time, so this happens only with
  leftovers from several earlier tasks. A job from a server older than this is not a background job.
- **Ollama gets a 4th slot** (`OLLAMA_NUM_PARALLEL=4`) for the suggestions, and **after a job with a prompt it didn't
  read at start, the worker reads the judge prompt again** in the background, one read at a time. With the judge prompt
  still in its slot, this costs about a second and makes that slot newer than the one the suggestion took, so the next
  suggestion takes that one. If two suggestions at once did push it out, it is back before the next verdict.
- On the worker's job line, a background job has the slot after the 2 slots (`slot` 2).

## Consequences

- A background prompt always finds its own slot, and only a verdict or the warm-up selects the slot holding the judge
  prompt, so a verdict reuses its ~1900 cached tokens. To be checked on test with llama-server's slot lines after a
  restart with queued background jobs.
- Background jobs from several app tasks wait for each other on the worker instead of running side by side: a
  backfill after a deploy is no faster than one app task's.
- After a suggestion, the worker spends about a second re-reading the judge prompt, and ~20 s if it was pushed out
  (about a quarter of a vCPU-minute on the 16 vCPU task). Suggestions are rare.
- A 4th slot costs one more 8192-token context in memory, well within the 32 GB task.
- A prompt family added later (a new job kind) needs its own slot or the same re-read, or it can push the judge
  prompt out again.
