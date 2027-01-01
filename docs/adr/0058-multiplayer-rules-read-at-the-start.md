# 0058. The multiplayer game starts with its rules read aloud

- Status: Accepted
- Date: 2027-01-01
- Discussion: https://github.com/katlasik/mnemozyne/issues/176
- Amends: [0051](0051-multiplayer-buzzer-game-on-one-computer.md), [0052](0052-rules-read-aloud-fixed-lines-prepared-from-the-start-screen.md)

## Context

The single-player game reads its rules before the first question (0052). The multiplayer game didn't: the players only
heard how it works at the switches between buzzers and choosing (0055), so nobody knew the keys, the chances, the
points or how the game ends until they happened.

## Decision

- **Before the first multiplayer question the host reads the rules aloud in the same rules popup as the single-player
  game**: each player's key (on their tile) and `START_CHANCES` chances (the green LEDs); the first to press after the
  signal answers aloud; `POINTS_RIGHT` points for a right answer, a chance lost for a wrong one, out without chances;
  once someone has `RIGHT_TO_CHOOSE` right answers, whoever answers right chooses who answers next (a name, a number,
  "na siebie" or, with two players left, "przeciwnik"), and choosing yourself and answering right gives
  `POINTS_SELF_CHOSEN` points; the game ends when one player is left or the questions run out, and most points win.
- The spoken rules are a few natural sentences, the popup shows them as bullet points; both are built from the
  constants, with plural forms.
- As in 0052 the popup closes when the reading ends, or after `RULES_MS` when it can't be played; "Zaczynamy", a click
  or any key closes it at once and stops the reading, and a key doesn't also buzz. The first questions are synthesized
  while the rules are read. The multiplayer game has no pause, so nothing reads them again.
- The setup screen sends the rules to `/api/speech/prepare`, like the single-player start screen. They don't depend on
  the players or the round, so there is a single text.

## Consequences

- A multiplayer game starts about half a minute later unless the players skip the rules.
- Changing a rule's constant changes what is read and shown; its spoken form is prepared again when the setup screen
  first sends the new text.
