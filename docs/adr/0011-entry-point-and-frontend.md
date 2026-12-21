# 0011. Entry point: CloudFront for the frontend, API Gateway for the API; no password

- Status: Accepted
- Date: 2026-12-19, compressed 2026-12-21
- Discussion: https://github.com/katlasik/mnemozyne/issues/1

## Context

Fargate tasks get a new IP on every start, so a server on the task with its own Let's Encrypt certificate would ask
for a new certificate each time and hit rate limits. An Application Load Balancer costs about $20 a month even when
idle.

The frontend is static files. Serving them from the app means every file goes through the API's path and the app
image has to contain the built frontend. A CDN caches them close to players and is the natural place for a custom
domain later.

Test was planned behind a shared password (a proxy container in the app task). The maintainer prefers test to be
public, with real accounts in the app later.

## Options

- Entry: API Gateway HTTP API with a VPC link (no fixed cost, 30 s per request) or an ALB (about $20 a month).
- Frontend: served by the app, S3 alone (no HTTPS on the website endpoint, so no microphone access), or CloudFront in
  front of S3.

## Decision

- **CloudFront** is the entry point. It has two origins:
  - default: a **private S3 bucket** with the built frontend, readable only by CloudFront. Files under `/assets/` have
    content hashes in their names and are cached for a year; `index.html` is revalidated on every load. A CloudFront
    Function sends paths without a file extension (client-side routes such as `/admin`) to `/index.html`.
  - `/api/*`: the **API Gateway HTTP API**, uncached, which reaches the app through a VPC link and Cloud Map.
- The browser sees one origin, so there is no CORS. The AWS-provided `*.cloudfront.net` URL is used until a custom
  domain is chosen.
- **Frontend and backend are built separately.** The app image contains no frontend. The frontend is built once per
  commit as its own artifact; the deploy uploads the hashed assets first and `index.html` last, then invalidates
  `/index.html`. Old assets stay for a while (bucket lifecycle rule), so open tabs keep working.
- **No password**: test is public. The API's throttling (20 requests a second, bursts of 40) and the maximum number of
  worker tasks cap what the public can cost. Accounts in the app are a later ADR.

## Consequences

- Nothing costs money while idle; CloudFront's free tier (1 TB and 10 million requests a month) covers expected
  traffic, and S3 costs cents.
- Requests to `/api/*` must finish within 30 s and stay under 10 MB, which is why the warm-up endpoint answers
  "starting" and the browser asks again instead of waiting for a cold worker.
- `/admin` is open to anyone, so anyone can add, edit or delete questions; a bad change can be undone from the
  database's backups ([0010](0010-test-database-on-rds.md)).
- The API Gateway URL is reachable directly, bypassing CloudFront; harmless while everything is public.
- On one machine (development, self-hosted) the server serves the built frontend itself; on AWS it serves only the
  API.
- A custom domain needs an ACM certificate in `us-east-1`; whether the account's region lock allows that must be
  checked first ([0003](0003-ecs-fargate-in-eu-north-1.md)).
