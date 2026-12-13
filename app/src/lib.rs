use opentelemetry_sdk::metrics::data;
use parking_lot::Mutex;
#[cfg(debug_assertions)]
use std::path::Path;
use std::{fmt::Display, str::FromStr, sync::Arc};

use axum::{
    Json,
    body::Body,
    extract::{FromRef, FromRequest, FromRequestParts, rejection::JsonRejection},
    http::StatusCode,
    response::IntoResponse,
};
use serde::Serialize;
use sqlx::{
    Pool, Postgres,
    migrate::{MigrateError, Migrator},
    postgres::{PgConnectOptions, PgDatabaseError, PgPoolOptions, PgQueryResult},
};
use tracing::{error, warn};

use crate::{
    config::AppConfig,
    features::{auth::jwt::JwtAuthState, maintenance::HealthStatus},
};

/// Temporary actor id until JWT extraction supplies the authenticated user.
pub const ACTOR_ID: i32 = 0;

pub mod config;
pub mod entities;
pub mod features {
    pub mod auth;
    pub mod category;
    pub mod discussion;
    pub mod maintenance;
    pub mod project;
    pub mod reports;
    pub mod status;
    pub mod task;
    pub mod user;
}

#[derive(Clone, FromRef)]
pub struct AppState {
    pub db: Pool<Postgres>,
    pub health: Arc<Mutex<HealthStatus>>,
    pub auth_state: JwtAuthState,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("sql query failed: {0}")]
    Sqlx(#[from] sqlx::Error),
    #[error("bcrypt operation failed: {0}")]
    Bcrypt(#[from] bcrypt::BcryptError),
    #[error("passwords do not match")]
    WrongPassword,
    #[error("requested item does not exist")]
    NotFound,
    #[error("authentication error: {0}")]
    JwtError(#[from] jsonwebtoken::errors::Error),
    #[error("Invalid auth token provided")]
    InvalidAuthToken,
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

impl AppState {
    pub async fn from_config(cfg: AppConfig) -> Self {
        let pool = PgPoolOptions::new()
            .max_connections(24)
            .before_acquire(|_, m| {
                Box::pin(async move {
                    tracing::debug!(age_ms = m.age.as_millis(), "acquire connection");
                    Ok(true)
                })
            })
            .connect_with(
                PgConnectOptions::from_str(&cfg.app_db_uri)
                    .unwrap()
                    .statement_cache_capacity(0),
            )
            .await
            .unwrap();
        let secret: &[u8];
        if let Some(ref s) = cfg.jwt_secret {
            secret = s.as_bytes();
        } else {
            tracing::warn!("JWT_SECRET is not set by the environment.");
            secret = "A1B3Y6R3V8A4L8G_a;l_".as_bytes();
        }
        let auth_state = JwtAuthState::from_secret(secret);
        Self {
            health: Arc::new(Default::default()),
            db: pool,
            auth_state,
        }
    }

    pub async fn migrate_db(&self) -> Result<(), MigrateError> {
        tracing::info!("Applying migrations");
        #[cfg(not(debug_assertions))]
        let mut migrator = sqlx::migrate!("./sql/migrations");
        #[cfg(debug_assertions)]
        let mut migrator = Migrator::new(Path::new("./sql/migrations")).await?;
        migrator
            .set_locking(false)
            .run(&self.db)
            .await
            .map_err(|e| {
                error!("Failed to apply migrations: {e}");
                *self.health.lock() = HealthStatus::DbSetupFailed(format!("{e}"));
                e
            })
            .inspect(|_| tracing::info!("Migration applied"))
    }
    pub async fn drop_db_content(&self) -> Result<PgQueryResult, sqlx::Error> {
        sqlx::raw_sql(
            r#"DROP SCHEMA public CASCADE;
           CREATE SCHEMA public;
        "#,
        )
        .execute(&self.db)
        .await
        .map_err(|e| {
            *self.health.lock() = HealthStatus::DbSetupFailed(format!("{e}"));
            e
        })
        .inspect(|_| tracing::debug!("DB dropped"))
    }
    pub async fn reset_db(&self) -> sqlx::Result<()> {
        self.drop_db_content().await?;
        self.migrate_db().await?;
        *self.health.lock() = HealthStatus::Healthy;
        Ok(())
    }
    pub async fn truncate_db(&self) -> sqlx::Result<()> {
        sqlx::raw_sql(r#"
            DO $$ 
            DECLARE 
                r RECORD;
            BEGIN
                FOR r IN (
                    SELECT tablename 
                    FROM pg_tables 
                    WHERE schemaname = 'public' 
                    AND tablename != '_sqlx_migrations'
                ) LOOP
                    EXECUTE 'TRUNCATE TABLE public.' || quote_ident(r.tablename) || ' RESTART IDENTITY CASCADE;';
                END LOOP;
            END $$;
            "#
        ).execute(&self.db).await.map(|_| ())
    }
}

#[derive(Serialize, Debug, schemars::JsonSchema)]
pub struct HttpError {
    #[serde(serialize_with = "serialize_status")]
    #[schemars(with = "u16")]
    pub code: StatusCode,
    pub details: String,
}

impl HttpError {
    pub fn new(code: StatusCode, details: impl ToString) -> Self {
        Self {
            code,
            details: details.to_string(),
        }
    }
}

impl IntoResponse for HttpError {
    fn into_response(self) -> axum::response::Response {
        (self.code, Json(self)).into_response()
    }
}

impl aide::OperationOutput for HttpError {
    type Inner = Self;

    fn operation_response(
        ctx: &mut aide::generate::GenContext,
        operation: &mut aide::openapi::Operation,
    ) -> Option<aide::openapi::Response> {
        let mut response =
            <Json<Self> as aide::OperationOutput>::operation_response(ctx, operation)?;
        response.description = "Error response".to_string();
        Some(response)
    }

    fn inferred_responses(
        ctx: &mut aide::generate::GenContext,
        operation: &mut aide::openapi::Operation,
    ) -> Vec<(Option<u16>, aide::openapi::Response)> {
        Self::operation_response(ctx, operation)
            .map(|response| vec![(None, response)])
            .unwrap_or_default()
    }
}

impl From<Error> for HttpError {
    fn from(value: Error) -> Self {
        match value {
            Error::Sqlx(e) => Self::from_sqlx_error(e),
            Error::NotFound => Self::new(StatusCode::NOT_FOUND, "requested item does not exist"),
            Error::WrongPassword => Self::new(StatusCode::UNAUTHORIZED, "wrong password"),
            Error::Bcrypt(e) => Self::from_bcrypt(e),
            Error::InvalidAuthToken => Self::new(StatusCode::UNAUTHORIZED, "invalid auth token"),
            Error::JwtError(e) => Self::from_jwt(e),
        }
    }
}

impl From<sqlx::Error> for HttpError {
    fn from(value: sqlx::Error) -> Self {
        Self::from_sqlx_error(value)
    }
}

impl HttpError {
    pub fn from_sqlx_error(e: sqlx::Error) -> Self {
        tracing::error!(db_error = %e, "db error occurred while processing");
        match e {
            sqlx::Error::Database(database_error) => Self::new(
                StatusCode::BAD_REQUEST,
                format!(
                    "data consistency error in `{}`: {}",
                    database_error.table().unwrap_or("unknown"),
                    database_error.message()
                ),
            ),
            sqlx::Error::RowNotFound => Self::new(
                StatusCode::NOT_FOUND,
                "at least one of entities implied by the request doesn't exist",
            ),
            sqlx::Error::PoolTimedOut => {
                Self::new(StatusCode::SERVICE_UNAVAILABLE, "database is too busy")
            }
            _ => Self::new(StatusCode::INTERNAL_SERVER_ERROR, "database error"),
        }
    }
    pub fn from_bcrypt(e: bcrypt::BcryptError) -> Self {
        tracing::error!(bcrypt_error=%e);
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, "password issues")
    }
    pub fn from_jwt(e: jsonwebtoken::errors::Error) -> Self {
        match e.into_kind() {
            jsonwebtoken::errors::ErrorKind::ExpiredSignature => {
                Self::new(StatusCode::UNAUTHORIZED, "token expired")
            }
            _ => Self::new(StatusCode::UNAUTHORIZED, "invalid auth token"),
        }
    }
}

fn serialize_status<S>(status: &StatusCode, serializer: S) -> Result<S::Ok, S::Error>
where
    S: serde::Serializer,
{
    serializer.serialize_u16(status.as_u16())
}

pub struct WithCode<const CODE: u16, R: IntoResponse>(pub R);

impl<const CODE: u16, R: IntoResponse> IntoResponse for WithCode<CODE, R> {
    fn into_response(self) -> axum::response::Response {
        (StatusCode::from_u16(CODE).unwrap(), self.0).into_response()
    }
}
impl<const CODE: u16, R: IntoResponse> From<R> for WithCode<CODE, R> {
    fn from(value: R) -> Self {
        Self(value)
    }
}

pub trait ResultExtensions<E> {
    fn report_noop_delete(self, context: impl Display) -> Result<(), E>;
}

impl<E> ResultExtensions<E> for Result<PgQueryResult, E> {
    fn report_noop_delete(self, context: impl Display) -> Result<(), E> {
        self.map(|qr| {
            if qr.rows_affected() == 0 {
                warn!(%context, "attempt to remove non-existent item");
            }
        })
    }
}

#[macro_export]
macro_rules! with {
  ($x:ident: $($($fields:ident).* = $val: expr), *) => {
      {
        let mut y = $x;
        $(y$(.$fields)* = $val;)*
        y
      }
  };
  ($x:expr => $($($fields:ident).* = $val: expr), *) => {
      {
        let mut y = $x;
        // TODO: Reuse arm #0
        $(y$(.$fields)* = $val;)*
        y
      }
  };
}

pub mod extract;

pub mod uow {
    use axum::extract::{FromRef, FromRequestParts};
    use axum::http::request::Parts;
    use sqlx::{PgPool, Postgres, Transaction};

    use crate::features::auth::{UserId, jwt::JwtAuthState};
    use crate::{HttpError, Result};

    #[allow(async_fn_in_trait)]
    pub trait UnitOfWork {
        async fn abort(self) -> Result<()>;
        async fn commit(self) -> Result<()>;
    }

    /// A unit of work that can lend out a repository for the duration of the
    /// request transaction.
    ///
    /// `Marker` selects the repository family; the concrete repository borrows
    /// the transaction for `'a` (a lending repository).
    pub trait HasRepository<Marker>: UnitOfWork {
        type Repo<'a>: Send
        where
            Self: 'a;

        fn repo(&mut self) -> Self::Repo<'_>;
    }

    pub struct SqlxUnitOfWork {
        tx: Transaction<'static, Postgres>,
        jwt_state: JwtAuthState,
    }

    impl SqlxUnitOfWork {
        /// Starts a transaction and installs the per-transaction actor table.
        pub async fn begin(
            pool: &PgPool,
            actor_id: i32,
            jwt_state: JwtAuthState,
        ) -> Result<Self> {
            let mut tx = pool.begin().await?;
            init_request(&mut tx, actor_id).await?;
            Ok(Self { tx, jwt_state })
        }

        pub fn jwt_state(&self) -> &JwtAuthState {
            &self.jwt_state
        }

        /// Direct access to the request transaction (used by ad-hoc reports).
        pub fn transaction(&mut self) -> &mut Transaction<'static, Postgres> {
            &mut self.tx
        }
    }

    impl UnitOfWork for SqlxUnitOfWork {
        async fn abort(self) -> Result<()> {
            self.tx.rollback().await?;
            Ok(())
        }

        async fn commit(self) -> Result<()> {
            self.tx.commit().await?;
            Ok(())
        }
    }

    // The unit of work is a plain extractor (it inspects the request for the
    // token and starts a transaction), so it contributes nothing to the
    // generated OpenAPI description.
    impl aide::OperationInput for SqlxUnitOfWork {}

    /// Creates the transaction-local table that DB functions can consult for
    /// the authenticated user. It is dropped when the transaction commits.
    async fn init_request(tx: &mut Transaction<'static, Postgres>, actor_id: i32) -> Result<()> {
        sqlx::query(
            "CREATE TEMP TABLE IF NOT EXISTS request_actor (\
                 user_id integer NOT NULL\
             ) ON COMMIT DROP",
        )
        .execute(&mut **tx)
        .await?;
        sqlx::query("TRUNCATE request_actor")
            .execute(&mut **tx)
            .await?;
        sqlx::query("INSERT INTO request_actor (user_id) VALUES ($1)")
            .bind(actor_id)
            .execute(&mut **tx)
            .await?;
        Ok(())
    }

    impl<S> FromRequestParts<S> for SqlxUnitOfWork
    where
        S: Send + Sync,
        PgPool: FromRef<S>,
        JwtAuthState: FromRef<S>,
    {
        type Rejection = HttpError;

        async fn from_request_parts(
            parts: &mut Parts,
            state: &S,
        ) -> std::result::Result<Self, Self::Rejection> {
            // Auth routes have no `UserId` extractor; they run as the bootstrap
            // actor. Every other route still enforces the token through its own
            // `UserId` argument.
            let actor_id = UserId::<i32>::from_request_parts(parts, state)
                .await
                .map(|UserId(id)| id)
                .unwrap_or(crate::ACTOR_ID);
            let pool = PgPool::from_ref(state);
            let jwt_state = JwtAuthState::from_ref(state);
            Self::begin(&pool, actor_id, jwt_state)
                .await
                .map_err(Into::into)
        }
    }
}

pub async fn api_not_found() -> HttpError {
    Error::NotFound.into()
}

pub mod db;
pub mod web;
