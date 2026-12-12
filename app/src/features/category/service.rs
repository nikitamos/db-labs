use super::{CreateCategoryDto, UpdateCategoryDto};
use crate::{entities::{Page, PageRequest, category::Category}, extract::WithRejection, features::auth::UserId};
use crate::uow::{HasRepository, SqlxUnitOfWork};
use axum::extract::{Json, Path, Query};
use aide::axum::routing::{get_with as get,post_with as post, delete_with as delete};

type Unit = ();

#[autoendpoint::endpoints(error=crate::HttpError, router=aide::axum::ApiRouter, method=get, tag="category")]
#[async_trait::async_trait]
pub trait CategoryService {
    #[endpoint(ok=Json::<Category>,path="/{id}")]
    async fn get_by_id(
        &mut self,
        #[extract(UserId)] actor_id: i32,
        #[extract(Path)] id: i32,
    ) -> crate::Result<Category>;

    #[endpoint(ok=Json::<Page::<Category>>, path="/")]
    async fn get_list(
        &mut self,
        #[extract(UserId)] actor_id: i32,
        #[extract(Query)] pagination: PageRequest,
    ) -> crate::Result<Page<Category>>;

    #[endpoint(ok=Json::<Category>,method=post,path="/")]
    async fn create_category(
        &mut self,
        #[extract(UserId)] actor_id: i32,
        #[extract(WithRejection<Json>)] body: CreateCategoryDto,
    ) -> crate::Result<Category>;

    #[endpoint(ok=Json::<Category>,method=post,path="/{id}")]
    async fn update_category(
        &mut self,
        #[extract(UserId)] actor_id: i32,
        #[extract(Path)] id: i32,
        #[extract(WithRejection<Json>)] body: UpdateCategoryDto,
    ) -> crate::Result<Category>;

    #[endpoint(ok=Unit,method=delete,path="/{id}")]
    async fn delete_category(
        &mut self,
        #[extract(UserId)] actor_id: i32,
        #[extract(Path)] id: i32,
    ) -> crate::Result<()>;
}

pub struct SqlxCategoryService<'a> {
    tx: &'a mut sqlx::Transaction<'static, sqlx::Postgres>,
}

impl<'a> SqlxCategoryService<'a> {
    pub fn new(tx: &'a mut sqlx::Transaction<'static, sqlx::Postgres>) -> Self {
        Self { tx }
    }
}

impl HasRepository<CategoryServiceRepository> for SqlxUnitOfWork {
    type Repo<'a> = SqlxCategoryService<'a>;

    fn repo(&mut self) -> Self::Repo<'_> {
        SqlxCategoryService::new(self.transaction())
    }
}

#[async_trait::async_trait]
impl CategoryService for SqlxCategoryService<'_> {
    async fn get_by_id(&mut self, actor_id: i32, id: i32) -> crate::Result<Category> {
        Ok(sqlx::query_as!(
            Category,
            r#"
            SELECT
                id,
                name         AS "name!",
                badge_color  AS "badge_color!",
                urgency      AS "urgency!"
            FROM read_category($1, $2)
            "#,
            actor_id,
            id
        )
        .fetch_one(&mut **self.tx)
        .await?)
    }

    async fn get_list(&mut self, actor_id: i32, pagination: PageRequest) -> crate::Result<Page<Category>> {
        let mut items = sqlx::query_as!(
            Category,
            r#"
            SELECT
                id,
                name         AS "name!",
                badge_color  AS "badge_color!",
                urgency      AS "urgency!"
            FROM read_categories($1)
            "#,
            actor_id
        )
        .fetch_all(&mut **self.tx)
        .await?;

        items.retain(|category| category.id.unwrap_or_default() > pagination.offset);
        items.truncate(pagination.limit.max(0) as usize);

        if items.is_empty() {
            Ok(Page::empty(pagination.limit))
        } else {
            let last = items.last().and_then(|x| x.id).unwrap_or_default();
            Ok(Page::next(last, items, pagination))
        }
    }

    async fn create_category(&mut self, actor_id: i32, body: CreateCategoryDto) -> crate::Result<Category> {
        // todo!()
        Ok(sqlx::query_as!(
            Category,
            r#"
            SELECT
                id,
                name         AS "name!",
                badge_color  AS "badge_color!",
                urgency      AS "urgency!"
            FROM write_category($1, $2, $3, $4)
            "#,
            actor_id,
            body.name,
            body.badge_color,
            body.urgency
        )
        .fetch_one(&mut **self.tx)
        .await?)
    }

    async fn update_category(
        &mut self,
        actor_id: i32,
        id: i32,
        body: UpdateCategoryDto,
    ) -> crate::Result<Category> {
        Ok(sqlx::query_as!(
            Category,
            r#"
            SELECT
                id,
                name         AS "name!",
                badge_color  AS "badge_color!",
                urgency      AS "urgency!"
            FROM modify_category($1, $2, $3, $4, $5)
            "#,
            actor_id,
            body.name,
            body.badge_color,
            body.urgency,
            id
        )
        .fetch_one(&mut **self.tx)
        .await?)
    }

    async fn delete_category(&mut self, actor_id: i32, id: i32) -> crate::Result<()> {
        let affected = sqlx::query_scalar!(
            r#"SELECT delete_category($1, $2) AS "affected!""#,
            actor_id,
            id
        )
        .fetch_one(&mut **self.tx)
        .await?;
        if affected == 0 {
            tracing::warn!("attempt to remove non-existent category");
        }
        Ok(())
    }
}