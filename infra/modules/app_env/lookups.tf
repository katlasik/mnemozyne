# Shared resources from infra/shared, found by name so no state bucket name is needed here.

data "aws_region" "current" {}

data "aws_caller_identity" "current" {}

data "aws_vpc" "main" {
  tags = { Name = "mnemozyne" }
}

data "aws_subnets" "public" {
  filter {
    name   = "vpc-id"
    values = [data.aws_vpc.main.id]
  }

  tags = { Name = "mnemozyne-public-*" }
}

data "aws_ecs_cluster" "main" {
  cluster_name = "mnemozyne"
}

data "aws_service_discovery_dns_namespace" "main" {
  name = "mnemozyne.internal"
  type = "DNS_PRIVATE"
}

data "aws_ecr_repository" "image" {
  for_each = toset(["app", "caddy", "piper", "whisper", "judge"])

  name = "mnemozyne/${each.key}"
}

locals {
  prefix = "mnemozyne-${var.name}"
  image  = { for name, repo in data.aws_ecr_repository.image : name => "${repo.repository_url}:${var.image_tag}" }
}
