# 0019. Test's database keeps 1 day of backups, the free plan's limit

- Status: Accepted
- Date: 2026-12-22
- Discussion: https://github.com/katlasik/mnemozyne/issues/35
- Amends: [0010](0010-test-database-on-rds.md)

## Context

[0010](0010-test-database-on-rds.md) keeps test's automated RDS backups for 7 days. The AWS account is on the free
plan, and the first apply of test failed when creating the instance: `FreeTierRestrictionError: The specified backup
retention period exceeds the maximum available to free tier customers.` The alternative was upgrading the account's
plan.

## Decision

- We keep test's automated backups for **1 day** (`backup_retention_period = 1`) and stay on the free plan.
- If the account's plan is upgraded later, a new ADR can raise it back to 7 days.

## Consequences

- A bad edit to the questions can be undone from a backup only within about a day (point-in-time restore inside that
  window). After that, the questions are lost unless someone noted them elsewhere.
- The final snapshot taken if the instance is ever deleted ([0010](0010-test-database-on-rds.md)) doesn't change.
