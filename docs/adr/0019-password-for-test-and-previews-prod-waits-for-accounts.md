# 0019. Password only for test and previews; production waits for accounts

- Status: Accepted; where the password hash comes from amended by [0025](0025-caddy-hashes-the-password-at-start.md)
- Date: 2026-12-19
- Discussion: https://github.com/katlasik/mnemozyne/issues/1
- Amends: [0011](0011-https-entry-point.md) (password in every environment)

## Context

0011 put one shared password in front of every environment, checked by an axum middleware in the app. The maintainer wants the password only for test and previews, and proper ("normal") security in the app later.

A password on the gateway itself was considered. The browser's login dialog needs `WWW-Authenticate: Basic` on the 401, which HTTP APIs cannot add; REST APIs can, but reach private services only through a load balancer (an internal ALB via VPC link v2 since November 2025), ~$16–20/month fixed, about $18/month more than the HTTP API. The same login is possible for free inside the environment, either as a middleware in the app or as a Caddy sidecar in the app task.

## Decision

- The entry point stays as in 0011: API Gateway HTTP API → VPC link → Cloud Map → app task. The axum middleware planned in 0011 is dropped.
- **Test and previews:** a **Caddy sidecar** in the app task checks Basic credentials (`basic_auth`) and proxies to the app on `localhost:3000`. Cloud Map registers Caddy's port, so every request passes through it. API Gateway terminates HTTPS, so Caddy serves plain HTTP and needs no certificates. SSM holds the environment's password (SecureString, for testers) and its bcrypt hash, which ECS injects into Caddy.
- **Production** task definitions have no sidecar; Cloud Map registers the app's port directly.
- **Production is not public until the app has proper accounts** (a later decision). Until then only test and previews run; the production resources (RDS, prod services, prod API) are not created.

## Consequences

- The browser shows its usual login dialog in test and previews; no app code for this temporary lock, so desktop and self-hosted builds are unaffected and real accounts can be added to the app later without it.
- One more container (the official `caddy` image) in test and preview tasks; the task may need slightly more CPU/memory (about a cent per hour while running, est.).
- Test and preview task definitions differ from production's; the deploy workflows fail if the password is missing, so no test or preview runs without the sidecar's check.
- No production costs until production launches.
- Accounts for the app need their own ADR before production can launch.
