# 0013. Environments: production, on-demand test, PR previews

- Status: Accepted (issue #1, decisions 6 and 7); test data amended by [0017](0017-test-database-is-throwaway.md); test's lifecycle amended by [0023](0023-test-runs-all-the-time.md); previews' resources amended by [0024](0024-every-environment-has-its-own-resources.md)
- Date: 2026-12-19
- Discussion: https://github.com/katlasik/mnemozyne/issues/1

## Context

Changes need to be tried before release, without paying for idle environments.

## Options

- **Production**: app always on; Whisper and judge scale with their queues.
- **Test**: started by the "Start test" workflow; everything scales to 0 30 min after it is ready (re-running extends it); data kept on EFS.
- **PR previews**: started on demand (label, comment or manual run); app + db services from `:pr-N-sha` images on Fargate Spot; deleted 30 min after ready or when the PR closes; use test's queues and workers.
- A scheduled job every 15 min enforces end times.

## Decision

- Production, test and previews as described above.
- PR previews start with a **`/preview` comment** on the PR; the workflow runs only when the commenter has write access, and commenting again extends the preview. (The `@claude` workflow reacts only to comments mentioning `@claude`, so the two don't collide.)
- Test and previews close **30 min after ready**, extendable by re-running "Start test" or commenting `/preview` again.
- Whisper and judge workers go to **0 tasks after 15 min** with no jobs.

## Consequences

- The preview workflow must check the commenter's permission before using AWS credentials.
- Idle environments cost almost nothing; a long testing session needs an extension.
