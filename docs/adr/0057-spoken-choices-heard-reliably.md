# 0057. Spoken choices: Whisper gets the vocabulary of a choice, each choice is logged, the players see what was heard

- Status: Accepted
- Date: 2027-01-01
- Discussion: https://github.com/katlasik/mnemozyne/issues/168
- Amends: [0054](0054-buzzers-until-three-right-and-the-choice-spoken.md)

## Context

On test, choices like "trzy" were often not understood. With Piper-spoken audio "Gracz numer trzy", "Wybieram gracza
numer trzy" and "Kasia" were all understood, but "Trzy" came back from Whisper as "Cze." and the LLM rightly found it
unclear: the LLM side works once Whisper hears the words. Whisper's initial prompt held only the players' names, so
short words outside it were misheard. Nothing in the logs showed how a choice went, and the players only heard
"Nie rozumiem, kogo wybierasz" without knowing what had been heard.

## Decision

- **Whisper's hint holds the vocabulary of a choice** (`backend/prompts/choose_whisper.txt`): the players' names, the
  numbers of the players in the game as digits, as numbers and as nouns ("3", "trzy", "trójka"), and "wybieram gracza
  numer", "na siebie", "siebie", "przeciwnik". It is a fixed list passed to Whisper, like the names, not text
  processing (AGENTS.md).
- **One `choice` line per `/api/choose` request**, on failure too, like the `answer` line (ADR 0027): the number of
  players, the chooser, audio length and level, transcription time, the LLM's time, total time, the result (`chosen`,
  `unclear`, `silence`, `error` or `deadline`) and the chosen player's number. The transcript stays out, as ADR 0027
  says for everything players say.
- **The players see what was heard.** While a player chooses, the screen shows "Usłyszałem: …" with the transcript,
  and keeps it while the host says the choice wasn't understood or the player is out.
- **The recording starts only after the game's own sound has ended.** The choice is recorded after the verdict's
  sounds and after each line of the host, plus the audio output's latency, so the speakers' tail doesn't reach the
  end-of-speech detector, which stops at the first speech it hears.

The rest of 0054 stands.

## Consequences

- Whisper may lean towards the hinted words, so an unrelated short word can come back as one of them; the LLM still
  decides, and a wrong player costs the chooser a retry at most when they see what was heard.
- The hint grows with the number of players, up to about 150 tokens with 10 players and long names, within Whisper's
  224-token prompt limit.
