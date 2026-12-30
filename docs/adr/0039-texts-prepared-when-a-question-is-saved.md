# 0039. A question's texts are prepared when it is saved, and a backfill prepares the rest

- Status: Accepted
- Date: 2026-12-29
- Discussion: https://github.com/katlasik/mnemozyne/issues/115

## Context

Under [0022](0022-speech-text-prepared-before-the-game.md) a round's spoken texts are prepared when the round is picked.
A question that is new, edited or never played then costs about 3 LLM calls of 5–30 s each while the player waits:
the game starts only once its first question is prepared ([0025](0025-game-starts-when-its-first-question-is-prepared.md)),
and on top of the judge's cold start ([0037](0037-game-waits-for-the-judge.md)). The results are kept in the text
cache for good ([0008](0008-cached-llm-text-in-dynamodb.md)), keyed by model, prompt and schema, so only the timing
is wrong.

## Decision

This amends 0022: **texts are also prepared before a round is picked.**

- **Saving a question** (adding or editing it on the questions page) queues its texts in the same background queue,
  behind any round's texts. The judge worker prepares them, as it does a round's
  ([0038](0038-judge-on-an-on-demand-16-vcpu-fargate-task.md)).
- **A backfill** queues every question behind everything else, and the background task takes one only when nothing
  else waits. A question whose texts are in the cache costs only cache reads. Verdicts still go first, as in 0022.
- The backfill runs:
  - **once when the app starts with a model or prompts not backfilled yet**: when every question was prepared, the
    app writes a marker to the text cache whose key changes with the model, the prompts and the schemas, like every
    prepared text's key. A start that finds the marker does nothing; a backfill where the LLM failed on any question
    writes none, so the next start tries again;
  - **after an import**, which can add or change many questions at once;
  - **by hand**: `POST /api/admin/questions/prepare` (needs a login).
- **Preparation when a round is picked stays** as the fallback for what is not cached yet. A round's question that
  waits in the backfill moves ahead with the round.

## Consequences

- A game mostly finds its texts in the cache, so the start screen waits only for the judge, and during a game the
  judge does verdicts and an uncached correct-answer sentence.
- Saving a question and the backfill send jobs to the judge queue, so they start the on-demand Fargate judge
  ([0038](0038-judge-on-an-on-demand-16-vcpu-fargate-task.md)): a cold start and 15 idle minutes per editing session
  (edits in one session share one start), and one after deploying a new model or prompt.
- The backfill lives in the app's memory like the rest of the queue: if the app stops halfway, the next start begins
  again (cached questions are then only read).
- With several app tasks, each one starting with a new model or prompt backfills; the second mostly reads the cache.
