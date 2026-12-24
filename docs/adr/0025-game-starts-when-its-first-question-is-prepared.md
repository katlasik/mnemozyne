# 0025. A game starts when its first question is prepared

- Status: Accepted
- Date: 2026-12-24
- Discussion: https://github.com/katlasik/mnemozyne/issues/68

## Context

[0023](0023-game-starts-when-its-first-questions-are-prepared.md) starts a game once its first 3 questions are
prepared. On test a question takes about 3 LLM calls of 5–30 s on the one judge worker, so the first game after a
deploy waited several minutes before it started. The maintainer asked for games to start faster.

## Decision

This refines 0023: **a game starts once its first question is prepared.** Everything else in 0023 stays: the round is
prepared question by question, the newest round first, and the rest are prepared while the player answers.

## Consequences

- The wait before a cold game is about a third of 0023's: one question's spoken form and correction.
- The second question is more likely to be spoken as written, when the player answers the first one faster than the
  judge prepares the second.
