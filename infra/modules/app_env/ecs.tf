# The environment's own ECS cluster and Cloud Map namespace (ADR 0024).

resource "aws_ecs_cluster" "main" {
  name = local.prefix

  setting {
    name  = "containerInsights"
    value = "disabled"
  }
}

# Previews run on Spot (ADR 0013), everything else on regular Fargate.
resource "aws_ecs_cluster_capacity_providers" "main" {
  cluster_name       = aws_ecs_cluster.main.name
  capacity_providers = ["FARGATE", "FARGATE_SPOT"]

  default_capacity_provider_strategy {
    capacity_provider = "FARGATE"
    weight            = 1
  }
}

resource "aws_service_discovery_private_dns_namespace" "main" {
  name = "${var.name}.mnemozyne.internal"
  vpc  = local.vpc_id
}
