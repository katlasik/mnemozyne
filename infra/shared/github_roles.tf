# Roles the build and test workflows sign in as with GitHub OIDC (no stored keys). The OIDC provider and the Terraform
# roles come from scripts/bootstrap-aws.sh. Both roles trust only workflow runs on main.

locals {
  # Start of the OIDC token's sub claim: GitHub's immutable subject (owner and repository ids after the names), the
  # same value as SUB_PREFIX in scripts/bootstrap-aws.sh.
  github_sub_prefix = "repo:katlasik@20473972/mnemozyne@1497636811"
  github_oidc_host  = "token.actions.githubusercontent.com"
  # ECS names of the test environment (modules/app_env with name = "test")
  test_prefix = "mnemozyne-test"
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

# Deploys the test environment and scales it up and down: new task definition revisions with the commit's images,
# service updates, and the end time in /mnemozyne/test/ends-at (written by the workflow, not Terraform, since the
# terraform-plan role may read no SSM parameter). Nothing else in ECS, and no secrets.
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
        Resource = "arn:aws:ecs:${data.aws_region.current.region}:${data.aws_caller_identity.current.account_id}:service/${aws_ecs_cluster.main.name}/test-*"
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
      {
        Effect   = "Allow"
        Action   = ["ssm:GetParameter", "ssm:PutParameter"]
        Resource = "arn:aws:ssm:${data.aws_region.current.region}:${data.aws_caller_identity.current.account_id}:parameter/mnemozyne/test/ends-at"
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
