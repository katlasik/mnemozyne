# 0047. Ranking of questions by the share of correct answers of all players

- Status: Accepted
- Date: 2026-12-31
- Discussion: https://github.com/katlasik/mnemozyne/issues/138

## Context

Players see their own hard and mastered questions on their statistics page, but nobody sees which questions are easy
or hard for everyone. Logged-in players' answers are stored in `game_answers` (anonymous games aren't stored), which is
enough to rank the questions without a new table.

## Decision

- A question's **difficulty** is its share of correct answers among every stored answer to it, from all players.
- A question is ranked only with at least **5** answers (`MIN_ANSWERS` in `backend/src/ranking.rs`), so one lucky
  answer doesn't top the list.
- Two lists of at most **20** questions each: "Najłatwiejsze" (highest share first) and "Najtrudniejsze" (lowest
  first). Ties go to the question with more answers, then to the id. A question is never in both lists: with fewer
  than 40 ranked questions the easier half (rounded up) are the easiest.
- Only questions that still exist are ranked, with their current text and answer: a deleted question can't be played
  and has no tags to filter by. Its answers stay stored but don't count.
- An optional filter keeps questions with any of the chosen tags, like the custom game.
- `GET /api/ranking?tags=a,b` is open to everyone, logged in or not, and the `/ranking` page is linked from the
  header. It returns only the question, the expected answer and the counts: no player names, no transcripts. The page
  hides pronunciation hints ([0046](0046-pronunciation-hints-in-the-question-text.md)).
- It is one aggregate SQL query over `game_answers` joined to `questions`, with no extra table, cache or index. On
  200,000 answers to 2,000 questions it takes about 35–50 ms with a sequential scan; the planner doesn't use an index
  on `game_answers (question_id) INCLUDE (correct)` even when there is one.

## Consequences

- The ranking is always up to date, and an edited question keeps its answers and shows its new text.
- Every request scans all stored answers. If that gets slow, a summary table or a cache can come later.
- Fixing a wrong question's answer doesn't reset its share: answers judged against the old one still count.
