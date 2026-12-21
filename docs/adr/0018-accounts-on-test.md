# 0018. Accounts on test: open registration, secure cookie, logins end on restart

- Status: Accepted
- Date: 2026-12-21
- Discussion: https://github.com/katlasik/mnemozyne/issues/35
- Amends: [0011](0011-entry-point-and-frontend.md)

## Context

[0011](0011-entry-point-and-frontend.md) made test public with no password, with `/admin` open to anyone and accounts
left to a later ADR. Since #38 the app has accounts: anyone can register (`/api/auth/register`), a login is a signed
token in a cookie, and adding, editing or deleting questions on `/questions` needs a login (any account). Reading
questions and playing need none.

The token is signed with `JWT_SECRET`. When it is unset, the server picks a random secret at start, so every login ends
when the task is replaced: on every deploy and every Fargate Spot interruption ([0014](0014-fargate-spot.md)). Keeping
logins across restarts would mean a secret in Secrets Manager, passed to the task by ARN and kept out of the Terraform
state.

## Decision

- **Registration stays open** on test, and **any logged-in player may add, edit or delete questions**. Limiting edits
  (for example to `admin`) is app work for later.
- **No `JWT_SECRET` on test** for now: the app uses a random secret per task, and players log in again after a deploy
  or a Spot replacement. Nothing about accounts goes into Secrets Manager or the Terraform state.
- The app task sets **`COOKIE_SECURE=true`**: test is reached only over HTTPS through CloudFront, so the browser never
  sends the login cookie over plain HTTP.

## Consequences

- Nothing secret to manage for accounts; a persistent `JWT_SECRET` can be added later without other changes.
- Every deploy and every Spot interruption logs everyone out.
- Anyone can register and change questions; a bad change can be undone from the database's backups
  ([0010](0010-test-database-on-rds.md)).
- Calling the API Gateway URL directly (bypassing CloudFront) still uses HTTPS, so the secure cookie works there too.
