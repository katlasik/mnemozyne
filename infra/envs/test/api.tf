# The API (ADR 0011): an HTTP API that reaches the app task through a VPC link and the address Cloud Map holds for it.
# CloudFront sends /api/* here (frontend.tf); the API's own URL works too and bypasses CloudFront.

locals {
  # ADR 0011: what the public can cost is capped by these and by the workers' maximums (scaling.tf)
  api_rate_limit  = 20
  api_burst_limit = 40
}

# Only the VPC link's network interfaces, which may reach the app's port and nothing else
resource "aws_security_group" "vpc_link" {
  name        = "${local.prefix}-vpc-link"
  description = "API Gateway VPC link: out only to the app task"
  vpc_id      = aws_vpc.main.id
}

resource "aws_vpc_security_group_egress_rule" "vpc_link_to_app" {
  security_group_id            = aws_security_group.vpc_link.id
  description                  = "The app port"
  ip_protocol                  = "tcp"
  from_port                    = local.app_port
  to_port                      = local.app_port
  referenced_security_group_id = aws_security_group.app.id
}

resource "aws_vpc_security_group_ingress_rule" "app_from_vpc_link" {
  security_group_id            = aws_security_group.app.id
  description                  = "Requests from the API Gateway VPC link"
  ip_protocol                  = "tcp"
  from_port                    = local.app_port
  to_port                      = local.app_port
  referenced_security_group_id = aws_security_group.vpc_link.id
}

resource "aws_apigatewayv2_vpc_link" "main" {
  name               = local.prefix
  subnet_ids         = [for subnet in aws_subnet.public : subnet.id]
  security_group_ids = [aws_security_group.vpc_link.id]
}

resource "aws_apigatewayv2_api" "main" {
  name          = local.prefix
  protocol_type = "HTTP"
}

# Every request goes to the app unchanged; paths outside /api are 404s there (ADR 0011)
resource "aws_apigatewayv2_integration" "app" {
  api_id             = aws_apigatewayv2_api.main.id
  integration_type   = "HTTP_PROXY"
  integration_method = "ANY"
  connection_type    = "VPC_LINK"
  connection_id      = aws_apigatewayv2_vpc_link.main.id
  integration_uri    = aws_service_discovery_service.app.arn
}

resource "aws_apigatewayv2_route" "app" {
  api_id    = aws_apigatewayv2_api.main.id
  route_key = "$default"
  target    = "integrations/${aws_apigatewayv2_integration.app.id}"
}

resource "aws_apigatewayv2_stage" "default" {
  api_id      = aws_apigatewayv2_api.main.id
  name        = "$default"
  auto_deploy = true

  default_route_settings {
    throttling_rate_limit  = local.api_rate_limit
    throttling_burst_limit = local.api_burst_limit
  }
}

output "api_url" {
  description = "The API's own URL, for a check without CloudFront"
  value       = aws_apigatewayv2_stage.default.invoke_url
}
