# 0001. Record architecture decisions

- Status: Accepted
- Date: 2026-12-19, compressed 2026-12-21
- Discussion: https://github.com/katlasik/mnemozyne/issues/1

## Context

Decisions about how Mnemozyne is built and deployed were being made in chat and in issue comments, where they are
hard to find later and easy to lose when an issue is edited.

## Decision

We keep architecture decisions as numbered records in `docs/adr/`, using `template.md` (context, options, decision,
consequences). [`docs/architecture.md`](../architecture.md) describes the resulting system as a whole.

- Discussion happens in GitHub issues; an ADR links to its issue.
- An open question gets an ADR with status **Proposed** listing the options; when the maintainer answers, it becomes
  **Accepted** (or **Rejected**).
- Accepted ADRs are not rewritten; a changed decision gets a new ADR that supersedes the old one.
- Operational details (which AWS account, repository settings) stay in the README, not in ADRs.

On 2026-12-21, before anything was deployed, the records were compressed once: records that amended or duplicated
each other were merged and renumbered, and decisions about production and PR previews were removed, since only the
test environment is planned for now. The earlier records are in the git history.

## Consequences

- One place to see what was decided and why.
- Each decision costs a small file and a commit.
