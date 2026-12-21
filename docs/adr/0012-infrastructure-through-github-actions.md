# 0012. Change infrastructure only through GitHub Actions, with code-owner review

- Status: Accepted
- Date: 2026-12-19, compressed 2026-12-21
- Discussion: https://github.com/katlasik/mnemozyne/issues/1, https://github.com/katlasik/mnemozyne/issues/18

## Context

Terraform needs AWS credentials. Running it from a laptop or an agent's machine means long-lived or locally stored
credentials and changes nobody sees before they happen. The maintainer wants no AWS credentials on local machines and
the Terraform diff on every pull request.

## Decision

**Terraform runs only in GitHub Actions**, signed in with OIDC (no stored keys).

- **Bootstrap once, by hand** (`scripts/bootstrap-aws.sh`, in AWS CloudShell): the GitHub OIDC provider, the state
  bucket (S3 with native locking) and two roles. `terraform-plan` is read-only, can't read secrets and trusts only
  pull-request runs of this repository (fork PRs get no AWS access). `terraform-apply` trusts only runs on `main`.
- **Pull requests that touch `infra/`**: `fmt -check`, `validate` and `plan` for each root (`shared`, `envs/test`),
  posted as one PR comment that is updated on each push; destroys and replacements are called out at the top.
- **Merge to `main`**: `apply` for `shared` and `envs/test`, only if the plan equals the one reviewed on the PR.
- **Weekly drift check**: a scheduled `plan`; changes made outside Terraform open or update an issue.
- The workflow uses the `dflook/terraform-*` actions. Every action is pinned to a full commit SHA, and bumps go
  through reviewed PRs, because they run with the apply role's token.
- Build and deploy workflows use their own roles (`github-build`, `github-test`), created by `infra/shared` and
  limited to what they push or deploy.

**Code-owner review**: `.github/CODEOWNERS` assigns `infra/`, `.github/workflows/`, `docs/adr/` and the file itself
to the maintainer, and `main` requires a code owner's review for those paths. The maintainer merges their own such
PRs with the admin bypass, since GitHub doesn't allow approving your own PR.

## Consequences

- Every infrastructure change is reviewed as a diff before it happens; fixing a failed apply takes a commit and a
  workflow run.
- PR code runs with the plan role, so it must stay read-only and unable to read secrets; it can read the Terraform
  state, so secrets must stay out of the state.
- Third-party actions hold the apply role's token; the SHA pins limit that risk.
