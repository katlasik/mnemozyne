# The public entry point (ADR 0011): CloudFront serves the built frontend from a private bucket and sends /api/* to
# the API (api.tf), uncached. The browser sees one origin, so there is no CORS.

locals {
  # The deploy (.github/workflows/deploy.yml) uploads the hashed build output here and index.html at the bucket's root
  assets_prefix = "assets/"
  # ADR 0011: superseded assets stay this long, so tabs opened before a deploy keep working
  stale_asset_days = 30
  # The deploy marks an asset the new build no longer has by copying it onto itself with this tag, which restarts
  # its age, so the lifecycle rule deletes it stale_asset_days after the deploy that superseded it
  stale_tag = { key = "stale", value = "true" }
}

resource "aws_s3_bucket" "frontend" {
  bucket = "${local.prefix}-frontend-${local.account_id}"
}

resource "aws_s3_bucket_public_access_block" "frontend" {
  bucket                  = aws_s3_bucket.frontend.id
  block_public_acls       = true
  ignore_public_acls      = true
  block_public_policy     = true
  restrict_public_buckets = true
}

resource "aws_s3_bucket_ownership_controls" "frontend" {
  bucket = aws_s3_bucket.frontend.id

  rule {
    object_ownership = "BucketOwnerEnforced"
  }
}

resource "aws_s3_bucket_lifecycle_configuration" "frontend" {
  bucket = aws_s3_bucket.frontend.id

  rule {
    id     = "expire-stale-assets"
    status = "Enabled"

    filter {
      and {
        prefix = local.assets_prefix
        tags   = { (local.stale_tag.key) = local.stale_tag.value }
      }
    }

    expiration {
      days = local.stale_asset_days
    }
  }

  rule {
    id     = "abort-incomplete-uploads"
    status = "Enabled"

    filter {}

    abort_incomplete_multipart_upload {
      days_after_initiation = 1
    }
  }
}

resource "aws_cloudfront_origin_access_control" "frontend" {
  name                              = "${local.prefix}-frontend"
  description                       = "CloudFront reads the frontend bucket"
  origin_access_control_origin_type = "s3"
  signing_behavior                  = "always"
  signing_protocol                  = "sigv4"
}

# Only this distribution may read the bucket
resource "aws_s3_bucket_policy" "frontend" {
  bucket = aws_s3_bucket.frontend.id
  policy = jsonencode({
    Version = "2012-10-17"
    Statement = [
      {
        Effect    = "Allow"
        Principal = { Service = "cloudfront.amazonaws.com" }
        Action    = "s3:GetObject"
        Resource  = "${aws_s3_bucket.frontend.arn}/*"
        Condition = { StringEquals = { "AWS:SourceArn" = aws_cloudfront_distribution.main.arn } }
      },
    ]
  })

  depends_on = [aws_s3_bucket_public_access_block.frontend]
}

# Client-side routes such as /questions have no file extension: serve index.html for them (ADR 0011)
resource "aws_cloudfront_function" "spa_routes" {
  name    = "${local.prefix}-spa-routes"
  runtime = "cloudfront-js-2.0"
  comment = "Paths without a file extension get /index.html"
  publish = true
  code    = <<-JS
    function handler(event) {
      var request = event.request;
      var last = request.uri.split('/').pop();
      if (last.indexOf('.') === -1) {
        request.uri = '/index.html';
      }
      return request;
    }
  JS
}

data "aws_cloudfront_cache_policy" "caching_optimized" {
  name = "Managed-CachingOptimized"
}

data "aws_cloudfront_cache_policy" "caching_disabled" {
  name = "Managed-CachingDisabled"
}

# Everything the browser sends (cookies, query, headers) except Host, which API Gateway needs to be its own
data "aws_cloudfront_origin_request_policy" "all_viewer_except_host" {
  name = "Managed-AllViewerExceptHostHeader"
}

locals {
  frontend_origin = "frontend"
  api_origin      = "api"
  # The stage's invoke URL without https:// and the trailing slash
  api_domain = trimsuffix(trimprefix(aws_apigatewayv2_stage.default.invoke_url, "https://"), "/")
}

