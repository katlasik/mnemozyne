# One repository per image (Dockerfile targets app, whisper, judge; caddy/ and piper/). Images are tagged with
# the commit sha on main and pr-<n>-<sha> for previews.

locals {
  images = ["app", "caddy", "piper", "whisper", "judge"]
  # Main-branch images kept per repository; older ones are deleted.
  kept_images = 20
  # Days preview images are kept.
  preview_image_days = 14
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
        description  = "Preview images"
        selection    = { tagStatus = "tagged", tagPrefixList = ["pr-"], countType = "sinceImagePushed", countUnit = "days", countNumber = local.preview_image_days }
        action       = { type = "expire" }
      },
      {
        rulePriority = 3
        description  = "Older main-branch images"
        selection    = { tagStatus = "any", countType = "imageCountMoreThan", countNumber = local.kept_images }
        action       = { type = "expire" }
      },
    ]
  })
}
