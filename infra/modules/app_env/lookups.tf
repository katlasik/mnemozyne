# The ECR repositories are the only resources shared with other environments (infra/shared, ADR 0024), found by
# name so no state bucket name is needed here.

data "aws_region" "current" {}

data "aws_caller_identity" "current" {}

data "aws_ecr_repository" "image" {
  for_each = toset(["app", "caddy", "piper", "whisper", "judge"])

  name = "mnemozyne/${each.key}"
}

locals {
  prefix = "mnemozyne-${var.name}"
  image  = { for name, repo in data.aws_ecr_repository.image : name => "${repo.repository_url}:${var.image_tag}" }
}