resource "aws_cloudfront_distribution" "main" {
  enabled             = true
  comment             = local.prefix
  default_root_object = "index.html"
  # North America and Europe only: the cheapest class, and test's players are in Europe
  price_class  = "PriceClass_100"
  http_version = "http2and3"

  origin {
    origin_id                = local.frontend_origin
    domain_name              = aws_s3_bucket.frontend.bucket_regional_domain_name
    origin_access_control_id = aws_cloudfront_origin_access_control.frontend.id
  }

  origin {
    origin_id   = local.api_origin
    domain_name = local.api_domain

    custom_origin_config {
      http_port              = 80
      https_port             = 443
      origin_protocol_policy = "https-only"
      origin_ssl_protocols   = ["TLSv1.2"]
    }
  }

  # The frontend. How long a file stays cached comes from the Cache-Control the deploy sets on it: a year for the
  # hashed assets, revalidated on every load for index.html.
  default_cache_behavior {
    target_origin_id       = local.frontend_origin
    viewer_protocol_policy = "redirect-to-https"
    allowed_methods        = ["GET", "HEAD"]
    cached_methods         = ["GET", "HEAD"]
    compress               = true
    cache_policy_id        = data.aws_cloudfront_cache_policy.caching_optimized.id

    function_association {
      event_type   = "viewer-request"
      function_arn = aws_cloudfront_function.spa_routes.arn
    }
  }

  ordered_cache_behavior {
    path_pattern             = "/api/*"
    target_origin_id         = local.api_origin
    viewer_protocol_policy   = "redirect-to-https"
    allowed_methods          = ["DELETE", "GET", "HEAD", "OPTIONS", "PATCH", "POST", "PUT"]
    cached_methods           = ["GET", "HEAD"]
    compress                 = true
    cache_policy_id          = data.aws_cloudfront_cache_policy.caching_disabled.id
    origin_request_policy_id = data.aws_cloudfront_origin_request_policy.all_viewer_except_host.id
  }

  restrictions {
    geo_restriction {
      restriction_type = "none"
    }
  }

  # The *.cloudfront.net certificate until a custom domain is chosen (ADR 0011)
  viewer_certificate {
    cloudfront_default_certificate = true
  }
}

# The deploy (.github/workflows/deploy.yml) reads the distribution's id here for its invalidations, so no repository
# variable has to be set by hand and a recreated distribution needs no step. Not a secret: the plan role may read
# exactly this parameter (scripts/bootstrap-aws.sh), as the name there must match.
resource "aws_ssm_parameter" "distribution_id" {
  name  = "/${local.prefix}/distribution-id"
  type  = "String"
  value = aws_cloudfront_distribution.main.id
}

# What the deploy needs here; the role itself and its ECS permissions are in infra/shared
data "aws_iam_role" "github_test" {
  name = "github-test"
}

resource "aws_iam_role_policy" "github_test_frontend" {
  name = "deploy-test-frontend"
  role = data.aws_iam_role.github_test.id
  policy = jsonencode({
    Version = "2012-10-17"
    Statement = [
      {
        Effect   = "Allow"
        Action   = ["s3:ListBucket"]
        Resource = aws_s3_bucket.frontend.arn
      },
      {
        # Uploads the build and tags superseded assets by copying them onto themselves
        Effect   = "Allow"
        Action   = ["s3:GetObject", "s3:GetObjectTagging", "s3:PutObject", "s3:PutObjectTagging"]
        Resource = "${aws_s3_bucket.frontend.arn}/*"
      },
      {
        Effect   = "Allow"
        Action   = ["cloudfront:CreateInvalidation", "cloudfront:GetInvalidation"]
        Resource = aws_cloudfront_distribution.main.arn
      },
      {
        Effect   = "Allow"
        Action   = ["ssm:GetParameter"]
        Resource = aws_ssm_parameter.distribution_id.arn
      },
    ]
  })
}

output "url" {
  description = "Test's public URL"
  value       = "https://${aws_cloudfront_distribution.main.domain_name}"
}

output "frontend_bucket" {
  description = "Where the deploy uploads the built frontend"
  value       = aws_s3_bucket.frontend.id
}

output "distribution_id" {
  description = "Test's CloudFront distribution; the deploy reads it from the distribution_id parameter"
  value       = aws_cloudfront_distribution.main.id
}
