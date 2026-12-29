# The restart Lambda (ADR 0033): when RDS has rotated the database password, it forces a new deployment of the app
# service, since the running task still holds the old password (restart/app.py).

locals {
  restart_name = "${local.prefix}-restart-app"
  # One UpdateService call
  restart_timeout = 30
}

data "archive_file" "restart" {
  type        = "zip"
  source_file = "${path.module}/restart/app.py"
  output_path = "${path.module}/.terraform/restart.zip"
}

resource "aws_cloudwatch_log_group" "restart" {
  name              = "/aws/lambda/${local.restart_name}"
  retention_in_days = local.log_retention_days
}

resource "aws_iam_role" "restart" {
  name               = local.restart_name
  assume_role_policy = data.aws_iam_policy_document.lambda_assume.json
}

resource "aws_iam_role_policy" "restart" {
  name = "restart"
  role = aws_iam_role.restart.id
  policy = jsonencode({
    Version = "2012-10-17"
    Statement = [
      {
        Effect   = "Allow"
        Action   = ["ecs:UpdateService"]
        Resource = aws_ecs_service.app.id
      },
      {
        Effect   = "Allow"
        Action   = ["logs:CreateLogStream", "logs:PutLogEvents"]
        Resource = "${aws_cloudwatch_log_group.restart.arn}:*"
      },
    ]
  })
}

resource "aws_lambda_function" "restart" {
  function_name    = local.restart_name
  role             = aws_iam_role.restart.arn
  runtime          = "python3.13"
  architectures    = ["arm64"]
  handler          = "app.handler"
  filename         = data.archive_file.restart.output_path
  source_code_hash = data.archive_file.restart.output_base64sha256
  timeout          = local.restart_timeout

  # Not secret; see the cleanup Lambda for why plans can read them
  environment {
    variables = {
      CLUSTER = aws_ecs_cluster.main.name
      SERVICE = aws_ecs_service.app.name
    }
  }

  depends_on = [aws_cloudwatch_log_group.restart, aws_iam_role_policy.restart]
}

# Secrets Manager reports a finished rotation as a CloudTrail event, which reaches the default bus without a trail
resource "aws_cloudwatch_event_rule" "password_rotated" {
  name = "${local.prefix}-database-password-rotated"
  event_pattern = jsonencode({
    source        = ["aws.secretsmanager"]
    "detail-type" = ["AWS Service Event via CloudTrail"]
    detail = {
      eventSource         = ["secretsmanager.amazonaws.com"]
      eventName           = ["RotationSucceeded"]
      additionalEventData = { SecretId = [aws_db_instance.main.master_user_secret[0].secret_arn] }
    }
  })
}

resource "aws_cloudwatch_event_target" "password_rotated" {
  rule = aws_cloudwatch_event_rule.password_rotated.name
  arn  = aws_lambda_function.restart.arn
}

resource "aws_lambda_permission" "password_rotated" {
  statement_id  = "password-rotated"
  action        = "lambda:InvokeFunction"
  function_name = aws_lambda_function.restart.function_name
  principal     = "events.amazonaws.com"
  source_arn    = aws_cloudwatch_event_rule.password_rotated.arn
}
