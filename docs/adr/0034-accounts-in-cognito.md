# 0034. Accounts in Amazon Cognito, with e-mail and password or Google

- Status: Accepted
- Date: 2026-12-27
- Discussion: https://github.com/katlasik/mnemozyne/issues/63
- Amends: [0005](0005-external-services-behind-traits.md), [0018](0018-accounts-on-test.md)

## Context

Since #38, #79 and #82 the app keeps accounts itself: argon2 password hashes in Postgres, a confirmation link and a
password reset link signed with `JWT_SECRET`, and a `Mailer` that only logs, because sending real mail needs SES and a
domain. Login with Google (and GitHub) was still missing. Cognito covers sign-up, the password rule, e-mail
confirmation, password reset, sending the mail and Google login out of the box. GitHub isn't a built-in Cognito
provider, and the accounts made so far are only test data.

## Decision

- **Cognito user pool** in `infra/envs/test` holds the accounts: the e-mail address is the username, the pool applies
  the password rule (at least 8 characters with a digit; the app also asks for a letter) and sends the confirmation
  and password reset mails, each with a 6-digit code, in Polish. It sends with Cognito's own e-mail until SES and the
  domain are in place; then the pool is pointed at our SES identity.
- **Login with Google** through the pool's OAuth endpoints: the backend redirects to Cognito's `/oauth2/authorize`
  with `identity_provider=Google`, so the player never sees Cognito's own login page, and exchanges the code (with
  PKCE and a `state` cookie) at `/oauth2/token`. **No GitHub login.** The Google client secret lives in Secrets
  Manager, and `scripts/cognito-google.sh` copies it into the pool's Google provider. That provider stays outside
  Terraform: Cognito returns its secret when read, so managing it in Terraform would put the secret in the state, which
  the plan role can read ([0015](0015-drift-check-with-the-plan-role.md)). Google stays off (`google_login` in
  `infra/envs/test/accounts.tf`) until the provider exists.
- **Our own Polish pages stay.** The backend calls the Cognito API (`SignUp`, `ConfirmSignUp`,
  `ResendConfirmationCode`, `InitiateAuth`, `ForgotPassword`, `ConfirmForgotPassword`, `ChangePassword`,
  `AdminDeleteUser`) through a new trait, `Accounts` (ADR 0005): Cognito under the `aws` feature, and an in-memory
  implementation for local development and tests that logs the codes instead of mailing them. The app client has no
  secret, so nothing about it is secret.
- **Postgres keeps the player**: `users` is keyed by Cognito's `sub` and holds the name, the e-mail and the games.
  Password hashes, the confirmation and reset links and the `Mailer` go away.
- **The session stays ours**: after Cognito accepts a login, the backend sets its own login cookie as before and
  keeps no Cognito tokens. Logins still end on restart while `JWT_SECRET` is unset on test
  ([0018](0018-accounts-on-test.md)).
- **Existing accounts are dropped**, with their games, the `admin` account among them.

## Consequences

- No mail code, password hashing or link signing in the app; Cognito's mail works on test before the domain exists,
  with its daily limit of about 50 mails.
- Local development and the tests still need no AWS, but their accounts live in memory and end on restart.
- A Google player has no password: changing it is hidden for them.
- Every account on test has to be created again; questions stay.
- Adding GitHub later would need an OIDC wrapper in front of it.
