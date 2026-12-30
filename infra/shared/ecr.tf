# One repository per image (Dockerfile targets app, whisper and judge; piper/), tagged with the commit sha

locals {
  images = ["app", "whisper", "judge", "judge-gpu", "piper"]
  # ADR 0038: judge-gpu, the GPU judge's image, is no longer built. ECR deletes a repository that still holds images
  # only with force_delete, which Terraform reads from its state, so judge-gpu leaves `images` in a later change,
  # once this one is applied.
  removed_images = ["judge-gpu"]
  # Images kept per repository; older ones are deleted
  kept_images = 10
}

resource "aws_ecr_repository" "image" {
  for_each = toset(local.images)

  name                 = "mnemozyne/${each.key}"
  image_tag_mutability = "IMMUTABLE"
  force_delete         = contains(local.removed_images, each.key)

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
