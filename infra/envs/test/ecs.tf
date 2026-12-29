# Test's ECS cluster on Fargate (ADR 0003): the always-on app task (the API), the always-on Piper service (ADR 0031)
# and the Whisper, judge and prepare workers, which scale between their minimum and maximum on their job queues
# (scaling.tf, ADR 0004, 0020, 0038). ADR 0038: only the judge runs on Fargate Spot, the rest on on-demand Fargate.
#
# Terraform registers the first revision of each task definition. After that the deploy workflow registers a new
# revision per commit, with that commit's images and everything else copied from the latest revision, and points the
# service at it. The services ignore task_definition, so a deploy is not drift. A change here registers a revision
# with the placeholder tag, which reaches the tasks with the next deploy.

locals {
  # Until the first deploy the services point at this tag, which is never pushed, so their tasks can't start yet
  initial_image_tag = "initial"
  images            = ["app", "whisper", "judge", "piper"]
  # The app's port (BIND in the app image), registered in Cloud Map for the API's VPC link
  app_port = 3000
  # ADR 0009: the app task's size, kept from when it held Piper too until there are numbers (ADR 0031)
  app_cpu    = 1024
  app_memory = 2048
  # ADR 0031: Piper's HTTP port (piper/Dockerfile) and its task's size, a first guess to adjust from synthesis times
  piper_port   = 5005
  piper_cpu    = 1024
  piper_memory = 2048
  # ADR 0017, 0030, 0032, 0038: the workers' sizes, to be measured (architecture.md, "Open questions"). 16 GB is
  # Fargate's smallest memory for 8 vCPU, 32 GB for 16 vCPU; Ollama uses every vCPU of its task.
  worker_size = {
    whisper = { cpu = 8192, memory = 16384 }
    judge   = { cpu = 16384, memory = 32768 }
    prepare = { cpu = 4096, memory = 16384 }
  }
  # ADR 0030: the prepare worker runs the judge image (Ollama and the model) with WORKER=prepare
  worker_image = { whisper = "whisper", judge = "judge", prepare = "judge" }
  # Fargate's longest stop timeout: a worker finishes the jobs in hand after the SIGTERM
  worker_stop_timeout = 120
  # ADR 0038: the account allows 30 vCPU on Fargate Spot and 30 on on-demand Fargate. The 16 vCPU judge runs alone on
  # Spot; the app, Piper, Whisper and prepare take 14 vCPU on demand, 26 with both workers scaled out.
  spot_capacity_provider      = "FARGATE_SPOT"
  on_demand_capacity_provider = "FARGATE"
  worker_capacity_provider = {
    whisper = local.on_demand_capacity_provider
    judge   = local.spot_capacity_provider
    prepare = local.on_demand_capacity_provider
  }
  # ADR 0038: a second judge next to the running one would need 32 Spot vCPU, so a judge deploy stops the old task
  # before it starts the new one; the other services start the new task first
  worker_deployment = {
    whisper = { minimum_healthy_percent = 100, maximum_percent = 200 }
    judge   = { minimum_healthy_percent = 0, maximum_percent = 100 }
    prepare = { minimum_healthy_percent = 100, maximum_percent = 200 }
  }
  log_retention_days = 7
  # The job queue setting each worker reads (backend/src/config.rs)
  jobs_url_variable = { whisper = "WHISPER_JOBS_URL", judge = "JUDGE_JOBS_URL", prepare = "PREPARE_JOBS_URL" }
  # One log group per task
  container_log_group = { app = "app", piper = "piper", whisper = "whisper", judge = "judge", prepare = "prepare" }
  log_configuration = {
    for container, group in local.container_log_group : container => {
      logDriver = "awslogs"
      options = {
        "awslogs-group"         = aws_cloudwatch_log_group.task[group].name
        "awslogs-region"        = data.aws_region.current.region
        "awslogs-stream-prefix" = container
      }
    }
  }
}

data "aws_ecr_repository" "image" {
  for_each = toset(local.images)

  name = "mnemozyne/${each.key}"
}

resource "aws_ecs_cluster" "main" {
  name = local.prefix
}

resource "aws_ecs_cluster_capacity_providers" "main" {
  cluster_name       = aws_ecs_cluster.main.name
  capacity_providers = [local.spot_capacity_provider, local.on_demand_capacity_provider]

  default_capacity_provider_strategy {
    capacity_provider = local.on_demand_capacity_provider
    weight            = 1
  }
}

resource "aws_cloudwatch_log_group" "task" {
  for_each = toset(values(local.container_log_group))

  name              = "/ecs/${local.prefix}/${each.key}"
  retention_in_days = local.log_retention_days
}

