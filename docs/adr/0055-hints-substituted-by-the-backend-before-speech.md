# 0055. Pronunciation hints put in place of their words by the backend before speech

- Status: Accepted
- Date: 2027-01-01
- Discussion: https://github.com/katlasik/mnemozyne/issues/171

## Context

[0046](0046-pronunciation-hints-in-the-question-text.md) left pronunciation hints (`Carmen /Karmen/`) to the speech
prompt. Piper still read the markup aloud ("ukośnik"): 7 spoken lines within 2 hours in the test log carried a slash.
A question that isn't prepared yet goes to Piper as written, hint included (`Policjanci z Miami /Majami/?`), and the
LLM sometimes kept the hint in its rewrite (`glögg /glegg/?`). The hint rule also made the prompt longer, and every
prompt token delays the rewrite.

## Decision

- The backend replaces each hinted word with its hint (`backend/src/hints.rs`): the hint takes the place of the run of
  non-space characters directly before it, and punctuation after the hint stays (`Miami /Majami/?` → `Majami?`,
  `Skłodowska-Curie /Skłodowska-Kiri/` → `Skłodowska-Kiri`). A hint is defined as in the frontend's `shownQuestion`:
  whitespace, a slash right before a non-space, up to the next slash not followed by a letter or digit.
- It does so before the text goes into the speech prompt, and again right before Piper, which covers the text spoken
  as written while its rewrite isn't ready.
- The speech prompt no longer mentions hints (its rule 10 and the hint example are gone). The prompt change changes
  the cache keys, so the texts are prepared again by the backfill.
- Amends [0046](0046-pronunciation-hints-in-the-question-text.md): the backend, not the LLM, applies hints. The
  substitution is the same fixed-markup exception to [0002](0002-llm-does-all-text-processing.md) as hiding them.

## Consequences

- The markup never reaches Piper, and the LLM doesn't spend time on it.
- The hint is said exactly as written: nothing adds an inflection ending, so authors must write it in the same form as
  the word (`w Worcesterze /Łusterze/`), as 0046 already asks. An IPA hint now reaches the speech prompt as IPA, with
  no rule telling the LLM what to do with it, so hints in Polish letters are the only reliable kind.
