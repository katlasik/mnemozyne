# 0022. Release tags are created by admins only

- Status: Accepted
- Date: 2026-12-20
- Discussion: https://github.com/katlasik/mnemozyne/issues/18
- Amends: [0018](0018-releases-by-anyone-with-write-access.md) (who can push `v*` tags)

## Context

0018 let anyone with write access release by pushing a `v*` tag. While setting up the repository rules, the maintainer chose to restrict tag creation to repository admins as well.

## Decision

We will make the `v*` tag ruleset restrict creation, updates and deletions, with repository admins as the only bypass. Where 0018 says people with write access can push tags, read repository admins. CODEOWNERS is narrowed to `infra/`, `.github/workflows/`, `docs/adr/` and `.github/CODEOWNERS`, and "Require review from Code Owners" is on for `main`.

## Consequences

- Only admins start a production release; the bot and other writers cannot.
- Tags are still the release trigger, so the `production` environment policy is unchanged.
