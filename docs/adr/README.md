# Architecture decision records

Numbered records of how Mnemozyne is built and why ([0001](0001-record-architecture-decisions.md)). Discussion happens in GitHub issues; each record links to its issue. **Proposed** records list the options for an open question and become **Accepted** once it is answered. New records start from [template.md](template.md).

| # | Decision | Status |
|---|---|---|
| [0001](0001-record-architecture-decisions.md) | Record architecture decisions | Accepted |
| [0002](0002-llm-does-all-text-processing.md) | The LLM does all natural-language text processing | Accepted |
| [0003](0003-ecs-fargate-scale-to-zero.md) | Run on AWS ECS Fargate, with Whisper and judge scaling to zero | Accepted (amended by 0021) |
| [0004](0004-whisper-and-judge-requests-over-sqs.md) | Send Whisper and judge requests over SQS | Accepted |
| [0005](0005-audio-inline-in-messages.md) | Carry audio inline in SQS messages | Accepted |
| [0006](0006-external-services-behind-traits.md) | Put speech-to-text, judge and job transport behind traits | Accepted |
| [0007](0007-whisper-runs-on-the-server.md) | Run Whisper on the server, not in the browser | Accepted |
| [0008](0008-judge-with-local-model.md) | Judge answers with a small local model in Ollama | Accepted |
| [0009](0009-prepared-spoken-text.md) | Prepare spoken text and explanations in advance | Rejected |
| [0010](0010-production-database.md) | Production database | Accepted |
| [0011](0011-https-entry-point.md) | HTTPS entry point | Accepted (amended by 0019, 0026) |
| [0012](0012-whisper-model-and-size.md) | Whisper model and worker size | Accepted |
| [0013](0013-environments-and-timers.md) | Environments: production, on-demand test, PR previews | Accepted (amended by 0023, 0024) |
| [0014](0014-production-releases.md) | Production releases | Superseded by 0018 |
| [0015](0015-cached-llm-text-in-dynamodb.md) | Cache LLM-generated text in DynamoDB | Accepted |
| [0016](0016-infrastructure-changes-through-github-actions.md) | Change infrastructure only through GitHub Actions | Accepted (amended by 0018, 0020) |
| [0017](0017-test-database-is-throwaway.md) | Test database is throwaway, no EFS | Accepted (amended by 0023) |
| [0018](0018-releases-by-anyone-with-write-access.md) | Releases by anyone with write access; CODEOWNERS review for risky paths | Accepted (amended by 0022, 0026) |
| [0019](0019-password-for-test-and-previews-prod-waits-for-accounts.md) | Password only for test and previews; production waits for accounts | Accepted (amended by 0025) |
| [0020](0020-terraform-actions-from-dflook.md) | Use the dflook Terraform actions for plan and apply | Accepted |
| [0021](0021-region-is-eu-north-1.md) | Region is eu-north-1 | Accepted |
| [0022](0022-release-tags-created-by-admins-only.md) | Release tags are created by admins only | Accepted |
| [0023](0023-test-runs-all-the-time.md) | Test runs all the time; every merge deploys it | Accepted |
| [0024](0024-every-environment-has-its-own-resources.md) | Every environment has its own resources; each preview is an environment | Accepted |
| [0025](0025-test-and-previews-are-public.md) | Test and previews are public, without a password | Accepted |
| [0026](0026-frontend-through-cloudfront.md) | Serve the frontend through CloudFront in test and production | Accepted |
