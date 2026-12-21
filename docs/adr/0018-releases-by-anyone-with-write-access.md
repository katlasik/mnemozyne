# 0018. Releases by anyone with write access; CODEOWNERS review for risky paths

- Status: Accepted; who can push release tags amended by [0022](0022-release-tags-created-by-admins-only.md); release steps amended by [0026](0026-frontend-through-cloudfront.md)
- Date: 2026-12-19
- Discussion: https://github.com/katlasik/mnemozyne/issues/1 (decision 8)
- Supersedes: [0014](0014-production-releases.md); amends [0016](0016-infrastructure-changes-through-github-actions.md) (when `envs/prod` is applied)

## Context

0014 named one person (`katlasik`) as the required reviewer of the `production` environment. The maintainer prefers a rule based on rights rather than a name. GitHub environment reviewers must be listed users or teams, and teams exist only in organizations, so a personal repository cannot require "any collaborator with write access" as reviewers.

## Decision

**Releases**

- Pushing a `v*` tag starts the release; only people with write access can push tags.
- A tag ruleset on `v*` blocks moving and deleting release tags; only repository admins can bypass it.
- The `production` environment has no required reviewers. Its deployment policy allows only `v*` tags, and the prod AWS role trusts only that environment, so only release runs reach production.
- The release workflow: RDS snapshot → `terraform apply` for `envs/prod` → deploy → smoke check. Merging to `main` applies `shared` and `envs/test` only (amending 0016).

**Review before merge**

- `.github/CODEOWNERS` assigns `infra/`, `.github/workflows/` and `docs/adr/` to `@katlasik` (or a team, if the repository moves to an organization).
- Branch protection on `main` requires a code owner's review for PRs touching those paths. GitHub does not allow approving your own PR, so the maintainer merges their own such PRs with the admin bypass.
- GitHub environments do not read CODEOWNERS, so this gates what reaches `main`, not the release itself.

## Consequences

- Releasing follows repository permissions; the only name is in `CODEOWNERS`, for reviewing infrastructure, workflow and ADR changes.
- No second click after tagging: the tag push is the deliberate act, so a mistaken tag deploys. Recovery: tag a fixed version.
- If the repository moves to an organization, a team can be added as required reviewers to bring back a second click, in a new ADR.
