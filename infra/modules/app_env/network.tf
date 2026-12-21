# The environment's network (ADR 0024). Test and production create their own VPC; previews pass vpc_name and share
# the one infra/envs/preview keeps, found by its Name tag. Tasks sit in public subnets with a public IP so they reach
# ECR, SQS, S3 and DynamoDB without a NAT gateway (~$35/month each); security groups keep inbound traffic out
# (issue #1).

locals {
  create_vpc = var.vpc_name == null
  vpc_name   = coalesce(var.vpc_name, local.prefix)
  vpc_cidr   = "10.40.0.0/16"
  # Two zones: the VPC link and services want subnets in more than one.
  zones = ["eu-north-1a", "eu-north-1b"]

  vpc_id     = local.create_vpc ? aws_vpc.main[0].id : data.aws_vpc.existing[0].id
  subnet_ids = local.create_vpc ? aws_subnet.public[*].id : data.aws_subnets.existing[0].ids
}

resource "aws_vpc" "main" {
  count = local.create_vpc ? 1 : 0

  cidr_block           = local.vpc_cidr
  enable_dns_support   = true
  enable_dns_hostnames = true

  tags = { Name = local.vpc_name }
}

resource "aws_internet_gateway" "main" {
  count = local.create_vpc ? 1 : 0

  vpc_id = aws_vpc.main[0].id

  tags = { Name = local.vpc_name }
}

resource "aws_subnet" "public" {
  count = local.create_vpc ? length(local.zones) : 0

  vpc_id                  = aws_vpc.main[0].id
  availability_zone       = local.zones[count.index]
  cidr_block              = cidrsubnet(local.vpc_cidr, 8, count.index)
  map_public_ip_on_launch = true

  tags = { Name = "${local.vpc_name}-public-${local.zones[count.index]}" }
}

resource "aws_route_table" "public" {
  count = local.create_vpc ? 1 : 0

  vpc_id = aws_vpc.main[0].id

  route {
    cidr_block = "0.0.0.0/0"
    gateway_id = aws_internet_gateway.main[0].id
  }

  tags = { Name = "${local.vpc_name}-public" }
}

resource "aws_route_table_association" "public" {
  count = length(aws_subnet.public)

  subnet_id      = aws_subnet.public[count.index].id
  route_table_id = aws_route_table.public[0].id
}

# Free gateway endpoints: S3 (ECR image layers, seed questions) and DynamoDB (text cache) traffic stays inside AWS.
resource "aws_vpc_endpoint" "gateway" {
  for_each = local.create_vpc ? toset(["s3", "dynamodb"]) : toset([])

  vpc_id            = aws_vpc.main[0].id
  service_name      = "com.amazonaws.${data.aws_region.current.region}.${each.key}"
  vpc_endpoint_type = "Gateway"
  route_table_ids   = [aws_route_table.public[0].id]

  tags = { Name = "${local.vpc_name}-${each.key}" }
}

# A VPC kept elsewhere must follow the same naming: Name = vpc_name, subnets <vpc_name>-public-<zone>.
data "aws_vpc" "existing" {
  count = local.create_vpc ? 0 : 1

  tags = { Name = var.vpc_name }
}

data "aws_subnets" "existing" {
  count = local.create_vpc ? 0 : 1

  filter {
    name   = "vpc-id"
    values = [data.aws_vpc.existing[0].id]
  }

  tags = { Name = "${var.vpc_name}-public-*" }
}
