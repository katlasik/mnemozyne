# 0013. Environments: production, on-demand test, PR previews

- Status: Proposed (issue #1, decisions 6 and 7)
- Date: 2026-12-19
- Discussion: https://github.com/katlasik/mnemozyne/issues/1

## Context

Changes need to be tried before release, without paying for idle environments.

## Options

- **Production**: app always on; Whisper and judge scale with their queues.
- **Test**: started by the "Start test" workflow; everything scales to 0 30 min after it is ready (re-running extends it); data kept on EFS.
- **PR previews**: started by the `preview` label (alternatives: a `/preview` comment or a manual workflow run); app + db services from `:pr-N-sha` images on Fargate Spot; deleted 30 min after ready or when the PR closes; use test's queues and workers.
- A scheduled job every 15 min enforces end times.

## Decision

Pending.
