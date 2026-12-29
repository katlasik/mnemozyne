# The judge on a Spot GPU instance that runs only while there are games (ADR 0036). With judge_on_gpu, the judge-gpu
# service replaces the Fargate judge: an Auto Scaling group of 0..1 Spot GPU instances, launched from the AMI that
# .github/workflows/ami.yml builds, joins the cluster as a capacity provider. When the service wants its task the group
# launches an instance; when it wants none (scaling.tf) the instance is terminated.

variable "judge_on_gpu" {
  description = "Run the judge on a Spot GPU instance (ADR 0036) instead of Fargate"
  type        = bool
  default     = false
}

locals {
  gpu_name = "${local.prefix}-judge-gpu"
  # Written by .github/workflows/ami.yml; the launch template resolves it at each launch, so Terraform never reads it
  judge_ami_parameter = "/mnemozyne/judge-ami-id"
  # ADR 0036: g4dn.xlarge first (1× T4 16 GB, 4 vCPU / 16 GB), the others when Spot has none of it
  gpu_instance_types = ["g4dn.xlarge", "g4dn.2xlarge", "g5.xlarge"]
  # ADR 0036: one instance at most, which also caps the cost
  gpu_max_instances = 1
  # Below the ~15 GB ECS can give a task on the smallest of the types; the model sits in the GPU's memory
  gpu_task_memory = 12288
  # The Fargate judge's service, or the GPU one: the queue the scaling alarms watch drives this service
  judge_service = var.judge_on_gpu ? "judge-gpu" : "judge"
}

data "aws_iam_policy_document" "ec2_assume" {
  statement {
    actions = ["sts:AssumeRole"]

    principals {
      type        = "Service"
      identifiers = ["ec2.amazonaws.com"]
    }
  }
}

# The ECS agent on the instance: joins the cluster, pulls images, writes the task's logs
resource "aws_iam_role" "gpu_instance" {
  count = var.judge_on_gpu ? 1 : 0

  name               = "${local.gpu_name}-instance"
  assume_role_policy = data.aws_iam_policy_document.ec2_assume.json
}

resource "aws_iam_role_policy_attachment" "gpu_instance" {
  count = var.judge_on_gpu ? 1 : 0

  role       = aws_iam_role.gpu_instance[0].name
  policy_arn = "arn:aws:iam::aws:policy/service-role/AmazonEC2ContainerServiceforEC2Role"
}

resource "aws_iam_instance_profile" "gpu" {
  count = var.judge_on_gpu ? 1 : 0

  name = local.gpu_name
  role = aws_iam_role.gpu_instance[0].name
}

resource "aws_launch_template" "gpu" {
  count = var.judge_on_gpu ? 1 : 0

  name     = local.gpu_name
  image_id = "resolve:ssm:${local.judge_ami_parameter}"

  iam_instance_profile {
    arn = aws_iam_instance_profile.gpu[0].arn
  }

  # Public subnets and no NAT, like the Fargate tasks: the instance reaches SQS and ECR through its own address. The
  # worker security group accepts nothing inbound.
  network_interfaces {
    associate_public_ip_address = true
    security_groups             = [aws_security_group.worker.id]
  }

  # One hop: the agent reaches the instance metadata, a container in bridge mode doesn't and can't take the
  # instance's credentials. The task gets its own from the agent, and its region from AWS_REGION.
  metadata_options {
    http_tokens                 = "required"
    http_put_response_hop_limit = 1
  }

  # prefer-cached: the image pulled into the AMI is used as is, and a newer tag downloads only the layers it changed.
  # Spot draining moves the task off an instance AWS is taking back.
  user_data = base64encode(<<-EOT
    #!/bin/bash
    cat >> /etc/ecs/ecs.config <<CONFIG
    ECS_CLUSTER=${aws_ecs_cluster.main.name}
    ECS_IMAGE_PULL_BEHAVIOR=prefer-cached
    ECS_ENABLE_SPOT_INSTANCE_DRAINING=true
    ECS_ENABLE_GPU_SUPPORT=true
    CONFIG
  EOT
  )

  tag_specifications {
    resource_type = "instance"
    tags          = { Name = local.gpu_name }
  }
}

