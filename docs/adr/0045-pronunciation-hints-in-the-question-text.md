# 0045. Pronunciation hints in the question text, hidden from players

- Status: Accepted
- Date: 2026-12-30
- Discussion: https://github.com/katlasik/mnemozyne/issues/130

## Context

The speech prompt (`backend/prompts/speakable.txt`) has the LLM respell foreign words in Polish letters for Piper
([0022](0022-speech-text-prepared-before-the-game.md)). It guessed the pronunciation from long rules and a fixed
pronunciation dictionary. Bielik 4.5B often ignored the dictionary ("Carmen" kept its Polish c even with
`carmen → karmen`), and its replies listed the dictionary's words as names in questions that didn't contain them.
Only the author of a question knows which word needs help and how it sounds.

## Decision

- A question's text may carry a **pronunciation hint** right after a word: its pronunciation between slashes, in Polish
  letters (`Carmen /Karmen/`) or in IPA (`Carmen /ˈkarmɛ̃n/`). It is stored as written.
- The speech prompt writes such a word as the hint says, in Polish letters, keeps the inflection ending from the text
  and drops the hint. The fixed pronunciation dictionary is gone from the prompt.
- Authors are told to write the hint in Polish letters and in the same form as the word (`w Worcesterze /Łusterze/`).
  Measured locally on Bielik 4.5B Q8_0, such hints were applied 6 times out of 6. IPA hints worked in 1 of 6 cases
  (`Goethe /ˈɡøːtə/`, but not Carmen or Worcester, and twice the hint stayed in the text), and a base-form hint after
  an inflected word lost its ending in 4 of 4 (`w Worcesterze /Łuster/` → „w Łuster”).
- Hints belong in the question text only. The judge, the correct-answer sentence and `/api/tts` get the question as
  stored, with its hints: the spoken text is cached under the stored text.
- Wherever a question is shown to players (the game screen, the review during and after a game, the report form, the
  profile history and the player's stats), the frontend hides the hints, in one function
  (`frontend/src/questionText.ts`). The question editor, the questions table and the import and export show the text
  as stored.
- Hiding the hints is an accepted exception to [0002](0002-llm-does-all-text-processing.md): it removes a fixed
  markup, which is syntax, not language. Anything that has to understand the text still goes to the LLM.

## Consequences

- Authors fix a mispronounced word in its own question instead of a shared prompt, and the prompt gets shorter.
- A slash pattern is now syntax: whitespace, a slash, text and a closing slash not followed by a letter or digit is
  hidden on screen. Slashes inside words (`km/h`, `i/lub`) and spaced ones (`1 / 2`) are left alone.
- A question that isn't prepared yet is spoken as written ([0022](0022-speech-text-prepared-before-the-game.md)),
  hint included.
- Thousands of existing questions have no hints, so the general respelling rules stay in the prompt.
