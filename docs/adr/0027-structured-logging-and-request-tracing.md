# 0027. Structured logging and request tracing

- Status: Accepted
- Date: 2026-12-27
- Discussion: https://github.com/katlasik/mnemozyne/issues/85

## Context

Test's logs can't answer the basic questions about one answer: how long Whisper took, when the judge got the job, how
long it ran, and why the player got an error (#68, #85).

- The app logs one line per answer, and only when it succeeds. A missed deadline logs only
  `no verdict within 27s of the request`, without the question, the transcription time or the job.
- The workers don't log their jobs, only failures. Nothing says when a job was received, which slot took it, how long
  it waited in the queue or how long it ran.
- The judge log is mostly Ollama's debug output (llama.cpp slot and cache lines), about 1,100 lines in 9 minutes of one
  game, so our own lines are lost in it.
- Nothing links an app request to its SQS job and the Ollama call: timestamps have to be matched by hand.

The bot's read role ([0021](0021-bot-reads-test-logs.md)) already allows CloudWatch Logs Insights queries and
`GetMetricData`.

## Decision

This is logging only: how jobs are sent and judged doesn't change.

- **`tracing` instead of `println!`/`eprintln!`**, in the app and in both workers. One JSON object per line when
  `LOG_FORMAT=json`, which test's ECS task definitions set, so Logs Insights can filter and aggregate on fields.
  Without it the output stays readable text, as now, for local runs, `docker compose` and the desktop build
  ([0024](0024-standalone-desktop-build.md)).
- **A request id.** The app gives each `/api/answer`, `/api/judge` and `/api/tts` request an id and puts it on every
  line about that request. The id travels in the SQS job next to the job id
  ([0004](0004-whisper-and-judge-requests-over-sqs.md)), so the worker logs it too. One `filter req = "…"` then shows
  the whole answer across the app, Whisper and the judge.
- **One summary line per answer, on failure too**, with each stage's time: request id, question id, question text,
  audio length and level, transcription time and its queue wait, verdict time, correct-answer sentence time, total
  time, and the result (`ok`, `wrong`, `deadline` or `error`).
- **One line per worker job**: job id, request id, kind (`verdict`, `fact`, `speech`, `transcribe`, `warm-up`), slot,
  time waiting in the queue, time running, and ok or the error. LLM jobs add the numbers Ollama already returns:
  prompt tokens, cached tokens when given, generated tokens, prompt and generation time.
- **What stays out:** transcripts, i.e. what the player said, are never logged at info level. The question text is
  logged so lines can be read without the database. When the bot quotes logs in issues it still leaves out anything
  players typed or said, including question text from players' own question sets (AGENTS.md).
- **Less Ollama noise:** Ollama in the judge image runs without debug output, so the judge log holds our lines and
  Ollama's request lines.
- **Metrics without extra calls:** the summary and job lines also carry CloudWatch's
  [embedded metric format](https://docs.aws.amazon.com/AmazonCloudWatch/latest/monitoring/CloudWatch_Embedded_Metric_Format.html),
  so CloudWatch turns the stage times into metrics straight from the logs. A dashboard in Terraform (`infra/envs/test`)
  shows p50/p95 verdict and transcription time, queue wait, deadline misses and errors. The bot's read role gets
  `cloudwatch:GetDashboard` to read it.
- No X-Ray or OpenTelemetry: more infrastructure than one app and two workers need.

## Consequences

- One query follows an answer from the request through Whisper and the judge, and shows which stage took the time.
- Deadline misses and errors show up in the logs and on the dashboard, not only successes.
- Raw JSON lines are harder to read in the console than text; Logs Insights or the dashboard are the way to read
  test's logs.
- The job message gains a field. Workers and app are deployed together, and a job without the field is still
  processed, with an empty request id.
- Custom metrics from the embedded metric format are billed per metric; a few metrics with no per-question
  dimensions keep this small (est. under $3 a month).
- Question text from players' question sets now appears in test's logs, which only the maintainer and the bot's read
  role can read.
