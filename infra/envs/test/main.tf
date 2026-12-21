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

# Test environment with its own VPC, cluster and namespace (ADR 0024). The app runs 1 task all the time and every
# build on main deploys to it (ADR 0023); the workers scale on their queues. Password in front of the app (ADR 0019).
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
