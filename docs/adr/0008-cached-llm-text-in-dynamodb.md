# 0008. Cache LLM-generated text in DynamoDB

- Status: Accepted
- Date: 2026-12-19, compressed 2026-12-21
- Discussion: https://github.com/katlasik/mnemozyne/issues/1

## Context

While playing, the app asks the LLM to rewrite every spoken line for Piper (for example, numbers into words) and to
write the correct-answer sentence after a wrong answer. Neither depends on what the player said, so the results can
be reused. Generating them live costs about 100–200 model calls per game instead of about 40 (only the judge).

## Options

1. Prepared columns per question, filled by a command and regenerated when a question is saved in `/admin`. Rejected:
   it needs a migration, a prepare step and regeneration on every save.
2. A cache table in Postgres.
3. A DynamoDB on-demand table: pennies a month, serverless, AWS only.
4. Redis (ElastiCache or Valkey): fastest, but $6–15 a month fixed and another service.

## Decision

- LLM-generated text is cached in a **DynamoDB on-demand table**, filled on first use (option 3), behind the
  `TextCache` trait ([0005](0005-external-services-behind-traits.md)).
- The key is a hash of the model and the whole filled-in prompt, so editing a question, changing a prompt or switching
  the model leads to a new entry.
- The app may only read and write single items in its own environment's table.

## Consequences

- About 40 model calls per game, and spoken text stays the same between games.
- The cache outlives deploys, unlike the test database ([0010](0010-throwaway-test-database.md)).
- Builds without AWS use an in-memory cache.
- Cached text can't be reviewed in `/admin` unless a view is added later.
