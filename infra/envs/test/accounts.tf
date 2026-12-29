# Players' accounts (ADR 0035): Cognito holds the e-mail, the password and the Google identity; the app keeps the
# player's name and games in Postgres, keyed by Cognito's sub, and sets its own login cookie.

locals {
  # Turn on after scripts/cognito-google.sh has created the Google provider in the pool (README, "Login with
  # Google"). The provider stays outside Terraform, so its client secret never reaches the state, which the plan role
  # can read (ADR 0015).
  google_login = false
  # Cognito's prefix domains are unique per region; a hash of the account keeps ours from clashing with anyone's
  # without putting the account id in a public URL
  accounts_domain = "${local.prefix}-${substr(sha1(data.aws_caller_identity.current.account_id), 0, 8)}"
  # The Google login's code comes back to the app (backend/src/auth.rs, GOOGLE_CALLBACK_PATH)
  google_callback_url = "https://${aws_cloudfront_distribution.main.domain_name}/api/auth/google/callback"
}

resource "aws_cognito_user_pool" "players" {
  name = local.prefix

  # The e-mail address is the username; Cognito confirms it with a code before the account can log in
  username_attributes      = ["email"]
  auto_verified_attributes = ["email"]
  deletion_protection      = "INACTIVE"

  username_configuration {
    case_sensitive = false
  }

  # The app also asks for a letter (backend/src/auth.rs, valid_password); Cognito can only ask for a case
  password_policy {
    minimum_length                   = 8
    require_numbers                  = true
    require_lowercase                = false
    require_uppercase                = false
    require_symbols                  = false
    temporary_password_validity_days = 7
  }

  account_recovery_setting {
    recovery_mechanism {
      name     = "verified_email"
      priority = 1
    }
  }

  # Cognito's own mail, about 50 a day, until SES and the domain exist (ADR 0035)
  email_configuration {
    email_sending_account = "COGNITO_DEFAULT"
  }

  # Cognito uses this one message for the confirmation code and for the password reset code
  verification_message_template {
    default_email_option = "CONFIRM_WITH_CODE"
    email_subject        = "Twój kod do Mnemozyne"
    email_message        = "Cześć!\n\nTwój kod do Mnemozyne: {####}\n\nWpisz go w Mnemozyne. Jeśli to nie Ty, zignoruj tę wiadomość."
  }
}

resource "aws_cognito_user_pool_domain" "players" {
  domain       = local.accounts_domain
  user_pool_id = aws_cognito_user_pool.players.id
}

# The app's client: no secret, so nothing about it is secret; the backend logs players in with USER_PASSWORD_AUTH
# and exchanges Google logins' codes with PKCE
resource "aws_cognito_user_pool_client" "app" {
  name         = "app"
  user_pool_id = aws_cognito_user_pool.players.id

  generate_secret               = false
  explicit_auth_flows           = ["ALLOW_USER_PASSWORD_AUTH", "ALLOW_REFRESH_TOKEN_AUTH"]
  prevent_user_existence_errors = "ENABLED"
  enable_token_revocation       = true

  allowed_oauth_flows_user_pool_client = true
  allowed_oauth_flows                  = ["code"]
  allowed_oauth_scopes                 = ["openid", "email", "profile"]
  callback_urls                        = [local.google_callback_url]
  supported_identity_providers         = local.google_login ? ["COGNITO", "Google"] : ["COGNITO"]
}
