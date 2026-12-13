use aide::axum::routing::post_with as post;
use autoendpoint::endpoints;
use axum::extract::{Json, Path};

use crate::{
    entities::{session::Session, user::User}, extract::WithRejection, features::{
        auth::{ChangePasswordDto, SessionDto, SigninDto, SignupDto, jwt::JwtAuthState}, user::service::{SqlxUserService, UserService},
    }, uow::{HasRepository, SqlxUnitOfWork}, with,
};

type Unit = ();

#[endpoints(error=crate::HttpError, router=aide::axum::ApiRouter, method=get, tag="auth")]
#[async_trait::async_trait]
pub trait AuthService {
    #[endpoint(ok=Json::<User>, path="/signup", method=post)]
    async fn signup(&mut self, #[extract(WithRejection<Json>)] dto: SignupDto) -> crate::Result<User>;

    /// Signup followed by a session. Used by the browser signup flow so a
    /// freshly created account immediately carries its roles in the JWT.
    async fn signup_session(&mut self, dto: SignupDto) -> crate::Result<SessionDto>;

    #[endpoint(ok=Json::<SessionDto>, path="/login", method=post)]
    async fn login(&mut self, #[extract(WithRejection<Json>)] dto: SigninDto) -> crate::Result<SessionDto>;

    #[endpoint(ok=Unit,method=post)]
    async fn change_password(
        &mut self,
        #[extract(Path)] id: i32,
        #[extract(WithRejection<Json>)] dto: ChangePasswordDto,
    ) -> crate::Result<()>;

    async fn logout(&mut self, session_id: i32) -> crate::Result<()>;
}

pub struct SqlxAuthService<'a> {
    tx: &'a mut sqlx::Transaction<'static, sqlx::Postgres>,
    jwt_state: JwtAuthState,
    cost: u32,
}

impl<'a> SqlxAuthService<'a> {
    pub fn new(tx: &'a mut sqlx::Transaction<'static, sqlx::Postgres>, jwt_state: JwtAuthState) -> Self {
        Self {
            tx,
            cost: if cfg!(debug_assertions) { 4 } else { 12 },
            jwt_state,
        }
    }

    /// Advisory role names for the JWT `roles` claim. The actual permission
    /// check still happens through `authorize_for` in each DB procedure.
    async fn fetch_roles(&mut self, user_id: i32) -> crate::Result<Vec<String>> {
        let roles = sqlx::query_scalar::<_, String>(
            "SELECT DISTINCT role_name::text FROM read_user_roles($1, $2) ORDER BY 1",
        )
        .bind(crate::ACTOR_ID)
        .bind(user_id)
        .fetch_all(&mut **self.tx)
        .await?;
        Ok(roles)
    }
}

impl HasRepository<AuthServiceRepository> for SqlxUnitOfWork {
    type Repo<'a> = SqlxAuthService<'a>;

    fn repo(&mut self) -> Self::Repo<'_> {
        let jwt_state = self.jwt_state().clone();
        SqlxAuthService::new(self.transaction(), jwt_state)
    }
}

#[async_trait::async_trait]
impl AuthService for SqlxAuthService<'_> {
    async fn signup(&mut self, dto: SignupDto) -> crate::Result<User> {
        let password_hash = bcrypt::hash(&dto.password, self.cost)?;
        let user = sqlx::query_as!(
            User,
            r#"
            SELECT
                id,
                username         AS "username!",
                password_hash,
                email            AS "email!",
                first_name       AS "first_name!",
                second_name      AS "second_name!",
                bio
            FROM write_user($1, $2, $3, $4, $5, $6, $7)
            "#,
            crate::ACTOR_ID,
            dto.username,
            password_hash,
            dto.email,
            dto.first_name,
            dto.second_name,
            dto.bio
        )
        .fetch_one(&mut **self.tx)
        .await?;
        sqlx::query!(
            "SELECT write_user_role($1, $2, $3)",
            crate::ACTOR_ID,
            user.id,
            "admin"
        )
        .execute(&mut **self.tx)
        .await?;

        Ok(with!(user: password_hash = None))
    }

    async fn signup_session(&mut self, dto: SignupDto) -> crate::Result<SessionDto> {
        let identity = dto.username.clone();
        let password = dto.password.clone();
        self.signup(dto).await?;
        self.login(SigninDto {
            identity,
            password,
        })
        .await
    }

    async fn login(&mut self, dto: SigninDto) -> crate::Result<SessionDto> {
        let user = SqlxUserService::new(&mut *self.tx)
            .get_by_username_or_email(crate::ACTOR_ID, dto.identity)
            .await?;
        user.check_password(dto.password)?;
        let user_id = user.id.unwrap();
        let roles = self.fetch_roles(user_id).await?;
        let token = self.jwt_state.generate_token(user_id, roles, 6000)?;
        let session = sqlx::query_as!(
            Session,
            r#"
            WITH inserted AS (
                INSERT INTO sessions (user_id, auth_token)
                VALUES ($1, $2)
                RETURNING sessions.user_id, sessions.auth_token, sessions.id
            )
            SELECT
                inserted.user_id AS "user",
                inserted.auth_token,
                inserted.id
            FROM inserted
            "#,
            user.id,
            token
        )
        .fetch_one(&mut **self.tx)
        .await?;
        Ok(SessionDto {
            access_token: session.auth_token,
        })
    }

    async fn logout(&mut self, session_id: i32) -> crate::Result<()> {
        let affected = sqlx::query_scalar!(
            r#"SELECT modify_session($1, $2) AS "affected!""#,
            crate::ACTOR_ID,
            session_id
        )
        .fetch_one(&mut **self.tx)
        .await?;
        if affected == 0 {
            tracing::warn!("attempt to remove non-existent session");
        }
        Ok(())
    }

    async fn change_password(&mut self, id: i32, dto: ChangePasswordDto) -> crate::Result<()> {
        let user = SqlxUserService::new(&mut *self.tx)
            .get_by_id(crate::ACTOR_ID, id)
            .await?;
        user.check_password(dto.old_password)?;
        let hash = bcrypt::hash(dto.new_password, 12)?;
        let affected = sqlx::query_scalar!(
            r#"SELECT modify_user_password($1, $2, $3) AS "affected!""#,
            crate::ACTOR_ID,
            hash,
            user.id
        )
        .fetch_one(&mut **self.tx)
        .await?;
        if affected == 0 {
            tracing::warn!("attempt to update password for non-existent user");
        }
        Ok(())
    }
}
