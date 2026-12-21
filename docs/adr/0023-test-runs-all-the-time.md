# 0023. Test runs all the time; every merge deploys it

- Status: Accepted
- Date: 2026-12-21
- Discussion: https://github.com/katlasik/mnemozyne/issues/1#issuecomment-7905512060
- Amends: [0013](0013-environments-and-timers.md) (test started on demand, closed 30 min after ready),
  [0017](0017-test-database-is-throwaway.md) (when test's data is reset)

## Context

0013 made test an on-demand environment: the "Start test" workflow deploys the newest images and a sweeper scales
the app to 0 thirty minutes later. Trying a merged change then takes a manual run and a wait, and test is usually
down when someone wants to look at it.

Scaling the app to 0 on no traffic was considered. At 0 tasks API Gateway has nowhere to send a request, so nothing
would start the app again: it would take a CloudWatch alarm on the request count (2–3 minutes of errors per cold
start, est.) or a Lambda that starts the app and shows a "starting" page. A public URL also gets scanner traffic that
would keep waking it.

## Decision

- The test app service runs **1 task all the time**. The Whisper and judge workers keep scaling between 0 and N on
  their queues ([0004](0004-whisper-and-judge-requests-over-sqs.md)).
- **Every push to `main` that builds images deploys them to test.** The "Start test" workflow, test's part of the
  15-minute scheduled job (scaling test to 0 after its end time) and the `/mnemozyne/test/ends-at` parameter go
  away; a manual run that redeploys a given sha may stay. The scheduled job stays for previews, which still end
  30 min after they are ready (0013).
- Test's database stays a throwaway Postgres sidecar (0017). It is now reset on every deploy instead of every stop.
- Previews keep their lifetime from 0013.

## Consequences

- Release cycle: a PR gets a preview on `/preview`, a merge reaches test, a `v*` tag reaches production.
- The test app task costs money all month: about $30 on regular Fargate or $10 on Fargate Spot for 1 vCPU / 3 GB
  (est.), plus about $3.60 for its public IPv4 address. Workers still cost only while they run.
- `/admin` edits in test last until the next deploy, which may be the next merge.
- The `github-test` role no longer needs SSM access; the build workflow deploys test.
