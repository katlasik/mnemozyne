# 0014. Production releases

- Status: Proposed (issue #1, decision 8)
- Date: 2026-12-19
- Discussion: https://github.com/katlasik/mnemozyne/issues/1

## Context

Production must change only on purpose, with a backup before each change.

## Options

A release tag `v*` starts the workflow; a named reviewer approves it through the protected GitHub environment `production`; the workflow backs up the database, deploys and runs a smoke check. GitHub signs in to AWS with OIDC, with separate roles for build, preview, test and prod.

Open: who the reviewer is.

## Decision

Pending.
