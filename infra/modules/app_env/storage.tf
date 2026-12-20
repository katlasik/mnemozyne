# Text cache (ADR 0015) and the bucket for dev-bar reports and the seed questions.

resource "aws_dynamodb_table" "text_cache" {
  name         = "${local.prefix}-text-cache"
  billing_mode = "PAY_PER_REQUEST"
  hash_key     = "key"

  attribute {
    name = "key"
    type = "S"
  }
}

# Reports at the top level (INBOX_BUCKET); questions.jsonl, which isn't in the repository, uploaded by hand to
# seed/questions.jsonl and copied into the app task at start (ADR 0017).
resource "aws_s3_bucket" "data" {
  bucket = "${local.prefix}-data-${data.aws_caller_identity.current.account_id}"
}

resource "aws_s3_bucket_public_access_block" "data" {
  bucket                  = aws_s3_bucket.data.id
  block_public_acls       = true
  block_public_policy     = true
  ignore_public_acls      = true
  restrict_public_buckets = true
}

resource "aws_s3_bucket_ownership_controls" "data" {
  bucket = aws_s3_bucket.data.id

  rule {
    object_ownership = "BucketOwnerEnforced"
  }
}

locals {
  seed_key = "seed/questions.jsonl"
}
