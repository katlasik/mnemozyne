# 0052. The rules are read aloud, and the start screen has the game's fixed lines prepared

- Status: Accepted
- Date: 2026-12-31
- Discussion: https://github.com/katlasik/mnemozyne/issues/146
- Amends: [0022](0022-speech-text-prepared-before-the-game.md)

## Context

A game started with the rules card shown for a fixed 5 s (`RULES_MS`), in silence. The maintainer asked for the host
to read the rules aloud. A reading takes about 15 s, longer than the card was up, and its length depends on Piper.

Under 0022 the spoken forms of a round's questions are prepared before the game, but nothing prepared the fixed lines
the frontend says (`judgeFailed`, `gameOver`): `/api/tts` says a line not in the text cache as written and queues its
spoken form for next time. The server doesn't know the fixed lines; they live in the frontend's `speech.pl.json`.
For the rules, the first game would hear the digits and abbreviations as written.

## Decision

- **The card stays up while the rules are read and closes when the reading ends.** `RULES_MS` is only the fallback
  when the speech can't be played (Piper failed or isn't running), counted from when the card was shown. "Zaczynamy"
  stops the reading at once. A pause stops it and hides the card; after resume the rules are read again, like a
  question. The rules are synthesized first, then the first questions.
- **The start screen sends the fixed lines to `POST /api/speech/prepare`**: the rules of every quick game, saved and
  not saved, and `judgeFailed`. The server queues the spoken form of each one not in the text cache yet, as a
  background job like a round's texts, and never waits for the LLM. The cache keeps them for good, so later visits
  only read it.
- **The endpoint needs no login, so it is limited like `/api/explanations` (0050)**: at most 16 texts of up to
  `MAX_TTS_CHARS` per request, and each client may queue 32 new texts in 10 minutes. Cached texts and texts the client
  queued within the window are free.
- **`gameOver` is not prepared ahead**: with the score and the round size in it, it has too many variants. It, and
  the rules of a custom-size game, are prepared when first spoken, as before.

## Consequences

- The first game after a new model or prompt usually hears the rules' spoken form, unless the player starts before
  the judge worker has prepared them; then they are spoken as written, once.
- The card's time depends on the reading, so a game starts about 10 s later than before unless the player closes it.
- A script can queue at most 32 made-up texts per address in 10 minutes this way; `/api/tts` already queued any text
  it was asked to say.
