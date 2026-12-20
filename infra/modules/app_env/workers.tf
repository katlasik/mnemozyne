# Whisper and judge workers: no inbound traffic, 0 tasks until jobs wait in their queue, back to 0 after 15 minutes
# without jobs (ADR 0003, 0013).

locals {
  workers = {
    whisper = { cpu = var.whisper_cpu, memory = var.whisper_memory }
    judge   = { cpu = var.judge_cpu, memory = var.judge_memory }
  }
  # Minutes without a job sent before a worker service goes to 0 (ADR 0013)
  idle_minutes = 15
  # Seconds between two scale-outs, about one cold start
  scale_out_cooldown = 120
}

resource "aws_security_group" "worker" {
  name        = "${local.prefix}-worker"
  description = "Whisper and judge workers: no inbound traffic"
  vpc_id      = data.aws_vpc.main.id
}

resource "aws_vpc_security_group_egress_rule" "worker" {
  security_group_id = aws_security_group.worker.id
  cidr_ipv4         = "0.0.0.0/0"
  ip_protocol       = "-1"
}

resource "aws_ecs_task_definition" "worker" {
  for_each = local.workers

  family                   = "${local.prefix}-${each.key}"
  requires_compatibilities = ["FARGATE"]
  network_mode             = "awsvpc"
  cpu                      = each.value.cpu
  memory                   = each.value.memory
  execution_role_arn       = aws_iam_role.execution.arn
  task_role_arn            = aws_iam_role.task[each.key].arn
  container_definitions = jsonencode([{
    name             = each.key
    image            = local.image[each.key]
    essential        = true
    environment      = local.queue_env
    logConfiguration = local.log_options[each.key]
  }])

  runtime_platform {
    operating_system_family = "LINUX"
    cpu_architecture        = "ARM64"
  }
}

resource "aws_ecs_service" "worker" {
  for_each = local.workers

  name                   = "${var.name}-${each.key}"
  cluster                = data.aws_ecs_cluster.main.arn
  task_definition        = aws_ecs_task_definition.worker[each.key].arn
  desired_count          = 0
  launch_type            = "FARGATE"
  enable_execute_command = true

  network_configuration {
    subnets          = data.aws_subnets.public.ids
    security_groups  = [aws_security_group.worker.id]
    assign_public_ip = true
  }

  deployment_circuit_breaker {
    enable   = true
    rollback = true
  }

  # Autoscaling sets the count, the deploy workflow the task definition.
  lifecycle {
    ignore_changes = [task_definition, desired_count]
  }
}

resource "aws_appautoscaling_target" "worker" {
  for_each = local.workers

  service_namespace  = "ecs"
  resource_id        = "service/${data.aws_ecs_cluster.main.cluster_name}/${aws_ecs_service.worker[each.key].name}"
  scalable_dimension = "ecs:service:DesiredCount"
  min_capacity       = 0
  max_capacity       = var.max_workers
}

# One more task while jobs are waiting, up to max_workers.
resource "aws_appautoscaling_policy" "scale_out" {
  for_each = local.workers

  name               = "${local.prefix}-${each.key}-scale-out"
  service_namespace  = aws_appautoscaling_target.worker[each.key].service_namespace
  resource_id        = aws_appautoscaling_target.worker[each.key].resource_id
  scalable_dimension = aws_appautoscaling_target.worker[each.key].scalable_dimension
  policy_type        = "StepScaling"

  step_scaling_policy_configuration {
    adjustment_type         = "ChangeInCapacity"
    cooldown                = local.scale_out_cooldown
    metric_aggregation_type = "Maximum"

    step_adjustment {
      metric_interval_lower_bound = 0
      scaling_adjustment          = 1
    }
  }
}

resource "aws_cloudwatch_metric_alarm" "jobs_waiting" {
  for_each = local.workers

  alarm_name          = "${local.prefix}-${each.key}-jobs-waiting"
  namespace           = "AWS/SQS"
  metric_name         = "ApproximateNumberOfMessagesVisible"
  dimensions          = { QueueName = aws_sqs_queue.job[each.key].name }
  statistic           = "Maximum"
  period              = 60
  evaluation_periods  = 1
  comparison_operator = "GreaterThanOrEqualToThreshold"
  threshold           = 1
  treat_missing_data  = "notBreaching"
  alarm_actions       = [aws_appautoscaling_policy.scale_out[each.key].arn]
}

# Straight to 0 once no job has been sent for idle_minutes.
resource "aws_appautoscaling_policy" "scale_in" {
  for_each = local.workers

  name               = "${local.prefix}-${each.key}-scale-in"
  service_namespace  = aws_appautoscaling_target.worker[each.key].service_namespace
  resource_id        = aws_appautoscaling_target.worker[each.key].resource_id
  scalable_dimension = aws_appautoscaling_target.worker[each.key].scalable_dimension
  policy_type        = "StepScaling"

  step_scaling_policy_configuration {
    adjustment_type         = "ExactCapacity"
    cooldown                = 60
    metric_aggregation_type = "Maximum"

    step_adjustment {
      metric_interval_upper_bound = 0
      scaling_adjustment          = 0
    }
  }
}

resource "aws_cloudwatch_metric_alarm" "idle" {
  for_each = local.workers

  alarm_name          = "${local.prefix}-${each.key}-idle"
  namespace           = "AWS/SQS"
  metric_name         = "NumberOfMessagesSent"
  dimensions          = { QueueName = aws_sqs_queue.job[each.key].name }
  statistic           = "Sum"
  period              = 60
  evaluation_periods  = local.idle_minutes
  comparison_operator = "LessThanOrEqualToThreshold"
  threshold           = 0
  # SQS sends no data points for a queue nobody uses
  treat_missing_data = "breaching"
  alarm_actions      = [aws_appautoscaling_policy.scale_in[each.key].arn]
}
