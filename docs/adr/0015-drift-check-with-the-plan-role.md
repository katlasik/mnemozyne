# 0015. The weekly drift check runs as terraform-plan, which also trusts main

- Status: Accepted
- Date: 2026-12-21
- Discussion: https://github.com/katlasik/mnemozyne/issues/35
- Amends: [0012](0012-infrastructure-through-github-actions.md)

## Context

[0012](0012-infrastructure-through-github-actions.md) decided on a weekly drift check: a scheduled `plan` that opens
or updates an issue when AWS differs from the code. It didn't say which role the check signs in as.

A scheduled run happens on `main`, so its OIDC token's subject is `…:ref:refs/heads/main`. `terraform-plan` trusts
only `…:pull_request` tokens; `terraform-apply` trusts `main` but has `AdministratorAccess`, too much for a check that
only reads.

## Decision

- The drift check signs in as **`terraform-plan`**. `scripts/bootstrap-aws.sh` adds the `main` subject to that role's
  trust policy, next to `pull_request`, and the maintainer re-runs the script once in CloudShell to update it.
- The role keeps its permissions: read-only, no secrets, writes only Terraform lock files.
- The workflow runs weekly and on demand, plans `infra/shared` and `infra/envs/test`, and:
  - opens or updates one drift issue when a plan has changes, listing the resources that differ and linking the run
    (the full plan stays in the run's log, since the repository is public);
  - closes that issue when both plans are clean.
- Drift is never fixed by the check. The maintainer either reverts it with a PR that touches `infra/` (its plan shows
  what will be set back, the merge applies it) or changes the code to match AWS.

## Consequences

- Changes made outside Terraform show up within a week.
- Any workflow run on `main` can now use the read-only role, not only pull requests. It still can't change anything
  or read secrets.
- One more manual step: re-running the bootstrap script after this change.
