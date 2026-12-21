# Shared by every environment: the ECS cluster and the Cloud Map namespace the services register in. Each environment
# creates its own HTTP API and VPC link (both free) in modules/app_env, and finds these by name.

resource "aws_ecs_cluster" "main" {
  name = "mnemozyne"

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
  name = "mnemozyne.internal"
  vpc  = aws_vpc.main.id
}
