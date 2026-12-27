# Roles of test's ECS tasks. Named mnemozyne-test-*, so the github-test role may pass them to ECS when it deploys
# (infra/shared/github_roles.tf).

data "aws_caller_identity" "current" {}

locals {
  account_id = data.aws_caller_identity.current.account_id
  # ADR 0004: the queues every app task creates for its replies, mnemozyne-test-replies-<task id>
  reply_queues_arn = "arn:aws:sqs:${data.aws_region.current.region}:${local.account_id}:${local.prefix}-replies-*"
}

data "aws_iam_policy_document" "ecs_tasks" {
  statement {
    actions = ["sts:AssumeRole"]

    principals {
      type        = "Service"
      identifiers = ["ecs-tasks.amazonaws.com"]
    }

    condition {
      test     = "StringEquals"
      variable = "aws:SourceAccount"
      values   = [local.account_id]
    }
  }
}

# Used by ECS to start the tasks: pulls the images, writes the logs and reads the database password
resource "aws_iam_role" "execution" {
  name               = "${local.prefix}-execution"
  assume_role_policy = data.aws_iam_policy_document.ecs_tasks.json
}

resource "aws_iam_role_policy_attachment" "execution" {
  role       = aws_iam_role.execution.name
  policy_arn = "arn:aws:iam::aws:policy/service-role/AmazonECSTaskExecutionRolePolicy"
}

resource "aws_iam_role_policy" "execution" {
  name = "database-password"
  role = aws_iam_role.execution.id
  policy = jsonencode({
    Version = "2012-10-17"
    Statement = [
      {
        # Encrypted with the AWS managed key, which needs no KMS permission
        Effect   = "Allow"
        Action   = ["secretsmanager:GetSecretValue"]
        Resource = aws_db_instance.main.master_user_secret[0].secret_arn
      },
    ]
  })
}

# The app: sends jobs, owns its reply queue (ADR 0004) and uses the text cache (ADR 0008)
resource "aws_iam_role" "app" {
  name               = "${local.prefix}-app"
  assume_role_policy = data.aws_iam_policy_document.ecs_tasks.json
}

resource "aws_iam_role_policy" "app" {
  name = "app"
  role = aws_iam_role.app.id
  policy = jsonencode({
    Version = "2012-10-17"
    Statement = [
      {
        Effect   = "Allow"
        Action   = ["sqs:SendMessage"]
        Resource = [for queue in aws_sqs_queue.jobs : queue.arn]
      },
      {
        # Creating a queue with tags also tags it
        Effect   = "Allow"
        Action   = ["sqs:CreateQueue", "sqs:TagQueue", "sqs:ReceiveMessage", "sqs:DeleteMessage", "sqs:DeleteQueue"]
        Resource = local.reply_queues_arn
      },
      {
        Effect   = "Allow"
        Action   = ["dynamodb:GetItem", "dynamodb:PutItem"]
        Resource = aws_dynamodb_table.text_cache.arn
      },
      {
        # Deleting an account asks for the player's name, not the password, so the app deletes it as an admin (ADR 0032)
        Effect   = "Allow"
        Action   = ["cognito-idp:AdminDeleteUser"]
        Resource = aws_cognito_user_pool.players.arn
      },
    ]
  })
}

# The workers: take jobs from their own queue and reply only to the environment's reply queues (ADR 0004)
resource "aws_iam_role" "worker" {
  for_each = toset(local.workers)

  name               = "${local.prefix}-${each.key}"
  assume_role_policy = data.aws_iam_policy_document.ecs_tasks.json
}

resource "aws_iam_role_policy" "worker" {
  for_each = aws_iam_role.worker

  name = "worker"
  role = each.value.id
  policy = jsonencode({
    Version = "2012-10-17"
    Statement = [
      {
        Effect   = "Allow"
        Action   = ["sqs:ReceiveMessage", "sqs:DeleteMessage"]
        Resource = aws_sqs_queue.jobs[each.key].arn
      },
      {
        Effect   = "Allow"
        Action   = ["sqs:SendMessage"]
        Resource = local.reply_queues_arn
      },
    ]
  })
}
