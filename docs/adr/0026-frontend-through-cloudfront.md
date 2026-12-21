# 0026. Serve the frontend through CloudFront in test and production

- Status: Accepted
- Date: 2026-12-21
- Discussion: https://github.com/katlasik/mnemozyne/issues/1
- Amends: [0011](0011-https-entry-point.md) (API Gateway as the entry point),
  [0018](0018-releases-by-anyone-with-write-access.md) (steps of the release workflow)

## Context

The app container serves the built frontend (`frontend/dist`) for every path outside `/api/*`, through API Gateway
and the VPC link, with `Cache-Control: no-cache` on every file. That works and costs almost nothing today, but the
maintainer prefers a CDN in the long term: static files cached close to players, a single place for a custom domain
and its certificate later, and the app left to serve only the API.

## Decision

- **Test and production** each get an **S3 bucket** for the frontend (private, read only by CloudFront through
  origin access control) and a **CloudFront distribution** with two origins:
  - default: the bucket. Files under `/assets/` have content hashes in their names and are cached for a year
    (`immutable`); `index.html` is revalidated on every load. A CloudFront Function sends paths without a file
    extension (client-side routes such as `/admin`) to `/index.html`, so API errors are never replaced by the page.
  - `/api/*`: the environment's API Gateway, with caching off and the request passed through as it is.
- The browser sees one origin, so there is no CORS. The AWS-provided `*.cloudfront.net` URL is used until a custom
  domain is chosen.
- **Deploy**: the frontend is built once per commit, next to the images, and kept as a build artifact. Whatever
  deploys an environment uploads that commit's build to the environment's bucket, the hashed assets first and
  `index.html` last, and invalidates `/index.html`. Old assets stay for a while (bucket lifecycle rule), so open
  tabs keep working.
  - **Test**: on every merge to `main`, after the images ([0023](0023-test-runs-all-the-time.md)).
  - **Production**: the release workflow (`v*` tag) uploads the tagged commit's frontend after the services are
    deployed and before the smoke check: RDS snapshot → `terraform apply` for `envs/prod` → deploy services →
    upload frontend and invalidate → smoke check. The release role may write only to the production bucket and
    invalidate only the production distribution.
- **Previews** have no CDN: the app keeps serving the frontend through API Gateway, as it must for self-hosted and
  desktop builds anyway ([0006](0006-external-services-behind-traits.md)).

## Consequences

- Static files no longer reach the app task; repeat visits load assets from the browser cache or the edge.
- CloudFront's free tier (1 TB out and 10 million requests a month) covers expected traffic; S3 costs cents.
- Two ways to serve the frontend: CloudFront in test and production, the app in previews, self-hosted and desktop.
  The app image keeps the built frontend.
- The API Gateway URL stays reachable directly, bypassing CloudFront. That's harmless while everything is public
  ([0025](0025-test-and-previews-are-public.md)); with accounts it may need restricting.
- Requests to `/api/*` still have to finish within 30 s, CloudFront's default origin timeout and API Gateway's
  limit.
- The deploy role needs `s3:PutObject` on the environment's frontend bucket and `cloudfront:CreateInvalidation` on
  its distribution.
- A custom domain needs an ACM certificate in `us-east-1`. The account is locked to `eu-north-1`
  ([0021](0021-region-is-eu-north-1.md)), so whether that is allowed must be checked first; CloudFront itself is a
  global service and must also pass that lock on the first apply.
