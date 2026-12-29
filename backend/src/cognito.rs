//! The `Accounts` on AWS: a Cognito user pool (ADR 0035) whose app client has no secret. The e-mail is the username;
//! an account is named by Cognito's own username (the `sub` for e-mail accounts). Credentials and region come from the
//! environment (the ECS task role, which may only call `AdminDeleteUser`; the other calls need no permission).

use anyhow::Context;
use aws_sdk_cognitoidentityprovider::{
    operation::{
        admin_delete_user::AdminDeleteUserError, change_password::ChangePasswordError,
        confirm_forgot_password::ConfirmForgotPasswordError, confirm_sign_up::ConfirmSignUpError,
        initiate_auth::InitiateAuthError, sign_up::SignUpError,
    },
    types::{AttributeType, AuthFlowType},
    Client,
};

use crate::{
    config::Cognito,
    services::{AccountResult, Accounts, BoxFuture, Refusal},
};

pub struct CognitoAccounts {
    client: Client,
    pool: String,
    app_client: String,
}

impl CognitoAccounts {
    pub async fn from_env(cognito: Cognito) -> Self {
        let client = Client::new(&aws_config::load_from_env().await);
        Self { client, pool: cognito.user_pool_id, app_client: cognito.client_id }
    }

    /// An access token for the account, if the password is right and the address confirmed.
    async fn access_token(&self, email: &str, password: &str) -> AccountResult<String> {
        let out = self
            .client
            .initiate_auth()
            .client_id(&self.app_client)
            .auth_flow(AuthFlowType::UserPasswordAuth)
            .auth_parameters("USERNAME", email)
            .auth_parameters("PASSWORD", password)
            .send()
            .await;
        let out = match out.map_err(|e| e.into_service_error()) {
            Ok(out) => out,
            Err(InitiateAuthError::NotAuthorizedException(_) | InitiateAuthError::UserNotFoundException(_)) => {
                return Ok(Err(Refusal::WrongCredentials))
            }
            Err(InitiateAuthError::UserNotConfirmedException(_)) => return Ok(Err(Refusal::NotConfirmed)),
            Err(e) => return Err(e).context("Cognito login failed"),
        };
        // a challenge (a new password required, MFA) is never set up in this pool
        let token = out.authentication_result.and_then(|r| r.access_token);
        let token = token.context("Cognito login came back with a challenge")?;
        Ok(Ok(token))
    }
}

impl Accounts for CognitoAccounts {
    fn sign_up<'a>(&'a self, email: &'a str, password: &'a str) -> BoxFuture<'a, AccountResult<String>> {
        Box::pin(async move {
            let attribute = AttributeType::builder().name("email").value(email).build().context("e-mail attribute")?;
            let out = self
                .client
                .sign_up()
                .client_id(&self.app_client)
                .username(email)
                .password(password)
                .user_attributes(attribute)
                .send()
                .await;
            match out.map_err(|e| e.into_service_error()) {
                Ok(out) => Ok(Ok(out.user_sub)),
                Err(SignUpError::UsernameExistsException(_)) => Ok(Err(Refusal::EmailTaken)),
                Err(SignUpError::InvalidPasswordException(_)) => Ok(Err(Refusal::WeakPassword)),
                Err(e) => Err(e).context("Cognito sign-up failed"),
            }
        })
    }

    fn confirm<'a>(&'a self, email: &'a str, code: &'a str) -> BoxFuture<'a, AccountResult<()>> {
        Box::pin(async move {
            let request = self.client.confirm_sign_up().client_id(&self.app_client).username(email);
            let out = request.confirmation_code(code).send().await;
            match out.map_err(|e| e.into_service_error()) {
                // an account that already is confirmed answers NotAuthorized; the login that follows checks the password
                Ok(_) | Err(ConfirmSignUpError::NotAuthorizedException(_)) => Ok(Ok(())),
                Err(
                    ConfirmSignUpError::CodeMismatchException(_)
                    | ConfirmSignUpError::ExpiredCodeException(_)
                    | ConfirmSignUpError::UserNotFoundException(_),
                ) => Ok(Err(Refusal::InvalidCode)),
                Err(e) => Err(e).context("Cognito confirmation failed"),
            }
        })
    }

    fn resend_code<'a>(&'a self, email: &'a str) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move {
            // unknown or confirmed accounts and Cognito's own rate limit are refused, and none of that is the player's
            // business; the caller answers the same either way
            let request = self.client.resend_confirmation_code().client_id(&self.app_client).username(email);
            if let Err(e) = request.send().await {
                tracing::warn!("Cognito sent no confirmation code: {:#}", anyhow::Error::from(e.into_service_error()));
            }
            Ok(())
        })
    }

    fn log_in<'a>(&'a self, email: &'a str, password: &'a str) -> BoxFuture<'a, AccountResult<String>> {
        Box::pin(async move {
            let token = match self.access_token(email, password).await? {
                Ok(token) => token,
                Err(refusal) => return Ok(Err(refusal)),
            };
            let user = self.client.get_user().access_token(token).send().await.context("Cognito user lookup failed")?;
            Ok(Ok(user.username))
        })
    }

    fn forgot_password<'a>(&'a self, email: &'a str) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move {
            // as in `resend_code`
            if let Err(e) = self.client.forgot_password().client_id(&self.app_client).username(email).send().await {
                tracing::warn!("Cognito sent no reset code: {:#}", anyhow::Error::from(e.into_service_error()));
            }
            Ok(())
        })
    }

    fn reset_password<'a>(
        &'a self,
        email: &'a str,
        code: &'a str,
        password: &'a str,
    ) -> BoxFuture<'a, AccountResult<()>> {
        Box::pin(async move {
            let out = self
                .client
                .confirm_forgot_password()
                .client_id(&self.app_client)
                .username(email)
                .confirmation_code(code)
                .password(password)
                .send()
                .await;
            match out.map_err(|e| e.into_service_error()) {
                Ok(_) => Ok(Ok(())),
                Err(ConfirmForgotPasswordError::InvalidPasswordException(_)) => Ok(Err(Refusal::WeakPassword)),
                Err(
                    ConfirmForgotPasswordError::CodeMismatchException(_)
                    | ConfirmForgotPasswordError::ExpiredCodeException(_)
                    | ConfirmForgotPasswordError::UserNotFoundException(_),
                ) => Ok(Err(Refusal::InvalidCode)),
                Err(e) => Err(e).context("Cognito password reset failed"),
            }
        })
    }

    fn change_password<'a>(&'a self, email: &'a str, current: &'a str, new: &'a str) -> BoxFuture<'a, AccountResult<()>> {
        Box::pin(async move {
            let token = match self.access_token(email, current).await? {
                Ok(token) => token,
                Err(refusal) => return Ok(Err(refusal)),
            };
            let request = self.client.change_password().access_token(token).previous_password(current);
            let out = request.proposed_password(new).send().await;
            match out.map_err(|e| e.into_service_error()) {
                Ok(_) => Ok(Ok(())),
                Err(ChangePasswordError::InvalidPasswordException(_)) => Ok(Err(Refusal::WeakPassword)),
                Err(e) => Err(e).context("Cognito password change failed"),
            }
        })
    }

    fn delete<'a>(&'a self, account: &'a str) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move {
            let out = self.client.admin_delete_user().user_pool_id(&self.pool).username(account).send().await;
            match out.map_err(|e| e.into_service_error()) {
                Ok(_) | Err(AdminDeleteUserError::UserNotFoundException(_)) => Ok(()),
                Err(e) => Err(e).context("Cognito account deletion failed"),
            }
        })
    }
}
