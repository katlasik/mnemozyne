# Shared by every environment: the ECS cluster, the Cloud Map namespace the services register in, and the API Gateway
# VPC link. Each environment creates its own HTTP API (own URL) on this link, in modules/app_env.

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

# The VPC link's network interfaces may only reach tasks; the tasks' own groups (in app_env) let this group in.
resource "aws_security_group" "vpc_link" {
  name        = "mnemozyne-vpc-link"
  description = "API Gateway VPC link"
  vpc_id      = aws_vpc.main.id
}

resource "aws_vpc_security_group_egress_rule" "vpc_link" {
  security_group_id = aws_security_group.vpc_link.id
  cidr_ipv4         = local.vpc_cidr
  ip_protocol       = "tcp"
  from_port         = 0
  to_port           = 65535
}

resource "aws_apigatewayv2_vpc_link" "main" {
  name               = "mnemozyne"
  subnet_ids         = aws_subnet.public[*].id
  security_group_ids = [aws_security_group.vpc_link.id]
}
