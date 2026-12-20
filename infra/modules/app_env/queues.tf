# Whisper and judge jobs and their replies over SQS (ADR 0004). The app gives up on a job after QUEUE_TIMEOUT (180 s,
# backend/src/main.rs), so older messages are dropped instead of being worked on for nobody.

locals {
  # Longer than the slowest job: a judge call may take up to HTTP_TIMEOUT (120 s) on a cold CPU.
  visibility_timeout = 150
  # Seconds a message lives; a little over the app's QUEUE_TIMEOUT.
  message_retention = 300
  # A job that fails this many times goes to the dead-letter queue.
  max_receives = 3
}

resource "aws_sqs_queue" "dead_letter" {
  name                      = "${local.prefix}-dead-letter"
  message_retention_seconds = 1209600
}

resource "aws_sqs_queue" "job" {
  for_each = toset(["whisper", "judge"])

  name                       = "${local.prefix}-${each.key}-jobs"
  visibility_timeout_seconds = local.visibility_timeout
  message_retention_seconds  = local.message_retention
  receive_wait_time_seconds  = 20
  sqs_managed_sse_enabled    = true

  redrive_policy = jsonencode({
    deadLetterTargetArn = aws_sqs_queue.dead_letter.arn
    maxReceiveCount     = local.max_receives
  })
}

resource "aws_sqs_queue" "replies" {
  name                       = "${local.prefix}-replies"
  visibility_timeout_seconds = 30
  message_retention_seconds  = local.message_retention
  receive_wait_time_seconds  = 20
  sqs_managed_sse_enabled    = true
}
