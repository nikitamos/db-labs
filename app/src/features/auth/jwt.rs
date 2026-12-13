use std::time::{SystemTime, UNIX_EPOCH};

use aide::OperationInput;
use axum::extract::{FromRef, FromRequestParts, State};
use axum::http::request::Parts;
use axum::http::{self, StatusCode};
use indexmap::IndexMap;
use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, Validation, decode, encode};
use serde::{Deserialize, Serialize};

use crate::HttpError;
pub use super::UserId;

/// Name of the cookie used by the server-rendered front-end.
///
/// The REST API keeps using `Authorization: Bearer <jwt>`; the cookie is an
/// additive transport for browser navigation. The header always takes
/// precedence when both are present.
pub const AUTH_COOKIE: &str = "auth_token";

#[derive(Debug, Deserialize, Serialize)]
pub struct Claims {
    pub user_id: i32,
    pub exp: usize,
    /// Advisory role list for the browser UI. Authorization is still enforced
    /// by the database `authorize_for` calls inside the request transaction.
    ///
    /// `#[serde(default)]` keeps tokens issued before roles existed valid.
    #[serde(default)]
    pub roles: Vec<String>,
}

/// Returns the JWT carried by the `auth_token` cookie, if any.
pub fn cookie_token(parts: &Parts) -> Option<String> {
    let cookies = parts
        .headers
        .get(http::header::COOKIE)?
        .to_str()
        .ok()?;
    cookies.split(';').find_map(|pair| {
        let (name, value) = pair.trim().split_once('=')?;
        (name == AUTH_COOKIE).then(|| value.to_string())
    })
}

/// Extracts the token from the bearer header first, then from the cookie.
pub fn request_token(parts: &Parts) -> Option<String> {
    if let Some(value) = parts
        .headers
        .get(http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
    {
        return value.strip_prefix("Bearer ").map(str::to_string);
    }
    cookie_token(parts)
}

#[derive(Debug, Clone)]
pub struct JwtAuthState {
    decoding_key: DecodingKey,
    validation: Validation,
    encoding_key: EncodingKey,
}

impl JwtAuthState {
    pub fn from_secret(secret: &[u8]) -> Self {
        let validation = Validation::new(Algorithm::HS256);
        Self {
            decoding_key: DecodingKey::from_secret(secret).expect("failed to create JWT key"),
            encoding_key: EncodingKey::from_secret(secret).expect("failed to create JWT key"),
            validation,
        }
    }
    pub fn generate_token(
        &self,
        user_id: i32,
        roles: Vec<String>,
        expires_in_secs: u64,
    ) -> Result<String, jsonwebtoken::errors::Error> {
        let exp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs() as usize
            + expires_in_secs as usize;

        let claims = Claims {
            user_id,
            exp,
            roles,
        };
        encode(&Header::default(), &claims, &self.encoding_key)
    }

    /// Verifies a token and returns its claims. Used by the browser UI to read
    /// the advisory `roles` claim.
    pub fn decode_claims(&self, token: &str) -> crate::Result<Claims> {
        let token_data = decode::<Claims>(token, &self.decoding_key, &self.validation)
            .map_err(|error| {
                tracing::warn!(message="invalid JWT token passed", verification = ?error);
                crate::Error::InvalidAuthToken
            })?;
        Ok(token_data.claims)
    }
}

fn verify_token(token: &str, jwt_state: &JwtAuthState) -> crate::Result<i32> {
    Ok(jwt_state.decode_claims(token)?.user_id)
}

impl<S> FromRequestParts<S> for UserId
where
    S: Send + Sync,
    JwtAuthState: FromRef<S>,
{
    type Rejection = HttpError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let State(jwt_state) = State::<JwtAuthState>::from_request_parts(parts, state)
            .await
            .map_err(|_| HttpError::new(StatusCode::UNAUTHORIZED, "missing auth token"))?;

        // (a) Authorization header wins, (b) then the browser cookie.
        let token = request_token(parts).ok_or(HttpError::new(
            StatusCode::UNAUTHORIZED,
            "Missing auth token",
        ))?;

        let user_id = verify_token(&token, &jwt_state)?;
        Ok(UserId(user_id))
    }
}

impl OperationInput for UserId {
    fn inferred_early_responses(
        _ctx: &mut aide::generate::GenContext,
        operation: &mut aide::openapi::Operation,
    ) -> Vec<(Option<u16>, aide::openapi::Response)> {
        let entry = ("bearerAuth".to_string(), Vec::new());
        operation.security.push(std::iter::once(entry).collect());
        vec![]
    }
}
