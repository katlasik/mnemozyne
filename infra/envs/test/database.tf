# Test's database (ADR 0010): RDS PostgreSQL, not public, reachable only from the app task. RDS keeps the master
# password in Secrets Manager, so it never reaches the state; the app task gets it from there.

resource "aws_db_subnet_group" "main" {
  name       = local.prefix
  subnet_ids = [for subnet in aws_subnet.public : subnet.id]
}

resource "aws_db_instance" "main" {
  identifier     = local.prefix
  engine         = "postgres"
  engine_version = "17" # the version in docker-compose.yml
  instance_class = "db.t4g.micro"

  allocated_storage = 20
  storage_type      = "gp3"
  storage_encrypted = true

  db_name                     = "mnemozyne"
  username                    = "mnemozyne"
  manage_master_user_password = true
  # Postgres 15 and later on RDS refuse connections without TLS (rds.force_ssl defaults to 1)

  db_subnet_group_name   = aws_db_subnet_group.main.name
  vpc_security_group_ids = [aws_security_group.database.id]
  publicly_accessible    = false
  multi_az               = false
  port                   = local.postgres_port

  # The account's free plan allows at most 1 day of automated backups (ADR 0019)
  backup_retention_period    = 1
  auto_minor_version_upgrade = true

  # The questions are added by hand and live only here: keep a snapshot if the instance is ever deleted, and make
  # deleting it a deliberate two-step change
  deletion_protection       = true
  skip_final_snapshot       = false
  final_snapshot_identifier = "${local.prefix}-final"
}
