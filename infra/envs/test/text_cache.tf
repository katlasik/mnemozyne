# Cache of LLM text that doesn't depend on the player (ADR 0008): the app's TEXT_CACHE_TABLE (backend/src/dynamo.rs)

resource "aws_dynamodb_table" "text_cache" {
  name         = "${local.prefix}-text"
  billing_mode = "PAY_PER_REQUEST"
  hash_key     = "key"

  attribute {
    name = "key"
    type = "S"
  }
}
