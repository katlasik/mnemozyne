# Roles the build and deploy workflows sign in as with GitHub OIDC (ADR 0012). The OIDC provider and the Terraform
# roles come from scripts/bootstrap-aws.sh. Both roles trust only runs on main (pushes and workflow_dispatch), and
# the jobs using them must not set a GitHub environment: that changes the token's sub claim to environment:<name>.

locals {
  # Start of the OIDC token's sub claim: GitHub's immutable subject (owner and repository ids after the names), the
  # same value as SUB_PREFIX in scripts/bootstrap-aws.sh
  github_sub_prefix = "repo:katlasik@20473972/mnemozyne@1497636811"
  github_oidc_host  = "token.actions.githubusercontent.com"
  account_id        = data.aws_caller_identity.current.account_id
  region            = data.aws_region.current.region
  # Prefix of the test environment's names (infra/envs/test): its ECS cluster, services and roles
  test_prefix = "mnemozyne-test"
}

data "aws_caller_identity" "current" {}

data "aws_region" "current" {}

data "aws_iam_openid_connect_provider" "github" {
  url = "https://${local.github_oidc_host}"
}

data "aws_iam_policy_document" "github_main" {
  statement {
    actions = ["sts:AssumeRoleWithWebIdentity"]

    principals {
      type        = "Federated"
      identifiers = [data.aws_iam_openid_connect_provider.github.arn]
    }

    condition {
      test     = "StringEquals"
      variable = "${local.github_oidc_host}:aud"
      values   = ["sts.amazonaws.com"]
    }

    condition {
      test     = "StringEquals"
      variable = "${local.github_oidc_host}:sub"
      values   = ["${local.github_sub_prefix}:ref:refs/heads/main"]
    }
  }
}

# Pushes images to the mnemozyne/* repositories (step 7a's build workflow)
resource "aws_iam_role" "github_build" {
  name               = "github-build"
  assume_role_policy = data.aws_iam_policy_document.github_main.json
}

resource "aws_iam_role_policy" "github_build" {
  name = "push-images"
  role = aws_iam_role.github_build.id
  policy = jsonencode({
    Version = "2012-10-17"
    Statement = [
      {
        # Doesn't support resource-level permissions
        Effect   = "Allow"
        Action   = ["ecr:GetAuthorizationToken"]
        Resource = "*"
      },
      {
        Effect = "Allow"
        Action = [
          "ecr:BatchCheckLayerAvailability",
          "ecr:BatchGetImage",
          "ecr:CompleteLayerUpload",
          "ecr:DescribeImages",
          "ecr:GetDownloadUrlForLayer",
          "ecr:InitiateLayerUpload",
          "ecr:PutImage",
          "ecr:UploadLayerPart",
        ]
        Resource = [for repo in aws_ecr_repository.image : repo.arn]
      },
    ]
  })
}

# Deploys test after each merge (ADR 0009, step 7b): new task definition revisions with the commit's images and
# service updates in test's cluster. No secrets. The frontend bucket and the CloudFront distribution exist only in
# infra/envs/test, so that root grants this role access to them.
resource "aws_iam_role" "github_test" {
  name               = "github-test"
  assume_role_policy = data.aws_iam_policy_document.github_main.json
}

resource "aws_iam_role_policy" "github_test" {
  name = "deploy-test"
  role = aws_iam_role.github_test.id
  policy = jsonencode({
    Version = "2012-10-17"
    Statement = [
      {
        # Don't support resource-level permissions
        Effect   = "Allow"
        Action   = ["ecs:DescribeTaskDefinition", "ecs:RegisterTaskDefinition"]
        Resource = "*"
      },
      {
        # describe-task-definition --include TAGS reads the tags with it
        Effect   = "Allow"
        Action   = ["ecs:ListTagsForResource"]
        Resource = "arn:aws:ecs:${local.region}:${local.account_id}:task-definition/${local.test_prefix}-*"
      },
      {
        # Registering a task definition with tags also tags it
        Effect    = "Allow"
        Action    = ["ecs:TagResource"]
        Resource  = "arn:aws:ecs:${local.region}:${local.account_id}:task-definition/${local.test_prefix}-*"
        Condition = { StringEquals = { "ecs:CreateAction" = "RegisterTaskDefinition" } }
      },
      {
        Effect   = "Allow"
        Action   = ["ecs:DescribeServices", "ecs:UpdateService"]
        Resource = "arn:aws:ecs:${local.region}:${local.account_id}:service/${local.test_prefix}/*"
      },
      {
        # The task and execution roles named in the task definitions
        Effect    = "Allow"
        Action    = ["iam:PassRole"]
        Resource  = "arn:aws:iam::${local.account_id}:role/${local.test_prefix}-*"
        Condition = { StringEquals = { "iam:PassedToService" = "ecs-tasks.amazonaws.com" } }
      },
      {
        # Checks that the commit's images exist before deploying them
        Effect   = "Allow"
        Action   = ["ecr:DescribeImages"]
        Resource = [for repo in aws_ecr_repository.image : repo.arn]
      },
    ]
  })
}

output "github_build_role_arn" {
  description = "Set as the AWS_ROLE_GITHUB_BUILD repository variable"
  value       = aws_iam_role.github_build.arn
}

output "github_test_role_arn" {
  description = "Set as the AWS_ROLE_GITHUB_TEST repository variable"
  value       = aws_iam_role.github_test.arn
}
