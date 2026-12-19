terraform {
  required_version = ">= 1.6"
  required_providers {
    aws    = { source = "hashicorp/aws", version = "~> 6.0" }
    random = { source = "hashicorp/random", version = "~> 3.6" }
  }
  # State is kept locally (terraform.tfstate, gitignored). Move it to an S3 backend before several people apply.
}

provider "aws" {
  region = var.region
  default_tags {
    tags = { Project = "mnemozyne", Environment = var.env }
  }
}
