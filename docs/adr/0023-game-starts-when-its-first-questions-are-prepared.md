# 0023. A game starts when its first questions are prepared

- Status: Accepted
- Date: 2026-12-24
- Discussion: https://github.com/katlasik/mnemozyne/issues/68

## Context

[0022](0022-speech-text-prepared-before-the-game.md) prepares a round's spoken texts in the background as soon as the
round is picked. On test the one judge worker needs about 3 LLM calls of 5–30 s per question, so a round of 30 takes
10–30 min the first time. A player who clicks Start sooner hears the questions as written, and the corrections are made
during the game. Two more problems showed up in review: the queue was strictly first in, first out, so a player who
reloaded the page waited behind the abandoned round's texts, and a few abandoned rounds could fill the queue so the
current round's texts were dropped.

The maintainer weighed blocking the game until the whole round is prepared against starting once the first few
questions are, and chose the latter.

## Decision

This refines 0022:

- **A round is prepared question by question**, in the order it is played: the question's spoken form, then its
  correction. Before, every spoken form came first and then every correction.
- **The newest round goes first.** Its questions go ahead of everything waiting, and when the queue is full the texts
  queued last of the oldest rounds are dropped. The newest round is the one a player is about to start.
- **The server says how far a round is**: `GET /api/questions/ready?ids=…` returns how many of the questions, from the
  first, have nothing left to prepare. A question the LLM could not prepare counts as ready (it is logged and spoken as
  written), so it never blocks a game.
- **The game starts once its first 3 questions are ready** (all of them in a shorter game). After Start the game waits
  and shows how many are ready; the rest are prepared while the player answers the first ones.

## Consequences

- The first questions of every game sound right and their corrections are ready. A player faster than the judge may
  still hear a later question as written.
- The first game after a deploy waits a few minutes (3 questions at about 3 calls each, plus the judge's start). Later
  games usually start at once, because the round picked when the page opens is prepared while the player chooses.
- Readiness lives in the app's memory, like the queue. With several app tasks, or after a restart, a task that didn't
  queue the round reports it ready, and the game starts as before 0023.
