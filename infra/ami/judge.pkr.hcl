# The judge's machine image (ADR 0036): the ECS GPU-optimized Amazon Linux AMI with the judge-gpu image already
# pulled, so a fresh Spot instance downloads only the layers a later commit changed. Built by .github/workflows/ami.yml.

packer {
  required_plugins {
    amazon = {
      source  = "github.com/hashicorp/amazon"
      version = "~> 1.8"
    }
  }
}

variable "region" {
  type = string
}

# <account>.dkr.ecr.<region>.amazonaws.com/mnemozyne/judge-gpu:<tag>
variable "image" {
  type = string
}

# From `aws ecr get-login-password` on the runner, valid for 12 hours; the instance has no role of its own
variable "registry_password" {
  type      = string
  sensitive = true
}

# The AMI's name, unique per build
variable "name" {
  type = string
}

locals {
  registry = split("/", var.image)[0]
}

# AWS's current ECS GPU-optimized Amazon Linux 2023 AMI
data "amazon-parameterstore" "base" {
  name   = "/aws/service/ecs/optimized-ami/amazon-linux-2023/gpu/recommended/image_id"
  region = var.region
}

source "amazon-ebs" "judge" {
  region     = var.region
  source_ami = data.amazon-parameterstore.base.value
  ami_name   = var.name
  # Pulling needs no GPU: a small x86 instance builds the image for the GPU ones
  instance_type = "t3.large"
  # Test's public subnets; Packer opens SSH only to the runner's address for the build
  subnet_filter {
    filters = { "tag:Name" = "mnemozyne-test-public-*" }
    random  = true
  }
  associate_public_ip_address               = true
  temporary_security_group_source_public_ip = true
  ssh_username                              = "ec2-user"

  # The base AMI's 30 GB plus the judge image (~10 GB with Ollama's CUDA libraries and the model) and room for the
  # layers a later commit adds
  launch_block_device_mappings {
    device_name           = "/dev/xvda"
    volume_size           = 60
    volume_type           = "gp3"
    delete_on_termination = true
  }

  tags = {
    project = "mnemozyne"
    role    = "judge"
    image   = var.image
  }
}

build {
  sources = ["source.amazon-ebs.judge"]

  provisioner "shell" {
    environment_vars = ["REGISTRY=${local.registry}", "IMAGE=${var.image}", "REGISTRY_PASSWORD=${var.registry_password}"]
    inline = [
      "set -eu",
      "echo \"$REGISTRY_PASSWORD\" | sudo docker login --username AWS --password-stdin \"$REGISTRY\"",
      "sudo docker pull \"$IMAGE\"",
      "sudo docker logout \"$REGISTRY\"",
      "sudo rm -f /root/.docker/config.json",
      # The agent started on boot; without this its state from the build would come with every instance
      "sudo systemctl stop ecs",
      "sudo rm -rf /var/lib/ecs/data/*",
    ]
  }
}