resource "aws_autoscaling_group" "gpu" {
  count = var.judge_on_gpu ? 1 : 0

  name                = local.gpu_name
  min_size            = 0
  max_size            = local.gpu_max_instances
  vpc_zone_identifier = [for subnet in aws_subnet.public : subnet.id]

  mixed_instances_policy {
    instances_distribution {
      on_demand_base_capacity                  = 0
      on_demand_percentage_above_base_capacity = 0
      # In the order of the overrides, unless one has much more spare capacity
      spot_allocation_strategy = "capacity-optimized-prioritized"
    }

    launch_template {
      launch_template_specification {
        launch_template_id = aws_launch_template.gpu[0].id
        version            = "$Latest"
      }

      dynamic "override" {
        for_each = local.gpu_instance_types

        content {
          instance_type = override.value
        }
      }
    }
  }

  # ECS's managed scaling expects this tag on the groups it manages
  tag {
    key                 = "AmazonECSManaged"
    value               = "true"
    propagate_at_launch = true
  }

  lifecycle {
    # Set by the capacity provider
    ignore_changes = [desired_capacity]
  }
}

resource "aws_ecs_capacity_provider" "gpu" {
  count = var.judge_on_gpu ? 1 : 0

  name = local.gpu_name

  auto_scaling_group_provider {
    auto_scaling_group_arn = aws_autoscaling_group.gpu[0].arn
    # A Spot instance is never worth keeping without its task
    managed_termination_protection = "DISABLED"

    managed_scaling {
      status          = "ENABLED"
      target_capacity = 100
    }
  }
}

# Same container as the Fargate judge (ecs.tf), for x86 and the GPU; its logs go to the judge's log group, so the
# dashboard counts its jobs the same way
resource "aws_ecs_task_definition" "judge_gpu" {
  count = var.judge_on_gpu ? 1 : 0

  family                   = local.gpu_name
  requires_compatibilities = ["EC2"]
  network_mode             = "bridge"
  memory                   = local.gpu_task_memory
  execution_role_arn       = aws_iam_role.execution.arn
  task_role_arn            = aws_iam_role.worker["judge"].arn

  runtime_platform {
    operating_system_family = "LINUX"
    cpu_architecture        = "X86_64"
  }

  container_definitions = jsonencode([
    {
      name                 = "judge"
      image                = "${data.aws_ecr_repository.image["judge-gpu"].repository_url}:${local.initial_image_tag}"
      essential            = true
      stopTimeout          = local.worker_stop_timeout
      resourceRequirements = [{ type = "GPU", value = "1" }]
      environment = [
        { name = "WORKER", value = "judge" },
        { name = "DEPLOY_ENV", value = local.env },
        { name = local.jobs_url_variable["judge"], value = aws_sqs_queue.jobs["judge"].url },
        { name = "LOG_FORMAT", value = "json" },
        # Fargate sets it; on EC2 the SDK would otherwise ask the instance metadata, which is closed to the task
        { name = "AWS_REGION", value = data.aws_region.current.region },
      ]
      logConfiguration = local.log_configuration["judge"]
    },
  ])
}

resource "aws_ecs_service" "judge_gpu" {
  count = var.judge_on_gpu ? 1 : 0

  name            = "judge-gpu"
  cluster         = aws_ecs_cluster.main.id
  task_definition = aws_ecs_task_definition.judge_gpu[0].arn
  # ADR 0036: none until a game starts it (the app, or jobs waiting, scaling.tf)
  desired_count = 0

  capacity_provider_strategy {
    capacity_provider = aws_ecs_capacity_provider.gpu[0].name
    weight            = 1
  }

  depends_on = [aws_ecs_cluster_capacity_providers.main]

  lifecycle {
    ignore_changes = [task_definition, desired_count]
  }
}
