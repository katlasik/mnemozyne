# One repository per image (Dockerfile targets app, whisper, judge; piper/). Images are tagged with
# the commit sha on main.

locals {
  images = ["app", "piper", "whisper", "judge"]
  # Images kept per repository; older ones are deleted.
  kept_images = 20
}

resource "aws_ecr_repository" "image" {
  for_each = toset(local.images)

  name                 = "mnemozyne/${each.key}"
  image_tag_mutability = "IMMUTABLE"

  image_scanning_configuration {
    scan_on_push = true
  }
}

resource "aws_ecr_lifecycle_policy" "image" {
  for_each = aws_ecr_repository.image

  repository = each.value.name
  policy = jsonencode({
    rules = [
      {
        rulePriority = 1
        description  = "Untagged layers"
        selection    = { tagStatus = "untagged", countType = "sinceImagePushed", countUnit = "days", countNumber = 1 }
        action       = { type = "expire" }
      },
      {
        rulePriority = 2
        description  = "Older images"
        selection    = { tagStatus = "any", countType = "imageCountMoreThan", countNumber = local.kept_images }
        action       = { type = "expire" }
      },
    ]
  })
}
