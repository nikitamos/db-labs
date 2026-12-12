use super::{CreateStatusDto, UpdateStatusDto};
use crate::{entities::{Page, PageRequest, status::Status}, extract::WithRejection, features::auth::UserId};
use crate::uow::{HasRepository, SqlxUnitOfWork};
use aide::axum::routing::{delete_with as delete, post_with as post, get_with as get};
use axum::extract::{Json, Path, Query};

type Unit = ();

#[autoendpoint::endpoints(error=crate::HttpError, router=aide::axum::ApiRouter, method=get, tag="status")]
#[async_trait::async_trait]
pub trait StatusService {
    #[endpoint(ok=Json::<Status>,path="/{id}")]
    async fn get_by_id(
        &mut self,
        #[extract(UserId)] actor_id: i32,
        #[extract(Path)] id: i32,
    ) -> crate::Result<Status>;

    #[endpoint(ok=Json::<Page::<Status>>,path="/")]
    async fn get_list(
        &mut self,
        #[extract(UserId)] actor_id: i32,
        #[extract(Query)] pagination: PageRequest,
    ) -> crate::Result<Page<Status>>;

    #[endpoint(ok=Json::<Status>,path="/",method=post)]
    async fn create_status(
        &mut self,
        #[extract(UserId)] actor_id: i32,
        #[extract(WithRejection<Json>)] body: CreateStatusDto,
    ) -> crate::Result<Status>;

    #[endpoint(ok=Json::<Status>,path="/{id}",method=post)]
    async fn update_status(
        &mut self,
        #[extract(UserId)] actor_id: i32,
        #[extract(Path)] id: i32,
        #[extract(WithRejection<Json>)] body: UpdateStatusDto,
    ) -> crate::Result<Status>;

    #[endpoint(ok=Unit,path="/{id}",method=delete)]
    async fn delete_status(
        &mut self,
        #[extract(UserId)] actor_id: i32,
        #[extract(Path)] id: i32,
    ) -> crate::Result<()>;
}

pub struct SqlxStatusService<'a> {
    tx: &'a mut sqlx::Transaction<'static, sqlx::Postgres>,
}

impl<'a> SqlxStatusService<'a> {
    pub fn new(tx: &'a mut sqlx::Transaction<'static, sqlx::Postgres>) -> Self {
        Self { tx }
    }
}

impl HasRepository<StatusServiceRepository> for SqlxUnitOfWork {
    type Repo<'a> = SqlxStatusService<'a>;

    fn repo(&mut self) -> Self::Repo<'_> {
        SqlxStatusService::new(self.transaction())
    }
}

#[async_trait::async_trait]
impl StatusService for SqlxStatusService<'_> {
    async fn get_by_id(&mut self, actor_id: i32, id: i32) -> crate::Result<Status> {
        Ok(sqlx::query_as!(
            Status,
            r#"
            SELECT
                id,
                name     AS "name!",
                color    AS "color!",
                ready    AS "ready!",
                pending  AS "pending!"
            FROM read_status($1, $2)
            "#,
            actor_id,
            id
        )
        .fetch_one(&mut **self.tx)
        .await?)
    }

    async fn get_list(&mut self, actor_id: i32, pagination: PageRequest) -> crate::Result<Page<Status>> {
        let mut items = sqlx::query_as!(
            Status,
            r#"
            SELECT
                id,
                name     AS "name!",
                color    AS "color!",
                ready    AS "ready!",
                pending  AS "pending!"
            FROM read_statuses($1)
            "#,
            actor_id
        )
        .fetch_all(&mut **self.tx)
        .await?;

        items.retain(|status| status.id.unwrap_or_default() > pagination.offset);
        items.truncate(pagination.limit.max(0) as usize);

        if items.is_empty() {
            Ok(Page::empty(pagination.limit))
        } else {
            let last = items.last().and_then(|x| x.id).unwrap_or_default();
            Ok(Page::next(last, items, pagination))
        }
    }

    async fn create_status(&mut self, actor_id: i32, body: CreateStatusDto) -> crate::Result<Status> {
        Ok(sqlx::query_as!(
            Status,
            r#"
            SELECT
                id,
                name     AS "name!",
                color    AS "color!",
                ready    AS "ready!",
                pending  AS "pending!"
            FROM write_status($1, $2, $3, $4, $5)
            "#,
            actor_id,
            body.name,
            body.color,
            body.ready,
            body.pending
        )
        .fetch_one(&mut **self.tx)
        .await?)
    }

    async fn update_status(&mut self, actor_id: i32, id: i32, body: UpdateStatusDto) -> crate::Result<Status> {
        Ok(sqlx::query_as!(
            Status,
            r#"
            SELECT
                id,
                name     AS "name!",
                color    AS "color!",
                ready    AS "ready!",
                pending  AS "pending!"
            FROM modify_status($1, $2, $3, $4, $5, $6)
            "#,
            actor_id,
            body.name,
            body.color,
            body.ready,
            body.pending,
            id
        )
        .fetch_one(&mut **self.tx)
        .await?)
    }

    async fn delete_status(&mut self, actor_id: i32, id: i32) -> crate::Result<()> {
        let affected = sqlx::query_scalar!(
            r#"SELECT delete_status($1, $2) AS "affected!""#,
            actor_id,
            id
        )
        .fetch_one(&mut **self.tx)
        .await?;
        if affected == 0 {
            tracing::warn!("attempt to remove non-existent status");
        }
        Ok(())
    }
}
