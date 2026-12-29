# Roles the workflows sign in as with GitHub OIDC (ADR 0012). The OIDC provider and the Terraform roles come from
# scripts/bootstrap-aws.sh. The build and deploy roles trust only runs on main (pushes and workflow_dispatch), and the
# jobs using them must not set a GitHub environment: that changes the token's sub claim to environment:<name>. The
# bot's read-only role trusts only its environment (ADR 0021).

locals {
  # Start of the OIDC token's sub claim: GitHub's immutable subject (owner and repository ids after the names), the
  # same value as SUB_PREFIX in scripts/bootstrap-aws.sh
  github_sub_prefix = "repo:katlasik@20473972/mnemozyne@1497636811"
  github_oidc_host  = "token.actions.githubusercontent.com"
  account_id        = data.aws_caller_identity.current.account_id
  region            = data.aws_region.current.region
  # Prefix of the test environment's names (infra/envs/test): its ECS cluster, services, queues, alarms and roles
  test_prefix = "mnemozyne-test"
  # The GitHub environment the bot's job runs in on main; the maintainer limits it to the main branch (ADR 0021)
  bot_environment = "bot-aws-read"
  # The SSM parameter with the judge's newest AMI (ADR 0034), written by .github/workflows/ami.yml
  judge_ami_parameter = "/mnemozyne/judge-ami-id"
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

# Builds the judge's AMI (ADR 0034, .github/workflows/ami.yml): Packer launches a small instance from AWS's ECS GPU AMI,
# pulls the judge-gpu image onto it and saves it as an AMI; the workflow then points the launch template's SSM
# parameter at it and deletes older AMIs. The workflow derives this role's ARN from AWS_ACCOUNT_ID.
resource "aws_iam_role" "github_ami" {
  name               = "github-ami"
  assume_role_policy = data.aws_iam_policy_document.github_main.json
}

resource "aws_iam_role_policy" "github_ami" {
  name = "build-ami"
  role = aws_iam_role.github_ami.id
  policy = jsonencode({
    Version = "2012-10-17"
    Statement = [
      {
        # What Packer's amazon-ebs builder needs (its documented minimal policy); EC2 has no resource-level
        # permissions for most of these
        Effect = "Allow"
        Action = [
          "ec2:AttachVolume",
          "ec2:AuthorizeSecurityGroupIngress",
          "ec2:CreateImage",
          "ec2:CreateKeyPair",
          "ec2:CreateSecurityGroup",
          "ec2:CreateSnapshot",
          "ec2:CreateTags",
          "ec2:CreateVolume",
          "ec2:DeleteKeyPair",
          "ec2:DeleteSecurityGroup",
          "ec2:DeleteSnapshot",
          "ec2:DeleteVolume",
          "ec2:DeregisterImage",
          "ec2:DescribeImageAttribute",
          "ec2:DescribeImages",
          "ec2:DescribeInstanceStatus",
          "ec2:DescribeInstances",
          "ec2:DescribeRegions",
          "ec2:DescribeSecurityGroups",
          "ec2:DescribeSnapshots",
          "ec2:DescribeSubnets",
          "ec2:DescribeTags",
          "ec2:DescribeVolumes",
          "ec2:DescribeVpcs",
          "ec2:DetachVolume",
          "ec2:ModifyImageAttribute",
          "ec2:ModifyInstanceAttribute",
          "ec2:RegisterImage",
          "ec2:RunInstances",
          "ec2:StopInstances",
          "ec2:TerminateInstances",
        ]
        Resource = "*"
      },
      {
        # The base AMI's id, published by AWS
        Effect   = "Allow"
        Action   = ["ssm:GetParameter", "ssm:GetParameters"]
        Resource = "arn:aws:ssm:${local.region}::parameter/aws/service/ecs/optimized-ami/*"
      },
      {
        Effect   = "Allow"
        Action   = ["ssm:PutParameter"]
        Resource = "arn:aws:ssm:${local.region}:${local.account_id}:parameter${local.judge_ami_parameter}"
      },
      {
        # Doesn't support resource-level permissions
        Effect   = "Allow"
        Action   = ["ecr:GetAuthorizationToken"]
        Resource = "*"
      },
      {
        # The runner picks the newest image; the build instance pulls it with the runner's token
        Effect   = "Allow"
        Action   = ["ecr:BatchCheckLayerAvailability", "ecr:BatchGetImage", "ecr:DescribeImages", "ecr:GetDownloadUrlForLayer"]
        Resource = aws_ecr_repository.image["judge-gpu"].arn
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

data "aws_iam_policy_document" "github_bot" {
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
      values   = ["${local.github_sub_prefix}:environment:${local.bot_environment}"]
    }
  }
}

# Lets the bot read test's logs, services, queues and alarms while debugging (ADR 0021). Read only: no secrets,
# parameters, buckets or tables, and no write action.
resource "aws_iam_role" "github_bot_read" {
  name               = "github-bot-read"
  assume_role_policy = data.aws_iam_policy_document.github_bot.json
}

resource "aws_iam_role_policy" "github_bot_read" {
  name = "read-test"
  role = aws_iam_role.github_bot_read.id
  policy = jsonencode({
    Version = "2012-10-17"
    Statement = [
      {
        # Test's task logs and the cleanup Lambda's (/aws/lambda/mnemozyne-test-cleanup)
        Effect = "Allow"
        Action = [
          "logs:DescribeLogStreams",
          "logs:FilterLogEvents",
          "logs:GetLogEvents",
          "logs:StartQuery",
        ]
        Resource = [
          "arn:aws:logs:${local.region}:${local.account_id}:log-group:/ecs/${local.test_prefix}/*",
          "arn:aws:logs:${local.region}:${local.account_id}:log-group:/aws/lambda/${local.test_prefix}-*",
        ]
      },
      {
        # Don't support resource-level permissions
        Effect = "Allow"
        Action = [
          "cloudwatch:GetMetricData",
          "logs:DescribeLogGroups",
          "logs:GetQueryResults",
          "logs:StopQuery",
          "sqs:ListQueues",
        ]
        Resource = "*"
      },
      {
        Effect   = "Allow"
        Action   = ["ecs:DescribeServices"]
        Resource = "arn:aws:ecs:${local.region}:${local.account_id}:service/${local.test_prefix}/*"
      },
      {
        Effect   = "Allow"
        Action   = ["ecs:DescribeTasks"]
        Resource = "arn:aws:ecs:${local.region}:${local.account_id}:task/${local.test_prefix}/*"
      },
      {
        Effect    = "Allow"
        Action    = ["ecs:ListTasks"]
        Resource  = "*"
        Condition = { ArnEquals = { "ecs:cluster" = "arn:aws:ecs:${local.region}:${local.account_id}:cluster/${local.test_prefix}" } }
      },
      {
        # The job queues, their dead-letter queue and the app tasks' reply queues
        Effect   = "Allow"
        Action   = ["sqs:GetQueueAttributes"]
        Resource = "arn:aws:sqs:${local.region}:${local.account_id}:${local.test_prefix}-*"
      },
      {
        # The scaling alarms
        Effect   = "Allow"
        Action   = ["cloudwatch:DescribeAlarms"]
        Resource = "arn:aws:cloudwatch:${local.region}:${local.account_id}:alarm:${local.test_prefix}-*"
      },
      {
        # Test's dashboard of answer and job times (ADR 0027); dashboards are global, so no region
        Effect   = "Allow"
        Action   = ["cloudwatch:GetDashboard"]
        Resource = "arn:aws:cloudwatch::${local.account_id}:dashboard/${local.test_prefix}*"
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

output "github_bot_read_role_arn" {
  description = "Set as the AWS_ROLE_GITHUB_BOT_READ repository variable"
  value       = aws_iam_role.github_bot_read.arn
}
