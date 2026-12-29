terraform {
  required_version = ">= 1.10"

  required_providers {
    aws = {
      source  = "hashicorp/aws"
      version = "~> 6.0"
    }
    # Zips the cleanup and restart Lambdas (cleanup.tf, restart.tf)
    archive = {
      source  = "hashicorp/archive"
      version = "~> 2.7"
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
