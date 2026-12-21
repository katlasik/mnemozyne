# 0017. Test database is throwaway, no EFS

- Status: Accepted; when test's data is reset amended by [0023](0023-test-runs-all-the-time.md)
- Date: 2026-12-19
- Discussion: https://github.com/katlasik/mnemozyne/issues/1
- Amends: [0010](0010-production-database.md), [0013](0013-environments-and-timers.md) (test data kept on EFS)

## Context

0010 and 0013 kept the test environment's Postgres data on EFS so it survived stops. Nobody needs test data to last: test is for trying a build, and its questions can be seeded again on every start.

## Decision

Test uses a throwaway Postgres container, like PR previews: a sidecar in the app task with no lasting storage. Its data dies with every stop and redeploy; on start the app seeds the empty database from `questions.jsonl`.

## Consequences

- No EFS anywhere: no file system, mount targets or postgres service for test. Production is the only environment with lasting data (RDS).
- Test and previews share one setup; test differs only in its fixed URL and the "Start test" workflow.
- Questions edited in test's `/admin` are lost on the next stop or redeploy.
- The DynamoDB text cache ([0015](0015-cached-llm-text-in-dynamodb.md)) is separate and keeps test's cached text across restarts.
