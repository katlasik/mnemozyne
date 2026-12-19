# 0010. Production database

- Status: Proposed (issue #1, decision 2)
- Date: 2026-12-19
- Discussion: https://github.com/katlasik/mnemozyne/issues/1

## Context

Fargate tasks have no lasting disk. Test and previews use a Postgres container (RDS takes 5–10 min to create or start).

## Options

1. **Postgres task with data on EFS**: ~$8/month, same setup as test; backups via `pg_dump` to S3.
2. **RDS `db.t4g.micro`**: ~$15/month, managed backups and upgrades.

## Decision

Pending.