# The addresses of the app task, which the API's VPC link sends requests to (ADR 0011), and of Piper, which the app
# sends lines to (ADR 0031)
resource "aws_service_discovery_private_dns_namespace" "main" {
  name = "${local.env}.mnemozyne.internal"
  vpc  = aws_vpc.main.id
}

resource "aws_service_discovery_service" "app" {
  name = "app"

  dns_config {
    namespace_id   = aws_service_discovery_private_dns_namespace.main.id
    routing_policy = "MULTIVALUE"

    # API Gateway needs the port as well as the address
    dns_records {
      type = "SRV"
      ttl  = 10
    }
  }
}

# The app connects to whichever address the name resolves to, on Piper's fixed port
resource "aws_service_discovery_service" "piper" {
  name = "piper"

  dns_config {
    namespace_id   = aws_service_discovery_private_dns_namespace.main.id
    routing_policy = "MULTIVALUE"

    dns_records {
      type = "A"
      ttl  = 10
    }
  }
}

resource "aws_ecs_task_definition" "app" {
  family                   = "${local.prefix}-app"
  requires_compatibilities = ["FARGATE"]
  network_mode             = "awsvpc"
  cpu                      = local.app_cpu
  memory                   = local.app_memory
  execution_role_arn       = aws_iam_role.execution.arn
  task_role_arn            = aws_iam_role.app.arn

  runtime_platform {
    operating_system_family = "LINUX"
    cpu_architecture        = "ARM64"
  }

  container_definitions = jsonencode([
    {
      name         = "app"
      image        = "${data.aws_ecr_repository.image["app"].repository_url}:${local.initial_image_tag}"
      essential    = true
      portMappings = [{ containerPort = local.app_port, protocol = "tcp" }]
      environment = [
        # No password: sqlx takes it from PGPASSWORD. RDS requires TLS.
        {
          name  = "DATABASE_URL"
          value = "postgres://${aws_db_instance.main.username}@${aws_db_instance.main.address}:${local.postgres_port}/${aws_db_instance.main.db_name}?sslmode=require"
        },
        { name = "DEPLOY_ENV", value = local.env },
        # ADR 0027: one JSON object per line, for CloudWatch Logs Insights
        { name = "LOG_FORMAT", value = "json" },
        { name = "WHISPER_JOBS_URL", value = aws_sqs_queue.jobs["whisper"].url },
        { name = "JUDGE_JOBS_URL", value = aws_sqs_queue.jobs["judge"].url },
        # ADR 0030: what is prepared before a game goes to the prepare worker, not the judge worker
        { name = "PREPARE_JOBS_URL", value = aws_sqs_queue.jobs["prepare"].url },
        { name = "TEXT_CACHE_TABLE", value = aws_dynamodb_table.text_cache.name },
        # ADR 0031: Piper is a service of its own
        {
          name  = "PIPER_URL"
          value = "http://${aws_service_discovery_service.piper.name}.${aws_service_discovery_private_dns_namespace.main.name}:${local.piper_port}"
        },
        # ADR 0018: HTTPS only, and no JWT_SECRET, so logins end when the task is replaced
        { name = "COOKIE_SECURE", value = "true" },
        # ADR 0035: accounts in Cognito; the Google login comes back to the public URL
        { name = "PUBLIC_URL", value = "https://${aws_cloudfront_distribution.main.domain_name}" },
        { name = "COGNITO_USER_POOL_ID", value = aws_cognito_user_pool.players.id },
        { name = "COGNITO_CLIENT_ID", value = aws_cognito_user_pool_client.app.id },
        { name = "COGNITO_DOMAIN", value = "https://${aws_cognito_user_pool_domain.players.domain}.auth.${data.aws_region.current.region}.amazoncognito.com" },
        { name = "COGNITO_GOOGLE", value = tostring(local.google_login) },
        # OLLAMA_MODEL is left at its default here and in the judge image (both LLM workers): the text cache's keys name the model, so
        # both must be the same (Dockerfile, target judge)
      ]
      # Only the password key of the secret RDS manages
      secrets          = [{ name = "PGPASSWORD", valueFrom = "${aws_db_instance.main.master_user_secret[0].secret_arn}:password::" }]
      logConfiguration = local.log_configuration["app"]
    },
  ])
}

