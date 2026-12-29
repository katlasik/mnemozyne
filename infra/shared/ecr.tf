# One repository per image (Dockerfile targets app, whisper and judge; piper/), tagged with the commit sha. judge-gpu
# is the judge target built for linux/amd64, for the GPU instance (ADR 0036).

locals {
  images = ["app", "whisper", "judge", "judge-gpu", "piper"]
  # Images kept per repository; older ones are deleted
  kept_images = 10
}

resource "aws_ecr_repository" "image" {
  for_each = toset(local.images)

  name                 = "mnemozyne/${each.key}"
  image_tag_mutability = "IMMUTABLE"

  image_scanning_configuration {
    scan_on_push = true
  }
}

# Counts every image, tagged or not. The build workflow pushes plain single-platform images (no provenance
# attestations), so each push adds exactly one.
resource "aws_ecr_lifecycle_policy" "image" {
  for_each = aws_ecr_repository.image

  repository = each.value.name
  policy = jsonencode({
    rules = [
      {
        rulePriority = 1
        description  = "Keep the last ${local.kept_images} images"
        selection    = { tagStatus = "any", countType = "imageCountMoreThan", countNumber = local.kept_images }
        action       = { type = "expire" }
      },
    ]
  })
}
