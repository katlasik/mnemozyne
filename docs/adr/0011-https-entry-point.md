# 0011. HTTPS entry point

- Status: Accepted (issue #1, decision 3); password scope amended by [0019](0019-password-for-test-and-previews-prod-waits-for-accounts.md); CloudFront in front for test and production added by [0026](0026-frontend-through-cloudfront.md)
- Date: 2026-12-19
- Discussion: https://github.com/katlasik/mnemozyne/issues/1

## Context

Fargate tasks get a new IP on every start, so Caddy with Let's Encrypt on the task would request a new certificate each time and hit rate limits (5 duplicate certificates per week).

## Options

1. **API Gateway HTTP API → VPC link → Cloud Map → app**: no fixed cost, HTTPS on an AWS-provided URL, 30 s per-request limit (fine: the app has no websockets or streaming).
2. **Application Load Balancer + ACM certificate + own domain**: simpler, ~$20/month even when idle.

The per-environment password moves into an axum middleware in the app either way.

## Decision

We will use API Gateway HTTP API → VPC link → Cloud Map → app (option 1), with the per-environment password checked by an axum middleware in the app. A custom domain can be attached later.

## Consequences

- No fixed cost while idle; an AWS-provided URL until a domain is attached.
- Requests must finish within 30 s and stay under 10 MB.
