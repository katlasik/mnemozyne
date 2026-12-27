# The job queues the app sends Whisper, judge and prepare work on (ADR 0004, 0030). The reply queues are created by
# the app tasks at run time and are not managed here.

locals {
  # prepare: the LLM jobs made in the background before a game, kept off the judge worker (ADR 0030)
  workers         = ["whisper", "judge", "prepare"]
  job_queue_names = { for worker in local.workers : worker => "${local.prefix}-${worker}-jobs" }
  # Known before the queues exist, so the dead-letter queue can allow a queue before it is created
  job_queue_arns = { for worker, name in local.job_queue_names : worker => "arn:aws:sqs:${local.region}:${local.account_id}:${name}" }
  # Longer than the slowest job, an LLM call that reads a whole prompt (WORKER_LLM_TIMEOUT in backend/src/main.rs,
  # 600 s); the clock starts only when a worker takes a job, and an LLM worker takes jobs only once its model is loaded
  job_visibility_timeout = 660
  # The app gives up on a reply after 120 s, so older jobs are only warm-ups. Long enough for a cold worker to start.
  job_retention = 900
  # Up to 15 s of 16 kHz 16-bit PCM in base64 is about 640 KB, more than SQS's old 256 KiB default
  job_max_size = 1048576
  long_poll    = 20
  # Attempts before a job goes to the dead-letter queue
  job_attempts = 3
  # Failed jobs are kept a week for a look
  dlq_retention = 7 * 24 * 3600
}

resource "aws_sqs_queue" "jobs_dlq" {
  name                      = "${local.prefix}-jobs-dlq"
  message_retention_seconds = local.dlq_retention
  max_message_size          = local.job_max_size
  sqs_managed_sse_enabled   = true
}

resource "aws_sqs_queue" "jobs" {
  for_each = toset(local.workers)

  name                       = local.job_queue_names[each.key]
  visibility_timeout_seconds = local.job_visibility_timeout
  message_retention_seconds  = local.job_retention
  max_message_size           = local.job_max_size
  receive_wait_time_seconds  = local.long_poll
  sqs_managed_sse_enabled    = true

  redrive_policy = jsonencode({
    deadLetterTargetArn = aws_sqs_queue.jobs_dlq.arn
    maxReceiveCount     = local.job_attempts
  })

  # SQS refuses a redrive policy to a dead-letter queue that doesn't allow the queue yet
  depends_on = [aws_sqs_queue_redrive_allow_policy.jobs_dlq]
}

resource "aws_sqs_queue_redrive_allow_policy" "jobs_dlq" {
  queue_url = aws_sqs_queue.jobs_dlq.id

  redrive_allow_policy = jsonencode({
    redrivePermission = "byQueue"
    sourceQueueArns   = values(local.job_queue_arns)
  })
}
