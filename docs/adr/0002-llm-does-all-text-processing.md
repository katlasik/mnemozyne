# 0002. The LLM does all natural-language text processing

- Status: Accepted
- Date: 2026-12-19 (recorded; the rule predates this ADR and lives in `CLAUDE.md`)

## Context

Judging spoken answers, preparing text for speech and cleaning up model replies all need an understanding of Polish text. Hand-written rules (regexes, word lists, inflection) break on real answers and pile up special cases.

## Decision

The app never parses, normalizes or rewrites natural-language text. Whenever text has to be understood or transformed, the app asks the LLM, and a wrong result is fixed by changing the prompt. Code only moves text around as opaque strings.

## Consequences

- Behaviour changes are prompt changes, not code changes.
- Every such step costs a model call, which drives the deployment design (see [0009](0009-prepared-spoken-text.md), [0003](0003-ecs-fargate-scale-to-zero.md)).
