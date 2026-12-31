# 0050. Each client may queue at most 40 new explain jobs in 10 minutes

- Status: Accepted
- Date: 2026-12-31
- Discussion: https://github.com/katlasik/mnemozyne/issues/144
- Amends: [0049](0049-llm-explains-wrong-answers-after-the-game.md)

## Context

`POST /api/explanations` (0049) needs no login, because anonymous players get explanations too. Each question and
transcript pair that isn't in the text cache queues an explain job on the judge worker. Anyone can send made-up pairs,
and each one keeps the 16 vCPU judge running, which costs the account's limited credits, and delays real players'
background jobs. API Gateway's throttle (ADR 0011) caps requests per second, not the jobs a request queues: one
request can name 100 answers.

0049 already caps a request at `MAX_ROUND_SIZE` answers of 500 characters each, and an unknown question id queues
nothing.

The app task sits behind CloudFront and API Gateway, so the TCP peer is never the player. CloudFront adds the
viewer's address to every request it passes on (`CloudFront-Viewer-Address`, one of the viewer location headers of the
`AllViewerExceptHostHeader` origin request policy).

## Decision

- **Each client may queue at most 40 new explain jobs in any 10 minutes** (`EXPLAIN_JOBS_PER_CLIENT`,
  `EXPLAIN_JOBS_WINDOW`). That is several games' worth of wrong answers, so a player doesn't meet it.
- **Only new jobs count.** An explanation already in the cache costs nothing. A pair the client queued within the
  window is free when asked again, so the summary asking every 5 s for what is missing doesn't use up the limit.
- **Over the limit the request still succeeds**: it returns the cached explanations and `null` for the rest, and
  queues nothing more. The summary keeps the `fact.txt` sentence for those, as when the LLM is slow.
- **The client is the IP address in `CloudFront-Viewer-Address`**, without the port. A request without it (a local
  run, the API's own URL) belongs to one shared client. The limit lives in the app task's memory (`limit::JobLimit`),
  as there is one app task (ADR 0009). It keeps a hash of each job, never the transcript, and forgets a client
  whose jobs are all older than the window. IP addresses are never logged.

## Consequences

- A script sending made-up answers through CloudFront from one address queues at most 240 jobs an hour instead of
  any number, and real players' jobs queued meanwhile wait behind at most 40 of its jobs from each 10 minutes.
- Players behind one address (a school, a carrier's NAT) share the limit. 40 new wrong answers in 10 minutes is a
  lot of games, so this is unlikely; when it happens, the summary shows the correct-answer sentences instead.
- The API's own URL bypasses CloudFront, so a caller there can set `CloudFront-Viewer-Address` to anything and get a
  new limit per value. Closing that (CloudFront sending a secret header that the app or API Gateway checks) is a
  separate change; until then the limit stops casual abuse, not a determined one.
- A restart of the app task resets the limit, and a second app task would need it in a shared store (DynamoDB).
- Logged-in players' pairs are not checked against their stored wrong answers; the limit covers them too.