# Piper needs no AWS access of its own, so it has no task role
resource "aws_ecs_task_definition" "piper" {
  family                   = "${local.prefix}-piper"
  requires_compatibilities = ["FARGATE"]
  network_mode             = "awsvpc"
  cpu                      = local.piper_cpu
  memory                   = local.piper_memory
  execution_role_arn       = aws_iam_role.execution.arn

  runtime_platform {
    operating_system_family = "LINUX"
    cpu_architecture        = "ARM64"
  }

  container_definitions = jsonencode([
    {
      name             = "piper"
      image            = "${data.aws_ecr_repository.image["piper"].repository_url}:${local.initial_image_tag}"
      essential        = true
      portMappings     = [{ containerPort = local.piper_port, protocol = "tcp" }]
      logConfiguration = local.log_configuration["piper"]
    },
  ])
}

resource "aws_ecs_task_definition" "worker" {
  for_each = toset(local.workers)

  family                   = "${local.prefix}-${each.key}"
  requires_compatibilities = ["FARGATE"]
  network_mode             = "awsvpc"
  cpu                      = local.worker_size[each.key].cpu
  memory                   = local.worker_size[each.key].memory
  execution_role_arn       = aws_iam_role.execution.arn
  task_role_arn            = aws_iam_role.worker[each.key].arn

  runtime_platform {
    operating_system_family = "LINUX"
    cpu_architecture        = "ARM64"
  }

  # The model is set in the image. The deploy keeps each container's image repository and changes only the tag.
  container_definitions = jsonencode([
    {
      name        = each.key
      image       = "${data.aws_ecr_repository.image[local.worker_image[each.key]].repository_url}:${local.initial_image_tag}"
      essential   = true
      stopTimeout = local.worker_stop_timeout
      environment = [
        # the image sets its own WORKER; the judge image also runs the prepare worker
        { name = "WORKER", value = each.key },
        { name = "DEPLOY_ENV", value = local.env },
        { name = local.jobs_url_variable[each.key], value = aws_sqs_queue.jobs[each.key].url },
        { name = "LOG_FORMAT", value = "json" },
      ]
      logConfiguration = local.log_configuration[each.key]
    },
  ])
}

resource "aws_ecs_service" "app" {
  name            = "app"
  cluster         = aws_ecs_cluster.main.id
  task_definition = aws_ecs_task_definition.app.arn
  # ADR 0009: one task, always on
  desired_count = 1

  capacity_provider_strategy {
    capacity_provider = local.on_demand_capacity_provider
    weight            = 1
  }

  network_configuration {
    subnets          = [for subnet in aws_subnet.public : subnet.id]
    security_groups  = [aws_security_group.app.id]
    assign_public_ip = true
  }

  service_registries {
    registry_arn   = aws_service_discovery_service.app.arn
    container_name = "app"
    container_port = local.app_port
  }

  depends_on = [aws_ecs_cluster_capacity_providers.main]

  lifecycle {
    ignore_changes = [task_definition]
  }
}

resource "aws_ecs_service" "piper" {
  name            = "piper"
  cluster         = aws_ecs_cluster.main.id
  task_definition = aws_ecs_task_definition.piper.arn
  # ADR 0031: one task, always on; there is no queue to scale on
  desired_count = 1

  capacity_provider_strategy {
    capacity_provider = local.on_demand_capacity_provider
    weight            = 1
  }

  # The public IP is only for pulling the image from ECR (no NAT gateway, ADR 0009)
  network_configuration {
    subnets          = [for subnet in aws_subnet.public : subnet.id]
    security_groups  = [aws_security_group.piper.id]
    assign_public_ip = true
  }

  service_registries {
    registry_arn = aws_service_discovery_service.piper.arn
  }

  depends_on = [aws_ecs_cluster_capacity_providers.main]

  lifecycle {
    ignore_changes = [task_definition]
  }
}

resource "aws_ecs_service" "worker" {
  for_each = toset(local.workers)

  name            = each.key
  cluster         = aws_ecs_cluster.main.id
  task_definition = aws_ecs_task_definition.worker[each.key].arn
  # ADR 0020: Whisper and the prepare worker always run, the judge only once a job waits (ADR 0038); the scaling
  # alarms add tasks above this (scaling.tf)
  desired_count = local.worker_scaling[each.key].min

  deployment_minimum_healthy_percent = local.worker_deployment[each.key].minimum_healthy_percent
  deployment_maximum_percent         = local.worker_deployment[each.key].maximum_percent

  capacity_provider_strategy {
    capacity_provider = local.worker_capacity_provider[each.key]
    weight            = 1
  }

  network_configuration {
    subnets          = [for subnet in aws_subnet.public : subnet.id]
    security_groups  = [aws_security_group.worker.id]
    assign_public_ip = true
  }

  depends_on = [aws_ecs_cluster_capacity_providers.main]

  lifecycle {
    ignore_changes = [task_definition, desired_count]
  }
}
