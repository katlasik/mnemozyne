# One VPC for every environment; environments find it and its subnets by their Name tags. Tasks sit in public subnets
# with a public IP so they reach ECR, SQS, S3, DynamoDB and SSM without a NAT gateway (~$35/month each); security
# groups keep inbound traffic out (issue #1).

locals {
  vpc_cidr = "10.40.0.0/16"
  # Two zones: the VPC link and services want subnets in more than one.
  zones = ["eu-north-1a", "eu-north-1b"]
}

resource "aws_vpc" "main" {
  cidr_block           = local.vpc_cidr
  enable_dns_support   = true
  enable_dns_hostnames = true

  tags = { Name = "mnemozyne" }
}

resource "aws_internet_gateway" "main" {
  vpc_id = aws_vpc.main.id

  tags = { Name = "mnemozyne" }
}

resource "aws_subnet" "public" {
  count = length(local.zones)

  vpc_id                  = aws_vpc.main.id
  availability_zone       = local.zones[count.index]
  cidr_block              = cidrsubnet(local.vpc_cidr, 8, count.index)
  map_public_ip_on_launch = true

  tags = { Name = "mnemozyne-public-${local.zones[count.index]}" }
}

resource "aws_route_table" "public" {
  vpc_id = aws_vpc.main.id

  route {
    cidr_block = "0.0.0.0/0"
    gateway_id = aws_internet_gateway.main.id
  }

  tags = { Name = "mnemozyne-public" }
}

resource "aws_route_table_association" "public" {
  count = length(aws_subnet.public)

  subnet_id      = aws_subnet.public[count.index].id
  route_table_id = aws_route_table.public.id
}

# Free gateway endpoints: S3 (ECR image layers, inbox) and DynamoDB (text cache) traffic stays inside AWS.
resource "aws_vpc_endpoint" "gateway" {
  for_each = toset(["s3", "dynamodb"])

  vpc_id            = aws_vpc.main.id
  service_name      = "com.amazonaws.eu-north-1.${each.key}"
  vpc_endpoint_type = "Gateway"
  route_table_ids   = [aws_route_table.public.id]

  tags = { Name = "mnemozyne-${each.key}" }
}
