# 0020. Use the dflook Terraform actions for plan and apply

- Status: Accepted
- Date: 2026-12-20
- Discussion: https://github.com/katlasik/mnemozyne/issues/1
- Amends: [0016](0016-infrastructure-changes-through-github-actions.md) (how the plan comment and the apply are produced)

## Context

0016 describes the plan comment and the apply but not how they are built. A hand-written `github-script` plus manual `-out` steps is code we would maintain. Ready-made actions exist, and the maintainer chose `dflook/terraform-plan` and `dflook/terraform-apply`.

## Decision

We will use `dflook/terraform-fmt-check`, `terraform-validate`, `terraform-plan` and `terraform-apply` in the Terraform workflow, each pinned to a full commit SHA (with the version in a comment) and updated through reviewed pull requests.

The other actions that run in the apply job (`actions/checkout`, `aws-actions/configure-aws-credentials`) are SHA-pinned the same way. `terraform-apply` runs without `auto_approve`: it applies only if the plan equals the one reviewed on the pull request, and fails otherwise.

- The behaviour in 0016 does not change: plan comment per root on pull requests, a warning on destroys, apply on `main`, OIDC only, fork PRs without AWS access.
- These actions run with the `terraform-apply` token on `main`, so they are third-party code with write access to AWS. The SHA pin and review of every bump are mandatory.

## Consequences

- Less workflow code to maintain; the comment format is used by many other projects.
- The apply role's token is exposed to a third-party action; a compromised release of it could change infrastructure, which the SHA pin limits.
