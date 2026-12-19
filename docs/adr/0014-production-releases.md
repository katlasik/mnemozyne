# 0014. Production releases

- Status: Superseded by [0018](0018-releases-by-anyone-with-write-access.md) (issue #1, decision 8)
- Date: 2026-12-19
- Discussion: https://github.com/katlasik/mnemozyne/issues/1

## Context

Production must change only on purpose, with a backup before each change.

## Options

A release tag `v*` starts the workflow; a named reviewer approves it through the protected GitHub environment `production`; the workflow backs up the database, deploys and runs a smoke check. GitHub signs in to AWS with OIDC, with separate roles for build, preview, test and prod.

## Decision

A release tag `v*` deploys to production after approval by **`katlasik`**, the only required reviewer of the GitHub environment `production`; self-review is allowed ("prevent self-review" off).

## Consequences

- One extra click per release guards against accidental tags.
- Releases wait for the maintainer to be available.
