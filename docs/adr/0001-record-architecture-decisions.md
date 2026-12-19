# 0001. Record architecture decisions

- Status: Accepted
- Date: 2026-12-19
- Discussion: https://github.com/katlasik/mnemozyne/issues/1

## Context

Decisions about how Mnemozyne is built and deployed were being made in chat and in issue comments, where they are hard to find later and easy to lose when an issue is edited.

## Decision

We will keep architecture decisions as numbered records in `docs/adr/`, using `template.md` (context, options, decision, consequences).

- Discussion still happens in GitHub issues; an ADR links to its issue.
- An open question gets an ADR with status **Proposed** listing the options; when the maintainer answers in the issue, the ADR is updated to **Accepted** (or **Rejected**).
- Accepted ADRs are not rewritten; a changed decision gets a new ADR that supersedes the old one.
- Operational details (who reviews releases, which AWS account) stay in issues and the README, not in ADRs.

## Consequences

- One place to see what was decided and why.
- Each decision costs a small file and a commit.
