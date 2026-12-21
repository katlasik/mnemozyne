# 0024. Every environment has its own resources; each preview is an environment

- Status: Accepted
- Date: 2026-12-21
- Discussion: https://github.com/katlasik/mnemozyne/issues/1#issuecomment-7910404852 (preview VPC:
  https://github.com/katlasik/mnemozyne/issues/1#issuecomment-7910465516)
- Amends: [0013](0013-environments-and-timers.md) (previews use test's queues and workers)

## Context

The first Terraform layout (`infra/shared`, #30) gave all environments one VPC, one ECS cluster and one Cloud Map
namespace, and 0013 let previews use test's queues and workers. Sharing has costs:

- The app reads replies from its environment's `replies` queue and deletes every message it receives, also replies
  meant for another app task. A preview and test running at the same time would take each other's replies, and
  those requests would time out.
- Permissions have to be limited by name patterns (`service/mnemozyne/test-*`) instead of by resource.
- Changing a shared resource for one environment can break the others.

A VPC, an internet gateway, gateway endpoints, an ECS cluster, a VPC link and a Cloud Map namespace cost nothing
while idle, so separate copies cost almost nothing.

## Decision

- **Each environment gets its own** VPC (public subnets, internet gateway, S3 and DynamoDB gateway endpoints), ECS
  cluster with its capacity providers, Cloud Map namespace, HTTP API and VPC link, SQS queues, Whisper and judge
  worker services, DynamoDB text cache, S3 bucket, log group, and task and execution roles. `modules/app_env`
  creates all of it.
- **Each PR preview is an environment of its own** (`pr-<n>`), created from the same module with its own Terraform
  state: its own cluster, namespace, API, queues, workers and storage. Its lifetime stays as in 0013: created on
  `/preview`, removed 30 min after it is ready or when the PR closes.
- **Test and production each have their own VPC; previews share one**, `mnemozyne-preview`, kept by its own
  Terraform root and applied on merge to `main`. A preview finds it by name instead of creating one, so creating and
  removing a preview is quicker and the number of previews isn't limited by the VPC quota. Each preview still has its
  own security groups.
- **Shared by all environments:** the ECR repositories (an image built once is deployed to test, previews and
  production) and the GitHub OIDC provider, Terraform roles and the `github-build` role.
- Roles that deploy an environment are limited by that environment's resources, e.g. `cluster/mnemozyne-test/*`,
  not by name patterns in a shared cluster.
- Names carry the environment: cluster `mnemozyne-<env>`, namespace `<env>.mnemozyne.internal`, queues
  `mnemozyne-<env>-*`.

## Consequences

- Environments cannot see or affect each other's traffic, queues or tasks; tearing one down removes all of it.
- Previews start slower than with shared resources: Terraform creates the environment (minutes, est.), and its
  workers start cold.
- Three VPCs in all (test, production, previews), within AWS's default of 5 per region. The limit on concurrent
  previews is now the HTTP API VPC link quota (10 per region by default, so 8 previews next to test and
  production); a quota increase is free.
- Previews share a network, so a preview's security groups are what keep it apart from the others.
- The preview workflow runs `terraform apply` and `destroy` for `pr-<n>`. It must use Terraform code from `main`
  only, never from the PR, and build the PR's images in a job without access to that role. How exactly is part of
  the preview workflow's own design.
- `infra/shared` (#30) shrinks to ECR and the GitHub roles; the VPC, cluster and namespace move into
  `modules/app_env`, which either creates its VPC (test, production) or finds the preview VPC by name.
- Within one environment the app still runs one task: several app tasks would share the `replies` queue
  (see [architecture](../architecture.md), "Open questions").
