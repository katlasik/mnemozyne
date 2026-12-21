# Roles the build and test workflows sign in as with GitHub OIDC (no stored keys). The OIDC provider and the Terraform
# roles come from scripts/bootstrap-aws.sh. Both roles trust only workflow runs on main.

locals {
  # Start of the OIDC token's sub claim: GitHub's immutable subject (owner and repository ids after the names), the
  # same value as SUB_PREFIX in scripts/bootstrap-aws.sh.
  github_sub_prefix = "repo:katlasik@20473972/mnemozyne@1497636811"
  github_oidc_host  = "token.actions.githubusercontent.com"
  # Prefix of the test environment's names (modules/app_env with name = "test"): its ECS cluster and its roles
  test_prefix      = "mnemozyne-test"
  test_cluster_arn = "arn:aws:ecs:${data.aws_region.current.region}:${data.aws_caller_identity.current.account_id}:cluster/${local.test_prefix}"
}

data "aws_caller_identity" "current" {}

data "aws_region" "current" {}

data "aws_iam_policy_document" "github_main" {
  statement {
    actions = ["sts:AssumeRoleWithWebIdentity"]

    principals {
      type        = "Federated"
      identifiers = ["arn:aws:iam::${data.aws_caller_identity.current.account_id}:oidc-provider/${local.github_oidc_host}"]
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

# Pushes images to the mnemozyne/* repositories.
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
          "ecr:InitiateLayerUpload",
          "ecr:PutImage",
          "ecr:UploadLayerPart",
        ]
        Resource = [for repo in aws_ecr_repository.image : repo.arn]
      },
    ]
  })
}

# Deploys the test environment from the build workflow after every push to main (ADR 0023): new task definition
# revisions with the commit's images and service updates in test's own cluster (ADR 0024). Nothing else in ECS, and
# no secrets. The trust is github_main, so the deploying job must not set a GitHub environment: that would change
# the token's sub claim from ref:refs/heads/main to environment:<name>.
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
        # These ECS actions don't support resource-level permissions.
        Effect   = "Allow"
        Action   = ["ecs:DescribeTaskDefinition", "ecs:RegisterTaskDefinition", "ecs:ListTaskDefinitions"]
        Resource = "*"
      },
      {
        Effect   = "Allow"
        Action   = ["ecs:DescribeServices", "ecs:UpdateService"]
        Resource = "arn:aws:ecs:${data.aws_region.current.region}:${data.aws_caller_identity.current.account_id}:service/${local.test_prefix}/*"
        Condition = {
          ArnEquals = { "ecs:cluster" = local.test_cluster_arn }
        }
      },
      {
        Effect   = "Allow"
        Action   = ["iam:PassRole"]
        Resource = "arn:aws:iam::${data.aws_caller_identity.current.account_id}:role/${local.test_prefix}-*"
        Condition = {
          StringEquals = { "iam:PassedToService" = "ecs-tasks.amazonaws.com" }
        }
      },
      {
        # Finds the newest image to deploy
        Effect   = "Allow"
        Action   = ["ecr:DescribeImages"]
        Resource = [for repo in aws_ecr_repository.image : repo.arn]
      },
      {
        # Finds the environment's URL to print
        Effect   = "Allow"
        Action   = ["apigateway:GET"]
        Resource = ["arn:aws:apigateway:${data.aws_region.current.region}::/apis", "arn:aws:apigateway:${data.aws_region.current.region}::/apis/*"]
      },
    ]
  })
}

output "github_build_role_arn" {
  description = "Set as the AWS_ROLE_BUILD repository variable"
  value       = aws_iam_role.github_build.arn
}

output "github_test_role_arn" {
  description = "Set as the AWS_ROLE_TEST repository variable"
  value       = aws_iam_role.github_test.arn
}
