# 0016. Change infrastructure only through GitHub Actions

- Status: Accepted; when `envs/prod` is applied amended by [0018](0018-releases-by-anyone-with-write-access.md); plan and apply actions amended by [0020](0020-terraform-actions-from-dflook.md)
- Date: 2026-12-19
- Discussion: https://github.com/katlasik/mnemozyne/issues/1 (decision 10)

## Context

Terraform needs AWS credentials. Running it from a laptop or an agent's machine means long-lived or locally stored credentials and changes nobody else sees before they happen. The maintainer chose to keep AWS credentials out of local machines and to see the Terraform diff on pull requests.

## Decision

Terraform runs only in GitHub Actions, signed in with OIDC (no stored keys).

- **One-time bootstrap by hand** (AWS CloudShell, commands in the README): the GitHub OIDC provider, a state bucket (S3 with native state locking) and two roles: `terraform-plan` (read-only, plus reading state) and `terraform-apply`.
- **Pull requests that touch `infra/`**: a workflow runs `terraform fmt -check`, `validate` and `plan` for each root (`shared`, `envs/test`, `envs/prod`) with the `terraform-plan` role, and posts the plan as one PR comment (updated on each push): a summary of adds / changes / destroys per root and the full plan in a collapsed block. A plan that destroys or replaces resources is called out at the top.
- **Merge to `main`**: `terraform apply` with the `terraform-apply` role for `shared` and `envs/test`; `envs/prod` waits for approval in the `production` environment ([0014](0014-production-releases.md)).
- **Weekly drift check**: a scheduled `plan`; if it finds changes made outside Terraform, it opens or updates an issue.
- The plan role trusts only `pull_request` tokens from this repository and the apply role only `main` and the `production` environment; fork PRs get no AWS access.

## Consequences

- Every infrastructure change is reviewed as a diff on its PR before it happens.
- Fixing a failed apply takes a commit and a workflow run instead of a local command.
- PR code runs with the plan role, so that role must stay read-only and must not read secrets (`ssm:GetParameter` on SecureStrings is excluded).
- On AWS's free plan, some services may be limited; if a plan or apply hits such a limit, the account must be upgraded.
