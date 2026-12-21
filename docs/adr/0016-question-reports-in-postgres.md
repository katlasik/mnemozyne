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

We will show the report button to every player, under the game, and save reports in Postgres, in a
`question_reports` table, instead of a folder:

- A report copies the question and its expected answer, like `game_answers` does, and keeps a link to the question
  that is cleared if the question is deleted.
- It records the logged-in player who sent it, if any.
- The recording is stored with it as a WAV file in a `bytea` column.


## Consequences

- Reports work the same on one machine and on AWS, with no extra service, and are kept in RDS backups.
- Recordings make the database bigger: 32-bit samples at 16 kHz are 64 KB a second, so up to about 1 MB per report
  (recordings are capped at 15 seconds).
- Reading reports now means querying the table; there is no page for them yet.
- Anyone can send a report without logging in, so the table can fill with junk; API Gateway's throttling is the only
  limit for now.
