# 0055. Each switch between buzzers and choosing is explained right away

- Status: Accepted
- Date: 2027-01-01
- Discussion: https://github.com/katlasik/mnemozyne/issues/167
- Amends: [0054](0054-buzzers-until-three-right-and-the-choice-spoken.md)

## Context

In 0054 the host says how to choose only after 10 s without a choice. That suits a player who already knows to
choose, but when a right answer on the buzzers starts choosing, the player doesn't know they are meant to say
anything, and the game sits silent for 10 s. The other way round, when a chosen player answers wrong and the next
question goes to the buzzers, nothing says so: the players may wait to be chosen instead of pressing.

## Decision

- **Buzzers → choosing is explained at once.** When a question won on the buzzers is answered right and choosing is
  on (some player has `RIGHT_TO_CHOOSE` right answers, the first time included), the host says right away that now the
  player who answered right chooses who answers next, and how to choose: a name or a player number, "na siebie" to
  choose yourself, and "przeciwnik" when two players are left. The microphone listens after the line.
- **Choosing → buzzers is explained at once.** When a chosen player (self-chosen included) answers wrong, or their
  answer can't be judged, the host says, before the next question, that it is for everybody again and that whoever
  presses their key first when the buzzers open answers.
- **A choice that follows a choice stays as in 0054**: the chosen player answered right, so the microphone listens at
  once and the host says how to choose only after `CHOICE_INSTRUCTION_MS` of silence. A buzzer question that follows
  a buzzer question isn't explained either.
- The rules mark these turns (`switched` on the choosing turn and on the reading of a question that goes back to the
  buzzers), so the game loop keeps no history of its own.

The rest of 0054 stands.

## Consequences

- The players hear the rule every time it starts to matter, without a pause, and choices in a row stay quick.
- A switch takes a few seconds longer, the time of the line.
