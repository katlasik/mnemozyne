# 0022. Spoken text is prepared before the game, and speech never waits for the LLM

- Status: Accepted
- Date: 2026-12-24
- Discussion: https://github.com/katlasik/mnemozyne/issues/68

## Context

Every line the game says is first rewritten by the LLM into the words to say ([0002](0002-llm-does-all-text-processing.md)),
and the rewrite is cached ([0008](0008-cached-llm-text-in-dynamodb.md)). On test the LLM is one judge worker on CPU that
takes one job at a time. A rewrite takes 5–32 s there, a verdict 4–9 s. During a game the browser asked for several
rewrites per question (the question, the next question, the correction), so each verdict waited behind them and arrived
after API Gateway's 30 s: the player heard "Nie udało się ocenić odpowiedzi" and speech came late.

Everything a game says except the verdict depends only on its questions: the spoken form of each question, the sentence
with its correct answer and that sentence's spoken form. So it can be made before the game.

## Decision

- **The round is picked when the page opens**, not when the player clicks Start: the start screen picks one big
  enough for every quick game (which plays its first questions), and the end screen picks the next one for "play
  again". A custom game with other settings picks its round at Start.
- **When a round is picked** (`GET /api/questions`), the app queues the round's texts: every question's spoken form
  first, then each correction (the correct-answer sentence and its spoken forms). A background task in the app works
  through the queue and leaves the results in the text cache.
- **Verdicts go first.** The background task sends one LLM call at a time, and none while a verdict or explanation waits
  for the LLM. A verdict then has at most the one call in hand ahead of it. A second, low-priority SQS queue would give
  no more than that: a worker can't drop the job it is running either.
- **A background job is never given up while a worker still has it.** The app waits 45 min for its reply, longer
  than a judge worker takes to read the prompts at start and then do one job. A job given up after the game's 120 s
  would stay in the queue, and the next one would pile up behind it, ahead of later verdicts.
- **`/api/tts` never waits for the LLM.** It speaks the cached spoken form, or the text as written when there is none
  yet, and queues the rewrite for the next time. Speech is then a cache read plus Piper.

## Consequences

- During a game the only LLM calls the player waits for are the verdict and, for a wrong answer, the correct-answer
  sentence, which is usually already cached.
- A line asked for before it is prepared (a round started right away, or a fixed phrase) is spoken as written once.
- The queue lives in the app's memory: texts still waiting when the app stops are prepared the next time they are asked
  for. Texts already in the cache cost only a cache read.
- With several app tasks, each one's background calls are held back only by its own verdicts.
