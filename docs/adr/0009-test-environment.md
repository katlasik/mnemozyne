# 0009. One environment, test: always on, deployed on every merge

- Status: Accepted
- Date: 2026-12-21 (compresses the earlier environment, test lifecycle and per-environment resource records)
- Discussion: https://github.com/katlasik/mnemozyne/issues/1

## Context

Changes need to be tried on AWS after they are merged. Production and per-PR preview environments were planned, but
nothing is deployed yet and they aren't needed for now. A test environment that has to be started by hand is usually
down when someone wants to look at it.

Scaling the app itself to zero on no traffic was considered: at zero tasks nothing receives the request that should
start it, so it would need an alarm on the request count (minutes of errors per cold start) or a Lambda that starts
the app. A single always-on app task is simpler.

## Decision

- There is **one environment, `test`**. Production and previews are out of scope until a later ADR adds them.
- The app runs **1 task all the time**; the Whisper and judge workers scale between 0 and N on their queues
  ([0004](0004-whisper-and-judge-requests-over-sqs.md)).
- **Every merge to `main`** that changes the app builds the images and the frontend, deploys the services and uploads
  the frontend ([0011](0011-entry-point-and-frontend.md)).
- Test has **its own resources**: VPC, ECS cluster, Cloud Map namespace, API, CloudFront distribution, queues, worker
  services, RDS database ([0010](0010-test-database-on-rds.md)), DynamoDB table, frontend bucket and roles, in the Terraform root `infra/envs/test`. Only the ECR repositories
  and the GitHub roles live in `infra/shared`, so a later environment can reuse the images without sharing anything
  else.
- **Network**: two public subnets in `eu-north-1a` and `eu-north-1b`; tasks get public IPs and reach AWS services
  without a NAT gateway (about $35 a month saved); security groups let in only the API's VPC link, and workers accept
  nothing. S3 and DynamoDB traffic goes through free gateway endpoints.

## Consequences

- A merged change is on test within minutes, without a manual step.
- The always-on app task costs about $17–31 a month on regular Fargate, depending on its size (about $5–9 on Fargate
  Spot), plus about $3.60 for its public IPv4 address; the database adds about $14 (est.). Workers cost only while
  they run.
- Adding production or previews later means new Terraform roots next to `infra/envs/test` and new ADRs.
