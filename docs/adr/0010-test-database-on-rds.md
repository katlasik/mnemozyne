# 0010. Test's database is RDS PostgreSQL; the app starts with no questions

- Status: Accepted
- Date: 2026-12-19, updated 2026-12-21
- Discussion: https://github.com/katlasik/mnemozyne/issues/1

## Context

Fargate tasks have no lasting disk. Test is redeployed on every merge ([0009](0009-test-environment.md)). The app
starts with no questions: there is no question bank to load, and questions are added by hand in `/admin`, so they
must survive deploys.

## Options

1. A Postgres container in the app task: free, but its data is lost on every deploy. Questions added by hand would
   last only until the next merge.
2. A Postgres container with its data on EFS: about $1–3 a month for a small database (est.), but more to get right
   (a single writer, file locking, backups by hand).
3. RDS PostgreSQL `db.t4g.micro`: about $14 a month with 20 GB of storage (est.), with managed backups and upgrades.

## Decision

- Test's database is **RDS PostgreSQL** on a `db.t4g.micro` instance with 20 GB of storage, in a single
  availability zone (option 3).
- It sits in test's VPC, is **not publicly accessible**, and its security group accepts connections only from the
  app task. Connections use TLS.
- RDS manages the master password in Secrets Manager, so it never appears in Terraform state or in the repository;
  the app task receives it from there.
- Automated backups are kept for 7 days.
- The app applies its migrations on start. It **starts with an empty `questions` table**; nothing is loaded
  automatically, on AWS or locally.

## Consequences

- Questions added in `/admin` survive deploys and restarts; a bad edit can be undone from a backup.
- Creating the instance takes 5–10 minutes, once.
- The fixed cost of test grows by about $14 a month, plus $0.40 for the secret (est.).
- A new environment, or a fresh local database, has no questions until someone adds them.
