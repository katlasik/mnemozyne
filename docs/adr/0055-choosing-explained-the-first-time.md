# 0055. Choosing is explained right away the first time

- Status: Accepted
- Date: 2027-01-01
- Discussion: https://github.com/katlasik/mnemozyne/issues/167
- Amends: [0054](0054-buzzers-until-three-right-and-the-choice-spoken.md)

## Context

In 0054 the host says how to choose only after 10 s without a choice. That suits a player who already knows to
choose, but the first time in a game that a player reaches 3 right answers, nobody knows the rule yet: the chooser
doesn't know they are meant to say anything, and the game sits silent for 10 s.

## Decision

- **The first choice of the game is explained at once.** When a right answer starts choosing (the first time any
  player reaches `RIGHT_TO_CHOOSE`), the host says right away that from now on the player who answers right chooses
  who answers next, and how to choose: a name or a player number, "na siebie" to choose yourself, and "przeciwnik"
  when two players are left. The microphone listens after the line, as after the 10 s instruction.
- **Every later choice stays as in 0054**: the microphone listens at once and the host says how to choose only after
  `CHOICE_INSTRUCTION_MS` of silence.
- The rules mark the choosing turn that starts choosing as `first`, so the game loop doesn't keep its own count.

The rest of 0054 stands.

## Consequences

- The players learn the rule when it starts to matter, without a pause, and later choices stay quick.
- The first choice takes a few seconds longer, the time of the line.
