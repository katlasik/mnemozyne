data "aws_caller_identity" "current" {}

data "aws_vpc" "default" {
  default = true
}

data "aws_subnets" "default" {
  filter {
    name   = "vpc-id"
    values = [data.aws_vpc.default.id]
  }
}

data "aws_ssm_parameter" "al2023_ami" {
  name = "/aws/service/ami-amazon-linux-latest/al2023-ami-kernel-default-x86_64"
}

locals {
  name         = "mnemozyne-${var.env}"
  ecr_registry = "${data.aws_caller_identity.current.account_id}.dkr.ecr.${var.region}.amazonaws.com"
  # sslip.io resolves 1-2-3-4.sslip.io to 1.2.3.4: a free hostname Let's Encrypt can issue a certificate for
  site_address = "${replace(aws_eip.app.public_ip, ".", "-")}.sslip.io"
}

# --- network ---

resource "aws_eip" "app" {
  domain = "vpc"
  tags   = { Name = local.name }
}

resource "aws_security_group" "app" {
  name        = local.name
  description = "Mnemozyne ${var.env}: HTTP (Let's Encrypt, redirect) and HTTPS; no SSH (use SSM)"
  vpc_id      = data.aws_vpc.default.id

  ingress {
    description = "HTTP"
    from_port   = 80
    to_port     = 80
    protocol    = "tcp"
    cidr_blocks = ["0.0.0.0/0"]
  }
  ingress {
    description = "HTTPS"
    from_port   = 443
    to_port     = 443
    protocol    = "tcp"
    cidr_blocks = ["0.0.0.0/0"]
  }
  egress {
    from_port   = 0
    to_port     = 0
    protocol    = "-1"
    cidr_blocks = ["0.0.0.0/0"]
  }
}

# --- database: RDS PostgreSQL, reachable only from the instance ---

resource "aws_security_group" "db" {
  name        = "${local.name}-db"
  description = "Mnemozyne ${var.env} database: Postgres from the app instance only"
  vpc_id      = data.aws_vpc.default.id

  ingress {
    description     = "Postgres from the app"
    from_port       = 5432
    to_port         = 5432
    protocol        = "tcp"
    security_groups = [aws_security_group.app.id]
  }
}

resource "aws_db_subnet_group" "db" {
  name       = local.name
  subnet_ids = data.aws_subnets.default.ids
}

resource "aws_db_instance" "db" {
  identifier     = local.name
  engine         = "postgres"
  engine_version = "17"
  instance_class = var.db_instance_class

  allocated_storage = var.db_storage_gb
  storage_type      = "gp2"
  storage_encrypted = true

  db_name  = "mnemozyne"
  username = "mnemozyne"
  password = random_password.postgres.result

  db_subnet_group_name   = aws_db_subnet_group.db.name
  vpc_security_group_ids = [aws_security_group.db.id]
  publicly_accessible    = false
  multi_az               = false

  backup_retention_period    = var.db_backup_days
  auto_minor_version_upgrade = true
  apply_immediately          = true
  # a test database: destroy removes it without a final snapshot
  skip_final_snapshot = true
  deletion_protection = false
}

# --- instance ---

resource "aws_instance" "app" {
  ami                    = data.aws_ssm_parameter.al2023_ami.value
  instance_type          = var.instance_type
  iam_instance_profile   = aws_iam_instance_profile.app.name
  vpc_security_group_ids = [aws_security_group.app.id]

  user_data = templatefile("${path.module}/user_data.sh.tftpl", {
    env_name     = var.env
    region       = var.region
    bucket       = aws_s3_bucket.deploy.bucket
    ecr_registry = local.ecr_registry
  })

  root_block_device {
    volume_type = "gp3"
    volume_size = var.disk_gb
    encrypted   = true
  }

  metadata_options {
    http_tokens = "required"
    # containers on the instance must not borrow its IAM role
    http_put_response_hop_limit = 1
  }

  tags = { Name = local.name }

  lifecycle {
    # a newer AMI must not replace the instance (and its database) on the next apply
    ignore_changes = [ami]
  }
}

resource "aws_eip_association" "app" {
  instance_id   = aws_instance.app.id
  allocation_id = aws_eip.app.id
}

# --- images and files ---

resource "aws_ecr_repository" "images" {
  for_each             = toset(["mnemozyne-app", "mnemozyne-piper"])
  name                 = each.key
  image_tag_mutability = "MUTABLE"
  force_delete         = true
}

resource "aws_ecr_lifecycle_policy" "images" {
  for_each   = aws_ecr_repository.images
  repository = each.value.name
  policy = jsonencode({
    rules = [{
      rulePriority = 1
      description  = "keep the last 10 images"
      selection    = { tagStatus = "any", countType = "imageCountMoreThan", countNumber = 10 }
      action       = { type = "expire" }
    }]
  })
}

# deploy/ (compose file, Caddyfile, deploy.sh) and questions.jsonl
resource "aws_s3_bucket" "deploy" {
  bucket_prefix = "${local.name}-"
  force_destroy = true
}

resource "aws_s3_bucket_public_access_block" "deploy" {
  bucket                  = aws_s3_bucket.deploy.id
  block_public_acls       = true
  block_public_policy     = true
  ignore_public_acls      = true
  restrict_public_buckets = true
}

# --- settings read by deploy.sh (the LLM API key is added by hand, see README) ---

resource "random_password" "basic_auth" {
  length  = 20
  special = false
}

resource "random_password" "postgres" {
  length  = 32
  special = false
}

resource "aws_ssm_parameter" "plain" {
  for_each = {
    site_address    = local.site_address
    db_host         = aws_db_instance.db.address
    basic_auth_user = var.basic_auth_user
    llm_api_url     = var.llm_api_url
    llm_api_model   = var.llm_api_model

    llm_api_reasoning_effort = var.llm_api_reasoning_effort
  }
  name  = "/mnemozyne/${var.env}/${each.key}"
  type  = "String"
  value = each.value
}

resource "aws_ssm_parameter" "secret" {
  for_each = {
    basic_auth_password = random_password.basic_auth.result
    postgres_password   = random_password.postgres.result
  }
  name  = "/mnemozyne/${var.env}/${each.key}"
  type  = "SecureString"
  value = each.value
}

# --- cost alert ---

resource "aws_budgets_budget" "monthly" {
  count        = var.budget_email == "" ? 0 : 1
  name         = local.name
  budget_type  = "COST"
  limit_amount = tostring(var.monthly_budget_usd)
  limit_unit   = "USD"
  time_unit    = "MONTHLY"

  notification {
    comparison_operator        = "GREATER_THAN"
    threshold                  = 80
    threshold_type             = "PERCENTAGE"
    notification_type          = "FORECASTED"
    subscriber_email_addresses = [var.budget_email]
  }
  notification {
    comparison_operator        = "GREATER_THAN"
    threshold                  = 100
    threshold_type             = "PERCENTAGE"
    notification_type          = "ACTUAL"
    subscriber_email_addresses = [var.budget_email]
  }
}
