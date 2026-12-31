# 0051. A multiplayer buzzer game on one computer

- Status: Accepted
- Date: 2026-12-31
- Discussion: https://github.com/katlasik/mnemozyne/issues/147

## Context

Mnemozyne is a game for one player. Several people sitting at one computer want to play against each other, as in a
TV quiz: the host reads a question and whoever presses their buzzer first answers. They share one screen, one
keyboard and one microphone, so only one of them answers at a time. The players are people in the room, not
accounts.

## Decision

We will add a mode "Gra dla wielu graczy" on the start screen, with these rules:

- **Setup.** 2 to 10 players, with unique, non-empty names of at most 20 characters (spaces around a name don't
  count). The usual settings apply (number of questions, tags). Each player gets a colour and a buzzer key, `1`–`9`
  then `0` in the order they were entered; tapping or clicking a player's tile is their buzzer too. Everyone starts
  with 3 chances and 0 points.
- **A question.** The host reads it and the buzzers open when the reading ends, shown on screen and with a short
  sound; a press before that does nothing. The first player to press answers aloud, with the normal answer time, and
  the normal judge decides. Right: +10 points, and they choose who answers the next question. Wrong: they lose a
  chance, the host says the correct answer, and the next question goes to the buzzers; the question isn't offered to
  the others. Nobody presses within 5 s (`BUZZER_MS`): the host says the correct answer and the next question goes to
  the buzzers; nobody loses a chance.
- **Choosing.** The chosen player gets the next question without buzzers. Right: +10 and they choose next; wrong:
  they lose a chance and the question after goes to the buzzers. A player who chooses themselves gets 20 points for
  a right answer and chooses again; a wrong answer costs a chance and goes back to the buzzers. A player who is out
  can't be chosen.
- **The end.** A player with no chances left is out: their tile is greyed and their buzzer does nothing. The game
  ends when one player is left or the questions run out. The most points win, a tie is a shared win, and the last
  player standing doesn't win by being last. The end screen ranks the players by points with their chances left,
  and lists the questions with the right answers and the explanations of wrong answers (0049).
- **Nothing is saved.** No game, history, stats or practice pool, and the answers don't count in the question
  ranking (0047). The explanations of wrong answers count against the per-client limit (0050) like any others.
- **Code.** The rules are a pure state machine in `frontend/src/game/multiplayer.ts`, with a unit test for each rule.
  The game loop reuses the normal mode's speech, microphone and judge. Spoken lines (a player's name, "choose a
  player", "nobody pressed", the rules) are in `speech.pl.json`; player names go through `/api/tts` like any text.

## Consequences

- Friends can play together without accounts, and nothing about the server changes: the mode uses the existing
  questions, speech, answer and explanation endpoints.
- The mode's answers are lost after the game, so the ranking and the players' stats know nothing about them.
- The buzzers trust the keyboard: on one computer, a player can press another's key. That is the room's business.
- Ten players need ten keys within reach of one keyboard; the tiles help on a touch screen.
