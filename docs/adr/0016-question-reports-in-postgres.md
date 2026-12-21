# 0016. Keep players' reports about questions in Postgres

- Status: Accepted
- Date: 2026-12-21
- Discussion: decided with the maintainer outside an issue, on 2026-12-21
- Amends: [0005](0005-external-services-behind-traits.md)

## Context

The game's "Coś poszło nie tak" button sends a note about the last answer: the question, what Whisper heard, the
verdict and the recording. It was a development tool behind `?debug`, and the server wrote each report to a local
`inbox/` folder, which 0005 lists as an `Inbox` with no AWS implementation. Players should be able to report a
broken question too, and on Fargate a local folder is lost whenever the task is replaced.

## Decision

We will show the report button to every logged-in player, under the game, and save reports in Postgres, in a
`question_reports` table, instead of a folder:

- A report copies the question and its expected answer, like `game_answers` does, and keeps a link to the question
  that is cleared if the question is deleted.
- Only logged-in players can send one (401 otherwise), and it records who sent it.
- The server rejects a blank note (400) and a note over 1000 characters, a transcript or explanation over 2000, or a
  recording over 15 seconds (413).
- The recording is stored with it as a WAV file in a `bytea` column.


## Consequences

- Reports work the same on one machine and on AWS, with no extra service, and are kept in RDS backups.
- Recordings make the database bigger: 32-bit samples at 16 kHz are 64 KB a second, so up to about 1 MB per report
  (recordings are capped at 15 seconds).
- Reading reports now means querying the table; there is no page for them yet.
- Players who are not logged in cannot report a question.
- A logged-in player can still send many reports; the size limits and API Gateway's throttling are the only limits
  for now.
