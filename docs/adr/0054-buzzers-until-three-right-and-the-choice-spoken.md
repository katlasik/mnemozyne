# 0054. Buzzers until someone has 3 right answers; the next player is chosen by voice

- Status: Accepted
- Date: 2027-01-01
- Discussion: https://github.com/katlasik/mnemozyne/issues/156
- Amends: [0051](0051-multiplayer-buzzer-game-on-one-computer.md)

## Context

In 0051 the first right answer of the game already lets a player choose who answers next, so the buzzers close
almost at once and the game turns into players passing questions around. The choice was a key press or a tap on a
tile: in a TV quiz the player says it aloud, and on one keyboard the chooser had to reach for another player's key.
The host also said "choose a player" after every right answer, even when the player already knew to.

## Decision

- **Every question goes to the buzzers until a player has 3 right answers** (`RIGHT_TO_CHOOSE`, 30 points without
  self-chosen questions). Before that, a right answer gives +10 and the next question goes to the buzzers. From the
  moment the first player reaches 3, for the rest of the game, whoever answers right chooses who answers next, even
  if that first player is out later. The other choosing rules of 0051 stand: choosing yourself is worth 20 points,
  a wrong answer sends the next question back to the buzzers, a player who is out can't be chosen.
- **The choice is spoken, not tapped.** Keys and tiles are only buzzers now. The chooser names a player by name
  ("Ania"), by the number on their tile ("gracz numer 3", "trójka"; 1 for the first player entered), themselves
  ("wybieram siebie", "na siebie", their own name or number), or, with exactly two players left, "przeciwnik".
- **The LLM understands the choice, not the app** (AGENTS.md). `POST /api/choose` gets the recording, the chooser's
  number and every player of the game (number, name, whether they are out). Whisper transcribes it with the names as
  its hint, and the LLM, with `backend/prompts/choose.txt`, answers the number of the player named or "unclear"; its
  reply is constrained to the listed numbers. Out players are sent too, so naming one can be told apart from naming
  nobody: the host then says that player is out ("… już nie gra"). An unclear choice, or a failed request, gets
  "Nie rozumiem, kogo wybierasz", and the host listens again.
- **The host doesn't tell the chooser to choose right away.** The microphone listens as soon as the right answer is
  judged. Only when nobody has spoken a choice within 10 s (`CHOICE_INSTRUCTION_MS`) does the host say how to choose:
  a name or a number, or yourself, and "przeciwnik" when two players are left. The microphone listens on after it.

The rest of 0051 and 0053 stands.

## Consequences

- The buzzers decide most of the game's start, so everyone gets a fair go before players can pass questions around.
- Choosing costs one more Whisper and LLM call per right answer once choosing is on, and `/api/choose` needs no login,
  like `/api/answer`. The judge worker doesn't read the choose prompt at start, so the first choice on a worker is the
  slowest, and the judge prompt is read again after it like after any other job other than a verdict (0041).
- A choice takes a few seconds to be understood, and a misheard one costs a retry, not a wrong player: the app never
  guesses, it asks again.
- The tiles have to show the players' numbers, so they can be chosen by number (issue #157).
