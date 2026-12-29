# Workers scale on their job queues, not on CPU (ADR 0004). ADR 0020: each worker keeps min_workers tasks running, so
# a game never waits for a cold worker; the judge on the GPU keeps none (ADR 0036). A job waiting in a queue adds a
# task, up to max_workers; no job sent for 15 minutes takes the service back to its minimum.

locals {
  # ADR 0020: tasks per worker that run all the time
  min_workers = 1
  # ADR 0014: the most tasks per worker, which also caps what test can cost
  max_workers = 2
  # A cold worker pulls its image and loads its model in about 2–3 minutes (ADR 0003, est.). Jobs still waiting
  # after this long add another task.
  worker_start_time = 300
  # Metric period of the alarms
  alarm_period = 60
  # ADR 0004: minutes without a job before a worker service goes back to min_workers
  idle_minutes = 15
}

# Keyed by worker (its job queue). The judge's service and limits depend on judge_on_gpu (gpu.tf): on the GPU it
# stops when idle (ADR 0036).
resource "aws_appautoscaling_target" "worker" {
  for_each = toset(local.workers)

  service_namespace  = "ecs"
  scalable_dimension = "ecs:service:DesiredCount"
  resource_id        = "service/${aws_ecs_cluster.main.name}/${each.key == "judge" ? local.judge_service : each.key}"
  min_capacity       = each.key == "judge" && var.judge_on_gpu ? 0 : local.min_workers
  max_capacity       = each.key == "judge" && var.judge_on_gpu ? local.gpu_max_instances : local.max_workers

  depends_on = [aws_ecs_service.worker, aws_ecs_service.judge_gpu]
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
