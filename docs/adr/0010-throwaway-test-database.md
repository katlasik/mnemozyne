# 0010. Test's database is a throwaway Postgres container

- Status: Accepted
- Date: 2026-12-19, compressed 2026-12-21
- Discussion: https://github.com/katlasik/mnemozyne/issues/1

## Context

Fargate tasks have no lasting disk. Keeping test's Postgres data on EFS or in RDS was considered, but nobody needs
test data to last: test is for trying a build, and its questions can be loaded again on every start. RDS also takes
5–10 minutes to create or start and costs about $15 a month.

## Decision

- Test's database is a **Postgres container in the app task**, with no lasting storage.
- On start, a helper container copies `questions.jsonl` (not in the repository) from the environment's S3 bucket,
  and the app fills the empty database from it.
- No EFS and no RDS. A lasting database is decided when an environment that needs one is added.

## Consequences

- The data is lost on every deploy, which happens on every merge ([0009](0009-test-environment.md)); questions edited
  in `/admin` last until then.
- `questions.jsonl` has to be uploaded to the bucket by hand once, and again for newer questions.
- The cached LLM text is kept separately and survives deploys ([0008](0008-cached-llm-text-in-dynamodb.md)).
