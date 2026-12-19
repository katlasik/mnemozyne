# 0015. Cache LLM-generated text in DynamoDB

- Status: Accepted
- Date: 2026-12-19
- Discussion: https://github.com/katlasik/mnemozyne/issues/1 (decision 5)

## Context

While playing, the app asks the LLM to rewrite every spoken line for Piper (`speakable`) and to write the correct-answer sentence after a wrong answer (`fact`). Neither depends on what the player said, so the results can be reused. Generating them live costs ~100–200 model calls per game instead of ~40 (only the judge). Prepared columns filled by a `prepare` command ([0009](0009-prepared-spoken-text.md)) were considered; a cache filled on first use needs no migration, no prepare step and no regeneration on save.

## Options

1. Cache table in Postgres: no new service, works for desktop later.
2. DynamoDB on-demand table: pennies a month, serverless, AWS only.
3. Redis (ElastiCache / Valkey): fastest, but ~$6–15/month fixed and another service in the VPC.

## Decision

We will cache LLM-generated text in a DynamoDB on-demand table, filled on first use, behind a `TextCache` trait (`get` / `put`), in line with [0006](0006-external-services-behind-traits.md).

- Key: hash of (prompt name, prompt version, input text), e.g. the line to speak, or the question with its correct answer.
- On a miss: call the LLM, store the result, return it. Editing a question in `/admin` changes its hash, so it is regenerated on next use; changing a prompt bumps its version.
- An optional warm-up command can fill the cache ahead of time.
- The app task role may only `GetItem` / `PutItem` on its own environment's table. The AWS SDK client sits behind the `aws` Cargo feature.

## Consequences

- ~40 model calls per game; spoken text stays consistent between games.
- One more AWS resource per environment (cost: pennies).
- Self-hosted and desktop builds need another `TextCache` implementation (in memory, or a Postgres/SQLite table).
- Cached text cannot be reviewed in `/admin` unless a view is added later.
