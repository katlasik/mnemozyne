# 0010. Production database

- Status: Accepted (issue #1, decision 2); test database amended by [0017](0017-test-database-is-throwaway.md)
- Date: 2026-12-19
- Discussion: https://github.com/katlasik/mnemozyne/issues/1

## Context

Fargate tasks have no lasting disk. Test and previews use a Postgres container (RDS takes 5–10 min to create or start).

## Options

1. **Postgres task with data on EFS**: ~$8/month, same setup as test; backups via `pg_dump` to S3.
2. **RDS `db.t4g.micro`**: ~$15/month, managed backups and upgrades.

## Decision

We will use RDS PostgreSQL (`db.t4g.micro`) for production (option 2). Test keeps a Postgres task with data on EFS; previews use a throwaway Postgres container.

## Consequences

- Managed backups with point-in-time restore; the release workflow takes a snapshot before each deploy ([0014](0014-production-releases.md)).
- Production differs from test and previews in its database; migrations must run against both kinds.
