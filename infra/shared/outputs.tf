# Read by the environment roots through terraform_remote_state.

output "vpc_id" {
  value = aws_vpc.main.id
}

output "subnet_ids" {
  value = aws_subnet.public[*].id
}

output "ecr_repository_urls" {
  description = "Repository URL per image (app, caddy, piper, whisper, judge)"
  value       = { for name, repo in aws_ecr_repository.image : name => repo.repository_url }
}

output "cluster_name" {
  value = aws_ecs_cluster.main.name
}

output "cluster_arn" {
  value = aws_ecs_cluster.main.arn
}

output "service_discovery_namespace_id" {
  value = aws_service_discovery_private_dns_namespace.main.id
}

output "vpc_link_id" {
  value = aws_apigatewayv2_vpc_link.main.id
}

output "vpc_link_security_group_id" {
  value = aws_security_group.vpc_link.id
}
