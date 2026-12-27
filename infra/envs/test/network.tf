# Test's VPC (ADR 0009): two public subnets and no NAT gateway. Tasks get public IPs to reach ECR, SQS and the other
# AWS services; S3 and DynamoDB go through free gateway endpoints.

locals {
  vpc_cidr = "10.0.0.0/16"
  # One public subnet per zone, a /24 each
  zones = ["eu-north-1a", "eu-north-1b"]
  # The app's Postgres port, the only one the database accepts
  postgres_port = 5432
}

resource "aws_vpc" "main" {
  cidr_block = local.vpc_cidr
  # Cloud Map and RDS hand out DNS names inside the VPC
  enable_dns_support   = true
  enable_dns_hostnames = true

  tags = { Name = local.prefix }
}

resource "aws_internet_gateway" "main" {
  vpc_id = aws_vpc.main.id

  tags = { Name = local.prefix }
}

resource "aws_subnet" "public" {
  for_each = { for i, zone in local.zones : zone => i }

  vpc_id            = aws_vpc.main.id
  availability_zone = each.key
  cidr_block        = cidrsubnet(local.vpc_cidr, 8, each.value)
  # The ECS services assign public IPs themselves; nothing else here needs one
  map_public_ip_on_launch = false

  tags = { Name = "${local.prefix}-public-${each.key}" }
}

resource "aws_route_table" "public" {
  vpc_id = aws_vpc.main.id

  route {
    cidr_block = "0.0.0.0/0"
    gateway_id = aws_internet_gateway.main.id
  }

  tags = { Name = "${local.prefix}-public" }
}

resource "aws_route_table_association" "public" {
  for_each = aws_subnet.public

  subnet_id      = each.value.id
  route_table_id = aws_route_table.public.id
}

data "aws_region" "current" {}

resource "aws_vpc_endpoint" "gateway" {
  for_each = toset(["s3", "dynamodb"])

  vpc_id            = aws_vpc.main.id
  service_name      = "com.amazonaws.${data.aws_region.current.region}.${each.key}"
  vpc_endpoint_type = "Gateway"
  route_table_ids   = [aws_route_table.public.id]

  tags = { Name = "${local.prefix}-${each.key}" }
}

# The app task. Its only inbound rule, from the API's VPC link, is in api.tf.
# AWS refuses apostrophes in security group and rule descriptions
resource "aws_security_group" "app" {
  name        = "${local.prefix}-app"
  description = "The app task: in only from the API Gateway VPC link"
  vpc_id      = aws_vpc.main.id
}

# The Whisper and judge workers: they only poll SQS and accept nothing
resource "aws_security_group" "worker" {
  name        = "${local.prefix}-worker"
  description = "The Whisper and judge workers: no inbound traffic"
  vpc_id      = aws_vpc.main.id
}

# Piper (ADR 0031): in only from the app task, on Piper's port
resource "aws_security_group" "piper" {
  name        = "${local.prefix}-piper"
  description = "Piper: in only from the app task"
  vpc_id      = aws_vpc.main.id
}

resource "aws_vpc_security_group_ingress_rule" "piper_from_app" {
  security_group_id            = aws_security_group.piper.id
  description                  = "Text to speech from the app task"
  ip_protocol                  = "tcp"
  from_port                    = local.piper_port
  to_port                      = local.piper_port
  referenced_security_group_id = aws_security_group.app.id
}

resource "aws_vpc_security_group_egress_rule" "all" {
  for_each = {
    app    = aws_security_group.app.id
    worker = aws_security_group.worker.id
    piper  = aws_security_group.piper.id
  }

  security_group_id = each.value
  description       = "AWS APIs, ECR and the database"
  ip_protocol       = "-1"
  cidr_ipv4         = "0.0.0.0/0"
}

resource "aws_security_group" "database" {
  name        = "${local.prefix}-database"
  description = "RDS: in only from the app task"
  vpc_id      = aws_vpc.main.id
}

resource "aws_vpc_security_group_ingress_rule" "database_from_app" {
  security_group_id            = aws_security_group.database.id
  description                  = "Postgres from the app task"
  ip_protocol                  = "tcp"
  from_port                    = local.postgres_port
  to_port                      = local.postgres_port
  referenced_security_group_id = aws_security_group.app.id
}
