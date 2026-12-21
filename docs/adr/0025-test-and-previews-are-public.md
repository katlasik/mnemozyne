# 0025. Test and previews are public, without a password

- Status: Accepted
- Date: 2026-12-21
- Discussion: https://github.com/katlasik/mnemozyne/issues/1
- Amends: [0019](0019-password-for-test-and-previews-prod-waits-for-accounts.md) (password for test and previews)

## Context

0019 put a Caddy sidecar with a shared password in front of test and previews. It costs a container, an image,
SSM parameters and a setup script, and with the frontend moving to CloudFront ([0026](0026-frontend-through-cloudfront.md))
static files would no longer pass through Caddy, so the check would have to move to the edge as well. The maintainer
wants test to be usable by anyone, with real authentication added to the app later.

## Decision

- Test and previews have no password. The Caddy sidecar, the `caddy` image and ECR repository,
  `scripts/set-basic-auth.sh` and the SSM password parameters are removed. Cloud Map registers the app's port in
  every environment.
- Production still isn't launched until the app has accounts (0019); that part of 0019 stands.

## Consequences

- Anyone with the URL can play in test and previews, and so can bots. What limits cost and load: the API's
  throttling (20 requests/s, bursts of 40, per environment) and the maximum number of worker tasks
  (`max_workers`).
- `/admin` is open in test and previews, so anyone can edit or delete questions until the next deploy reseeds the
  database ([0017](0017-test-database-is-throwaway.md), [0023](0023-test-runs-all-the-time.md)). Dev-bar reports
  (`/api/reports`) are for local development only and are not served on AWS.
- Fewer moving parts: no sidecar, no secrets to set up before the first deploy, one image less to build.
- Authentication in the app needs its own ADR, before production launches.
