# 0030. A separate worker prepares spoken text; the judge worker only judges

- Status: Superseded by [0038](0038-judge-on-an-on-demand-16-vcpu-fargate-task.md)
- Date: 2026-12-27
- Discussion: https://github.com/katlasik/mnemozyne/issues/95
- Refines: [0022](0022-speech-text-prepared-before-the-game.md), [0026](0026-judge-worker-answers-two-jobs-at-once.md)
- Amends: [0020](0020-workers-always-on.md)

## Context

On test a verdict took ~11 s once it reached the judge worker, ~7 s of it reading the ~1950-token judge prompt (#95).
The prompt's first ~1900 tokens never change, and Ollama can reuse what a slot has already read of a prompt, but on
test it almost never did:

- Ollama 0.40 runs llama.cpp with 3 slots and no prompt sharing between them. A new job takes the idle slot whose
  cached prompt matches best, or the least recently used one when none matches. Speech and fact prompts share almost
  nothing with the judge prompt, so the slot holding it is overwritten as soon as it is the oldest idle one.
- An overwritten slot goes to a RAM prompt cache of 24,576 tokens, and each speech prompt (~4,770 tokens) is an entry
  of its own: about five speech jobs push the judge prompt out of it as well.
- The same worker prepares the round's spoken texts ([0022](0022-speech-text-prepared-before-the-game.md)): 691
  speech and fact jobs against 17 verdicts in one day of testing. Several run between two verdicts.

A verdict that runs next to a speech job also generates about 2× slower, as both share the 4 vCPUs.

Ollama doesn't pass on the llama.cpp options that would help (a unified KV cache, a larger prompt cache).

## Decision

- **A second LLM worker, `prepare`, makes everything the app prepares in the background** (spoken forms and the
  correct-answer sentence, `prepare.rs`). It has its own job queue (`prepare-jobs`, `PREPARE_JOBS_URL`) and service,
  runs the same `judge` image (Ollama and Bielik, [0017](0017-judge-model-bielik-in-the-image.md)) with
  `WORKER=prepare`, and is sized like the judge worker (4 vCPU / 16 GB). Like the other workers it keeps one task
  running all the time and scales up to 2 on its queue ([0020](0020-workers-always-on.md)).
- **The judge worker keeps what a player waits for**: verdicts, the correct-answer sentence when it isn't cached yet,
  and the questions page's suggestions. So its slots hold only a few prompts, and the judge prompt keeps one.
- **Each worker reads at start only the prompts it serves**: the judge worker the judge and fact prompts, the prepare
  worker the fact and speech prompts.
- **With its own worker, preparation no longer waits for verdicts.** The hold-back of 0022 stays where the LLM is
  shared, on one machine. Without `PREPARE_JOBS_URL` the app sends background jobs to the judge worker, as before.
- **The judge image passes on llama.cpp's slot lines** (which slot a job took and how many prompt tokens it reused),
  so the logs show whether a prompt was cached instead of leaving it to be inferred from prefill times.

## Consequences

- A verdict reads only the ~60 tokens after the judge prompt's fixed part when its slot still holds it: an expected
  ~3–5 s instead of ~11 s, most of it generation, and it no longer shares its CPUs with speech rewrites.
- Speech and fact prompts keep their slots on the prepare worker, which only ever reads those two.
- Test costs more: a third always-on task of 4 vCPU / 16 GB, about $35 a month more on Fargate Spot (est.).
- A deploy that changes the backend restarts both LLM workers, and each reads its prompts again before taking jobs.
- The questions page's suggestions still share the judge worker; used during a game, one can take a slot from the
  fact prompt, but not from the judge prompt as long as verdicts keep it the most recently used.
