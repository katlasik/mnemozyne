# The environment's HTTPS entry point (ADR 0011): an HTTP API with its own AWS-provided URL, reaching the app task
# (or its Caddy sidecar) through a VPC link and Cloud Map.

locals {
  # Requests per second over the whole API; a few testers need far less, and it caps the bill if the URL leaks.
  throttle_rate  = 20
  throttle_burst = 40
}

# The VPC link's network interfaces may only reach this environment's app task.
resource "aws_security_group" "vpc_link" {
  name        = "${local.prefix}-vpc-link"
  description = "API Gateway VPC link"
  vpc_id      = data.aws_vpc.main.id
}

resource "aws_vpc_security_group_egress_rule" "vpc_link" {
  security_group_id            = aws_security_group.vpc_link.id
  referenced_security_group_id = aws_security_group.app.id
  ip_protocol                  = "tcp"
  from_port                    = local.entry_port
  to_port                      = local.entry_port
}

resource "aws_apigatewayv2_vpc_link" "main" {
  name               = local.prefix
  subnet_ids         = data.aws_subnets.public.ids
  security_group_ids = [aws_security_group.vpc_link.id]
}

resource "aws_apigatewayv2_api" "main" {
  name          = local.prefix
  protocol_type = "HTTP"
}

resource "aws_apigatewayv2_integration" "app" {
  api_id             = aws_apigatewayv2_api.main.id
  integration_type   = "HTTP_PROXY"
  integration_method = "ANY"
  connection_type    = "VPC_LINK"
  connection_id      = aws_apigatewayv2_vpc_link.main.id
  integration_uri    = aws_service_discovery_service.app.arn
}

resource "aws_apigatewayv2_route" "default" {
  api_id    = aws_apigatewayv2_api.main.id
  route_key = "$default"
  target    = "integrations/${aws_apigatewayv2_integration.app.id}"
}

resource "aws_apigatewayv2_stage" "default" {
  api_id      = aws_apigatewayv2_api.main.id
  name        = "$default"
  auto_deploy = true

  default_route_settings {
    throttling_rate_limit  = local.throttle_rate
    throttling_burst_limit = local.throttle_burst
  }
}
