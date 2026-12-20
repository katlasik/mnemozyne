terraform {
  required_version = ">= 1.10"

  required_providers {
    aws = {
      source  = "hashicorp/aws"
      version = "~> 6.0"
    }
  }

  # The bucket name is passed at init time: terraform init -backend-config="bucket=<TF_STATE_BUCKET>"
  backend "s3" {
    key          = "envs/test/terraform.tfstate"
    region       = "eu-north-1"
    use_lockfile = true
    encrypt      = true
  }
}

provider "aws" {
  region = "eu-north-1"

  default_tags {
    tags = {
      project = "mnemozyne"
      managed = "terraform"
    }
  }
}

# On-demand test environment (ADR 0013, 0017): everything starts at 0 tasks; the "Start test" workflow deploys and
# scales the app to 1. Password in front of the app (ADR 0019).
module "env" {
  source = "../../modules/app_env"

  name       = "test"
  basic_auth = true
}

output "url" {
  value = module.env.url
}

output "cluster" {
  value = module.env.cluster
}

output "services" {
  value = module.env.services
}

output "data_bucket" {
  value = module.env.data_bucket
}

output "seed_key" {
  value = module.env.seed_key
}
