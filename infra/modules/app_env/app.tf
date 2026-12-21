# The app task: the server, Piper and a throwaway Postgres (ADR 0017). Cloud Map registers the app's port directly.

locals {
  # The port API Gateway reaches through Cloud Map
  app_port      = 3000
  piper_port    = 5005
  log_retention = 14
  # Seconds a test or preview task's Postgres gets to come up
  db_start_period = 30
  # The database lives and dies with the task and only localhost reaches it, so its password guards nothing.
  db_url   = "postgres://mnemozyne:mnemozyne@localhost:5432/mnemozyne"
  seed_dir = "/seed"
  aws_cli  = "public.ecr.aws/aws-cli/aws-cli:2.22.0"
  postgres = "public.ecr.aws/docker/library/postgres:17"
  queue_env = [
    { name = "AWS_REGION", value = data.aws_region.current.region },
    { name = "WHISPER_QUEUE_URL", value = aws_sqs_queue.job["whisper"].url },
    { name = "JUDGE_QUEUE_URL", value = aws_sqs_queue.job["judge"].url },
    { name = "REPLIES_QUEUE_URL", value = aws_sqs_queue.replies.url },
  ]
}

resource "aws_cloudwatch_log_group" "main" {
  name              = "/mnemozyne/${var.name}"
  retention_in_days = local.log_retention
}

resource "aws_security_group" "app" {
  name        = "${local.prefix}-app"
  description = "App task: inbound only from the API Gateway VPC link"
  vpc_id      = local.vpc_id
}

resource "aws_vpc_security_group_ingress_rule" "app_from_vpc_link" {
  security_group_id            = aws_security_group.app.id
  referenced_security_group_id = aws_security_group.vpc_link.id
  ip_protocol                  = "tcp"
  from_port                    = local.app_port
  to_port                      = local.app_port
}

resource "aws_vpc_security_group_egress_rule" "app" {
  security_group_id = aws_security_group.app.id
  cidr_ipv4         = "0.0.0.0/0"
  ip_protocol       = "-1"
}

locals {
  log_options = {
    for c in ["seed", "db", "piper", "app", "whisper", "judge"] : c => {
      logDriver = "awslogs"
      options = {
        awslogs-group         = aws_cloudwatch_log_group.main.name
        awslogs-region        = data.aws_region.current.region
        awslogs-stream-prefix = c
      }
    }
  }

  app_containers = [
    {
      name             = "seed"
      image            = local.aws_cli
      essential        = false
      command          = ["s3", "cp", "s3://${aws_s3_bucket.data.id}/${local.seed_key}", "${local.seed_dir}/questions.jsonl"]
      mountPoints      = [{ sourceVolume = "seed", containerPath = local.seed_dir }]
      logConfiguration = local.log_options["seed"]
    },
    {
      name      = "db"
      image     = local.postgres
      essential = true
      environment = [
        { name = "POSTGRES_USER", value = "mnemozyne" },
        { name = "POSTGRES_PASSWORD", value = "mnemozyne" },
        { name = "POSTGRES_DB", value = "mnemozyne" },
      ]
      healthCheck = {
        command     = ["CMD", "pg_isready", "-U", "mnemozyne"]
        interval    = 5
        timeout     = 3
        retries     = 10
        startPeriod = local.db_start_period
      }
      logConfiguration = local.log_options["db"]
    },
    {
      name             = "piper"
      image            = local.image["piper"]
      essential        = true
      logConfiguration = local.log_options["piper"]
    },
    {
      name         = "app"
      image        = local.image["app"]
      essential    = true
      portMappings = [{ containerPort = local.app_port, protocol = "tcp" }]
      environment = concat(local.queue_env, [
        { name = "APP_ENV", value = "dev" },
        { name = "DATABASE_URL", value = local.db_url },
        { name = "QUESTIONS_FILE", value = "${local.seed_dir}/questions.jsonl" },
        { name = "PIPER_URL", value = "http://127.0.0.1:${local.piper_port}" },
        { name = "INBOX_BUCKET", value = aws_s3_bucket.data.id },
        { name = "TEXT_CACHE_TABLE", value = aws_dynamodb_table.text_cache.name },
        ], var.judge_model == null ? [] : [
        { name = "OLLAMA_MODEL", value = var.judge_model },
      ])
      mountPoints = [{ sourceVolume = "seed", containerPath = local.seed_dir, readOnly = true }]
      dependsOn = [
        { containerName = "seed", condition = "SUCCESS" },
        { containerName = "db", condition = "HEALTHY" },
        { containerName = "piper", condition = "START" },
      ]
      logConfiguration = local.log_options["app"]
    },
  ]
}

resource "aws_ecs_task_definition" "app" {
  family                   = "${local.prefix}-app"
  requires_compatibilities = ["FARGATE"]
  network_mode             = "awsvpc"
  cpu                      = var.app_cpu
  memory                   = var.app_memory
  execution_role_arn       = aws_iam_role.execution.arn
  task_role_arn            = aws_iam_role.task["app"].arn
  container_definitions    = jsonencode(local.app_containers)

  runtime_platform {
    operating_system_family = "LINUX"
    cpu_architecture        = "ARM64"
  }

  volume {
    name = "seed"
  }
}

resource "aws_service_discovery_service" "app" {
  name = "${var.name}-app"

  dns_config {
    namespace_id   = aws_service_discovery_private_dns_namespace.main.id
    routing_policy = "MULTIVALUE"

    dns_records {
      type = "SRV"
      ttl  = 10
    }
  }
}

# One task all the time (ADR 0023). The deploy workflow points it at each commit's images, so Terraform leaves the
# running task definition to it. Until the first deploy the task can't start, since no image has the initial tag.
resource "aws_ecs_service" "app" {
  name                   = "${var.name}-app"
  cluster                = aws_ecs_cluster.main.arn
  task_definition        = aws_ecs_task_definition.app.arn
  desired_count          = 1
  launch_type            = "FARGATE"
  enable_execute_command = true

  network_configuration {
    subnets          = local.subnet_ids
    security_groups  = [aws_security_group.app.id]
    assign_public_ip = true
  }

  service_registries {
    registry_arn   = aws_service_discovery_service.app.arn
    container_name = "app"
    container_port = local.app_port
  }

  deployment_circuit_breaker {
    enable   = true
    rollback = true
  }

  lifecycle {
    ignore_changes = [task_definition]
  }
}
