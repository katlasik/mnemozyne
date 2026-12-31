# 0048. A practice round takes 75% of its questions from the player's mistakes

- Status: Accepted
- Date: 2026-12-31
- Discussion: https://github.com/katlasik/mnemozyne/issues/137

## Context

Logged-in players' answers are saved per game (`game_answers`), but a round is always picked at random, so a player
can't practise the questions they got wrong. A round made only of mistakes would repeat the same few questions and
feel like a test; some fresh questions keep it a game.

## Decision

- **The mistakes pool** of a player is every question whose **latest** answer by that player, in any game, was wrong.
  Answering it correctly later takes it out of the pool. Answers to questions deleted from the bank (`question_id`
  NULL) are ignored.
- A **practice round** of `n` questions takes `floor(0.75 · n)`, but at least one, random questions from the pool, and
  fills the rest with random questions outside the pool. A smaller pool is used whole and the rest is filled the same
  way; other pool questions fill in only when the questions outside it run out. No question appears twice, and the
  round is shuffled, so the mistakes aren't all first.
- With tags chosen, both parts take only questions carrying one of them.
- `GET /api/questions?mistakes=true` picks a practice round and needs a login (401 without);
  `GET /api/questions/mistakes?tags=…` returns the pool's size. The custom game form shows the option
  ("Pytania, na które odpowiedziałem źle") only to logged-in players, with the pool's size, disabled with an
  explanation when the pool is empty.

## Consequences

- A practice round is picked when the player starts it: the round picked ahead when the page opens is random, so the
  game waits for a practice round's first spoken texts to be prepared.
- The pool is computed from all of the player's answers on each request; there is no table to keep in step.
