# 0033. The app restarts after the database password rotates

- Status: Accepted
- Date: 2026-12-29
- Discussion: https://github.com/katlasik/mnemozyne/issues/95

## Context

RDS manages test's master password in Secrets Manager ([0010](0010-test-database-on-rds.md)) and rotates it every
7 days. ECS hands the password to the app task as `PGPASSWORD` only when the task starts, so a task that is
already running keeps the old password. After the first rotation on 2026-12-29, every new connection failed with
`password authentication failed` and the game showed no questions until the app was restarted by hand.

The options were: the app reads the secret itself on every new connection; restart the app after each rotation;
rotate rarely; or a password of our own that never rotates. The maintainer chose the restart.

## Decision

- An **EventBridge rule** matches Secrets Manager's `RotationSucceeded` event (delivered through CloudTrail) for
  the database's secret and runs a small Python Lambda, `restart-app`.
- The Lambda calls `ecs:UpdateService --force-new-deployment` on the `app` service. The new task reads the
  current password; ECS stops the old one once the new one is running.
- The app code and the 7-day rotation stay as they are.

## Consequences

- A rotation no longer leaves the game without questions until someone notices.
- Between the rotation and the new task starting (a minute or two), requests that open a new connection to the
  database fail, every 7 days. Connections already open keep working.
- One more Lambda and rule in test, both free at this volume.
