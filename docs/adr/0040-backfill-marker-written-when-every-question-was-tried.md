# 0040. The backfill marker is written once every question was tried

- Status: Accepted
- Date: 2026-12-30
- Discussion: https://github.com/katlasik/mnemozyne/issues/113

## Context

Under [0039](0039-texts-prepared-when-a-question-is-saved.md) the app writes the backfill marker only when the LLM
prepared every question. Without it the next start backfills again. The first backfill on test failed on questions
whose speech rewrite was cut off at its reply limit. A failure like that comes back every time, so the backfill would
run again on every app start (every deploy). Each run starts the on-demand 16 vCPU judge
([0038](0038-judge-on-an-on-demand-16-vcpu-fargate-task.md)) only to fail on the same texts.

## Decision

This amends 0039: **the app writes the marker once the backfill has tried every question**, including the ones the LLM
could not prepare. It logs how many those were. That matches how the preparer already treats a question it can't
prepare: the text is spoken as written, and the question is tried again when a round picks it or it is saved.

## Consequences

- A start after a finished backfill does nothing, even when some questions failed.
- A question that failed for a passing reason (the judge stopped halfway, a timeout) is no longer retried on the next
  start either. It is prepared when picked or saved, or by a backfill by hand
  (`POST /api/admin/questions/prepare`), which ignores the marker.
- If the app stops before the backfill has tried every question, there is still no marker, and the next start begins
  again, as in 0039.
