# 0032. A manual Terraform apply on `main` without a reviewed plan, for applies a re-run can't fix

- Status: Accepted
- Date: 2026-12-27
- Discussion: https://github.com/katlasik/mnemozyne/issues/95

## Context

[0012](0012-infrastructure-through-github-actions.md) applies a merge to `main` only if the plan equals the one
reviewed on the PR. When another apply changes the state after a PR was planned (two infrastructure PRs merged close
together, as #100 and #101 were), the apply fails and re-running it can't pass, because the reviewed plan no longer
matches. The only fix was a new PR touching `infra/` just to get a fresh plan reviewed (#102), and test stayed on the
old version meanwhile. Temporary errors (throttling, timeouts, no capacity) already pass with "Re-run failed jobs".

A reviewed manual apply (plan, approval in a GitHub environment, apply of the saved plan) would keep 0012's review,
but `terraform-apply` trusts only the OIDC subject of runs on `main`, and an environment changes that subject. That
needs a one-time change of the role's trust policy by hand. The maintainer chose the variant without that change.

## Decision

We will let the `Terraform` workflow run by hand (`workflow_dispatch`) on `main`. It applies `infra/shared`, then
`infra/envs/test`, at the head of `main` with `auto_approve`, so it applies the plan of that moment without comparing it
to a PR's comment, and then starts `Deploy test`. The plan is in the apply step's log.

`Deploy test` accepts a commit when the latest `push` or `workflow_dispatch` run of `Terraform` for it succeeded, so a
successful manual apply makes up for a failed push run.

This refines 0012: everything else in it stays.

## Consequences

- A stale plan is fixed with one click instead of a new PR, and test is deployed right after.
- A manual run applies whatever the code on `main` and the state in AWS differ by at that moment, with no review
  step. Every change in it was reviewed as code on its PR, but not as that exact diff: drift made outside Terraform
  (which the weekly check reports, [0015](0015-drift-check-with-the-plan-role.md)) is set back without being seen
  first. Only people with write access can start it.
- No change to AWS or to the repository's settings is needed.
