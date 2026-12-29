# The cleanup Lambda (ADR 0004): every 15 minutes it deletes the reply queues of app tasks that were killed and
# couldn't delete their own (cleanup/reply_queues.py).

locals {
  cleanup_name = "${local.prefix}-cleanup"
  # ADR 0004: how often it runs
  cleanup_interval_minutes = 15
  # ADR 0004: a queue younger than this may belong to a task that has only just started
  cleanup_min_age = 300
  # Listing a few queues and tasks takes a second or two
  cleanup_timeout = 60
}

data "archive_file" "cleanup" {
  type        = "zip"
  source_file = "${path.module}/cleanup/reply_queues.py"
  output_path = "${path.module}/.terraform/cleanup.zip"
}

resource "aws_cloudwatch_log_group" "cleanup" {
  name              = "/aws/lambda/${local.cleanup_name}"
  retention_in_days = local.log_retention_days
}

# Lets Lambda assume a role of this account (the cleanup and restart Lambdas)
data "aws_iam_policy_document" "lambda_assume" {
  statement {
    actions = ["sts:AssumeRole"]

    principals {
      type        = "Service"
      identifiers = ["lambda.amazonaws.com"]
    }

    condition {
      test     = "StringEquals"
      variable = "aws:SourceAccount"
      values   = [local.account_id]
    }
  }
}

resource "aws_iam_role" "cleanup" {
  name               = local.cleanup_name
  assume_role_policy = data.aws_iam_policy_document.lambda_assume.json
}

resource "aws_iam_role_policy" "cleanup" {
  name = "cleanup"
  role = aws_iam_role.cleanup.id
  policy = jsonencode({
    Version = "2012-10-17"
    Statement = [
      {
        # ListQueues has no resource to restrict; the prefix is passed in the call
        Effect   = "Allow"
        Action   = ["sqs:ListQueues"]
        Resource = "*"
      },
      {
        Effect   = "Allow"
        Action   = ["sqs:GetQueueAttributes", "sqs:DeleteQueue"]
        Resource = local.reply_queues_arn
      },
      {
        Effect    = "Allow"
        Action    = ["ecs:ListTasks"]
        Resource  = "*"
        Condition = { ArnEquals = { "ecs:cluster" = aws_ecs_cluster.main.arn } }
      },
      {
        Effect   = "Allow"
        Action   = ["ecs:DescribeTasks"]
        Resource = "arn:aws:ecs:${data.aws_region.current.region}:${local.account_id}:task/${aws_ecs_cluster.main.name}/*"
      },
      {
        Effect   = "Allow"
        Action   = ["logs:CreateLogStream", "logs:PutLogEvents"]
        Resource = "${aws_cloudwatch_log_group.cleanup.arn}:*"
      },
    ]
  })
}

resource "aws_lambda_function" "cleanup" {
  function_name    = local.cleanup_name
  role             = aws_iam_role.cleanup.arn
  runtime          = "python3.13"
  architectures    = ["arm64"]
  handler          = "reply_queues.handler"
  filename         = data.archive_file.cleanup.output_path
  source_code_hash = data.archive_file.cleanup.output_base64sha256
  timeout          = local.cleanup_timeout

  # Not secret. terraform-plan reads them by decrypting through Lambda (scripts/bootstrap-aws.sh); without that,
  # PR plans would want to add them every time and the apply would refuse the merged plan.
  environment {
    variables = {
      CLUSTER         = aws_ecs_cluster.main.name
      QUEUE_PREFIX    = "${local.prefix}-replies-"
      MIN_AGE_SECONDS = local.cleanup_min_age
    }
  }

  depends_on = [aws_cloudwatch_log_group.cleanup, aws_iam_role_policy.cleanup]
}

data "aws_iam_policy_document" "scheduler_assume" {
  statement {
    actions = ["sts:AssumeRole"]

    principals {
      type        = "Service"
      identifiers = ["scheduler.amazonaws.com"]
    }

    condition {
      test     = "StringEquals"
      variable = "aws:SourceAccount"
      values   = [local.account_id]
    }
  }
}

resource "aws_iam_role" "cleanup_schedule" {
  name               = "${local.cleanup_name}-schedule"
  assume_role_policy = data.aws_iam_policy_document.scheduler_assume.json
}

resource "aws_iam_role_policy" "cleanup_schedule" {
  name = "invoke"
  role = aws_iam_role.cleanup_schedule.id
  policy = jsonencode({
    Version = "2012-10-17"
    Statement = [
      {
        Effect   = "Allow"
        Action   = ["lambda:InvokeFunction"]
        Resource = aws_lambda_function.cleanup.arn
      },
    ]
  })
}

resource "aws_scheduler_schedule" "cleanup" {
  name                = local.cleanup_name
  schedule_expression = "rate(${local.cleanup_interval_minutes} minutes)"

  flexible_time_window {
    mode = "OFF"
  }

  target {
    arn      = aws_lambda_function.cleanup.arn
    role_arn = aws_iam_role.cleanup_schedule.arn
  }
}
