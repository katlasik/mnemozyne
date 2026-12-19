output "url" {
  description = "The test site"
  value       = "https://${local.site_address}"
}

output "basic_auth_user" {
  value = var.basic_auth_user
}

output "basic_auth_password" {
  description = "Read with: terraform output -raw basic_auth_password"
  value       = random_password.basic_auth.result
  sensitive   = true
}

output "instance_id" {
  description = "Shell on the instance: aws ssm start-session --target <id>"
  value       = aws_instance.app.id
}

output "db_host" {
  description = "RDS endpoint, reachable from the instance only"
  value       = aws_db_instance.db.address
}

output "deploy_bucket" {
  value = aws_s3_bucket.deploy.bucket
}

output "github_variables" {
  description = "Repository variables the deploy workflow reads (set them with gh variable set, see README)"
  value = {
    AWS_REGION          = var.region
    AWS_DEPLOY_ROLE_ARN = aws_iam_role.github_deploy.arn
    DEPLOY_BUCKET       = aws_s3_bucket.deploy.bucket
    ECR_REGISTRY        = local.ecr_registry
    INSTANCE_ID         = aws_instance.app.id
  }
}
