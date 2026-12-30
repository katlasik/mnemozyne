# Workers scale on their job queues, not on CPU (ADR 0004). ADR 0020: Whisper keeps a task running, so a game never
# waits for it; the judge keeps none and a game waits for it (ADR 0037, 0038). A job waiting in a queue adds a task, up
# to the worker's maximum; no job sent for 15 minutes takes the service back to its minimum.

locals {
  # Tasks per worker: min runs all the time (ADR 0020, 0038), max also caps what test can cost (ADR 0014). ADR 0038:
  # one task each at most, so everything fits in the account's Fargate Spot vCPU quota: the app and Piper (1 each),
  # Whisper (8) and the judge (16) are 26 while a game runs, 28 while a deploy starts new app and Piper tasks.
  worker_scaling = {
    whisper = { min = 1, max = 1 }
    judge   = { min = 0, max = 1 }
  }
  # A cold worker pulls its image and loads its model in about 2–3 minutes (ADR 0003, est.). Jobs still waiting
  # after this long add another task.
  worker_start_time = 300
  # Metric period of the alarms
  alarm_period = 60
  # ADR 0004: minutes without a job before a worker service goes back to its minimum
  idle_minutes = 15
}

# Keyed by worker (its job queue and its service)
resource "aws_appautoscaling_target" "worker" {
  for_each = toset(local.workers)

  service_namespace  = "ecs"
  scalable_dimension = "ecs:service:DesiredCount"
  resource_id        = "service/${aws_ecs_cluster.main.name}/${each.key}"
  min_capacity       = local.worker_scaling[each.key].min
  max_capacity       = local.worker_scaling[each.key].max

  depends_on = [aws_ecs_service.worker]
}

# One more task while jobs wait. The alarm keeps invoking it every minute it stays on, after the cooldown.
resource "aws_appautoscaling_policy" "scale_out" {
  for_each = aws_appautoscaling_target.worker

  name               = "${local.prefix}-${each.key}-scale-out"
  policy_type        = "StepScaling"
  service_namespace  = each.value.service_namespace
  scalable_dimension = each.value.scalable_dimension
  resource_id        = each.value.resource_id

  step_scaling_policy_configuration {
    adjustment_type         = "ChangeInCapacity"
    cooldown                = local.worker_start_time
    metric_aggregation_type = "Maximum"

    step_adjustment {
      metric_interval_lower_bound = 0
      scaling_adjustment          = 1
    }
  }
}

resource "aws_appautoscaling_policy" "scale_in" {
  for_each = aws_appautoscaling_target.worker

  name               = "${local.prefix}-${each.key}-scale-in"
  policy_type        = "StepScaling"
  service_namespace  = each.value.service_namespace
  scalable_dimension = each.value.scalable_dimension
  resource_id        = each.value.resource_id

  step_scaling_policy_configuration {
    adjustment_type         = "ExactCapacity"
    metric_aggregation_type = "Maximum"

    step_adjustment {
      metric_interval_upper_bound = 0
      scaling_adjustment          = each.value.min_capacity
    }
  }
}

resource "aws_cloudwatch_metric_alarm" "jobs_waiting" {
  for_each = aws_sqs_queue.jobs

  alarm_name          = "${local.prefix}-${each.key}-jobs-waiting"
  alarm_description   = "Jobs wait in ${each.value.name}: start a ${each.key} task"
  namespace           = "AWS/SQS"
  metric_name         = "ApproximateNumberOfMessagesVisible"
  dimensions          = { QueueName = each.value.name }
  statistic           = "Maximum"
  period              = local.alarm_period
  evaluation_periods  = 1
  comparison_operator = "GreaterThanOrEqualToThreshold"
  threshold           = 1
  treat_missing_data  = "notBreaching"
  alarm_actions       = [aws_appautoscaling_policy.scale_out[each.key].arn]
}

resource "aws_cloudwatch_metric_alarm" "jobs_idle" {
  for_each = aws_sqs_queue.jobs

  alarm_name          = "${local.prefix}-${each.key}-jobs-idle"
  alarm_description   = "No job sent to ${each.value.name} for ${local.idle_minutes} minutes: back to the minimum of ${each.key} tasks"
  namespace           = "AWS/SQS"
  metric_name         = "NumberOfMessagesSent"
  dimensions          = { QueueName = each.value.name }
  statistic           = "Sum"
  period              = local.alarm_period
  evaluation_periods  = local.idle_minutes
  comparison_operator = "LessThanThreshold"
  # Below one job a minute, i.e. none. SQS stops reporting a queue that nobody uses, which counts as idle too.
  threshold          = 1
  treat_missing_data = "breaching"
  alarm_actions      = [aws_appautoscaling_policy.scale_in[each.key].arn]
}
