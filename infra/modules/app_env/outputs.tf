# Read by the deploy workflows (terraform output) to find what to update.

output "url" {
  description = "The environment's HTTPS URL"
  value       = aws_apigatewayv2_stage.default.invoke_url
}

output "cluster" {
  value = data.aws_ecs_cluster.main.cluster_name
}

output "services" {
  description = "ECS service name per task (app, whisper, judge)"
  value       = merge({ app = aws_ecs_service.app.name }, { for k, s in aws_ecs_service.worker : k => s.name })
}

output "data_bucket" {
  description = "Bucket with the dev-bar reports; upload questions.jsonl to seed_key before the first start"
  value       = aws_s3_bucket.data.id
}

output "seed_key" {
  value = local.seed_key
}
