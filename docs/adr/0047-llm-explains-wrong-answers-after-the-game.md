# 0047. The LLM explains each wrong answer after the game, with a Wikipedia search link

- Status: Accepted
- Date: 2026-12-31
- Discussion: https://github.com/katlasik/mnemozyne/issues/139
- Amends: [0043](0043-judge-keeps-three-slots-slow-prefill-came-with-the-host.md)

## Context

A wrong answer gets the sentence with the correct answer from `fact.txt`. It is prepared before the game and cached
([0039](0039-texts-prepared-when-a-question-is-saved.md)), so it can't depend on what the player said or say why
*their* answer is wrong. The summary after the game should explain each wrong answer and point to somewhere to learn
more.

The explanation depends on the transcript, so it can't be prepared ahead. Asking for it while the game runs would
delay the verdicts: on the judge worker's CPUs a verdict takes about a second, and an explanation tens of seconds.
API Gateway cuts every request at 30 s.

A URL written by the model can be made up or point anywhere. A title it gets slightly wrong would be a 404.

## Decision

- **A new LLM purpose, `explain`** (`backend/prompts/explain.txt`) gets the question, the expected answer and the
  transcript. It returns JSON with `explanation` (2–3 sentences in Polish: why the answer is wrong, then the correct
  answer with one fact to remember it by) and `article` (the title of one Polish Wikipedia article). The app does no
  text processing ([0002](0002-llm-does-all-text-processing.md)). The reply limit is 256 tokens, more than twice the
  longest reply measured (111 tokens).
- **The summary asks for the explanations when the game ends.** `POST /api/explanations` gets the wrong answers
  (question id and transcript) and never waits for the LLM. It returns the explanations already in the text cache,
  keyed by question and transcript (`cache::key`), and queues the others in the preparer as background jobs
  ([0041](0041-judge-worker-runs-one-background-job-at-a-time.md)). They go behind the texts already waiting and ahead
  of a backfill, one at a time, never while a verdict waits. The frontend shows the `fact.txt` sentence at once,
  asks again every 5 s for what is missing, for up to 5 minutes, and replaces each sentence when its explanation
  arrives. When the LLM fails or is slow, the summary keeps the sentence.
- **The link is a search**, `https://pl.wikipedia.org/w/index.php?search=<title>`, built by the frontend from the
  title as an opaque string. An exact title opens the article, and a slightly wrong one lands on search results. The
  app never shows a URL the model wrote and doesn't check whether the article exists.
- **Logged-in players keep them**: `game_answers` gets the `explanation` and `article` columns. Each time
  `/api/explanations` finds an explanation for a game of the logged-in player, it saves it to that answer, so the
  history shows it too. Anonymous players see explanations only in the summary.
- **The judge worker gets a 4th llama.cpp slot** (`OLLAMA_NUM_PARALLEL=4`) for the new prompt family, and **reads
  the judge prompt again after an explain job**, as it does after foreground jobs other than verdicts (0043). The
  explain prompt isn't read at start, so the first one takes the free 4th slot (the least recently used). Its later
  calls share its ~1000 tokens of instructions and stay there. 0043 found that the 4th slot did not slow the warm-up.
  Fact and speech jobs still never trigger the re-read.

## Consequences

- The summary explains the player's actual mistake ("Toronto is the biggest city, not the capital") instead of only
  repeating the correct answer, and the verdicts during the game are as fast as before: explanations wait for them
  and run on the background lane.
- On the measured prompt (~1050 tokens), a 4-core machine took ~72 s for the first explanation, which read the whole
  prompt, and 20–47 s for the next ones, mostly generation of 54–111 tokens. The 16 vCPU judge worker is several times
  faster, but a game with many wrong answers still takes a minute or more to explain all of them. The summary fills in
  answer by answer.
- The extra fact is the model's own knowledge, unlike the expected answer, which the prompt makes it copy. Bielik 4.5B
  sometimes gets it wrong: in the measurement it put four legs on each part of a spider's body. A wrong fact is fixed
  in the prompt, or by a bigger model.
- An explanation is saved only when the summary asks for it after it is ready. A player who leaves the summary
  earlier keeps the game in the history without it. One that is ready later is still in the text cache for the next
  player who gives the same answer.
- Every distinct transcript is a new LLM call, and anyone can call `/api/explanations` with any text, as with
  `/api/judge`. Requests are capped at 100 answers of 500 characters each, and each call is cached.
- A question the LLM can't explain is queued again each time the summary asks, every 5 s for 5 minutes, one job at
  a time behind the rest.
- The 4th slot costs one more 8192-token context in memory, well within the 32 GB task. Up to 4 requests reach Ollama
  at once (2 jobs, 1 background job, 1 re-read), so none waits for a slot.
- The ECS tasks have public IPs and unrestricted egress, so the app could check titles against Wikipedia's API. The
  search link makes that unnecessary for now.
