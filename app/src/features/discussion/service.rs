use super::{CreateDiscussionDto, UpdateDiscussionDto};
use crate::{
    entities::{Page, PageRequest, discussion::DiscussionPost, user::User, Relation},
    extract::WithRejection,
    features::auth::UserId,
    uow::{HasRepository, SqlxUnitOfWork},
};
use aide::axum::routing::{delete_with as delete, get_with as get, post_with as post};
use axum::extract::{Json, Path, Query};

type Unit = ();

#[autoendpoint::endpoints(error=crate::HttpError, router=aide::axum::ApiRouter, method=get, tag="discussion")]
#[async_trait::async_trait]
pub trait DiscussionService {
    #[endpoint(ok=Json::<DiscussionPost>,path="/{id}")]
    async fn get_by_id(
        &mut self,
        #[extract(UserId)] actor_id: i32,
        #[extract(Path)] id: i32,
    ) -> crate::Result<DiscussionPost>;

    #[endpoint(ok=Json::<DiscussionPost>,path="/",method=post)]
    async fn create_post(
        &mut self,
        #[extract(UserId)] actor_id: i32,
        #[extract(WithRejection<Json>)] body: CreateDiscussionDto,
    ) -> crate::Result<DiscussionPost>;

    #[endpoint(ok=Json::<DiscussionPost>,path="/{id}",method=post)]
    async fn update_post(
        &mut self,
        #[extract(UserId)] actor_id: i32,
        #[extract(Path)] id: i32,
        #[extract(WithRejection<Json>)] body: UpdateDiscussionDto,
    ) -> crate::Result<DiscussionPost>;

    #[endpoint(ok=Unit,path="/{id}",method=delete)]
    async fn delete_post(
        &mut self,
        #[extract(UserId)] actor_id: i32,
        #[extract(Path)] id: i32,
    ) -> crate::Result<()>;

    #[endpoint(ok=Json::<Page::<DiscussionPost>>,path="/by_task/{task_id}")]
    async fn fetch_by_task(
        &mut self,
        #[extract(UserId)] actor_id: i32,
        #[extract(Path)] task_id: i32,
        #[extract(Query)] page: PageRequest,
    ) -> crate::Result<Page<DiscussionPost>>;

    #[endpoint(ok=Json::<Page::<DiscussionPost>>,path="/by_parent/{parent_id}")]
    async fn fetch_by_parent(
        &mut self,
        #[extract(UserId)] actor_id: i32,
        #[extract(Path)] parent_id: i32,
        #[extract(Query)] page: PageRequest,
    ) -> crate::Result<Page<DiscussionPost>>;

    /// Flat discussion feed for the browser screens. `read_discussion_post`
    /// authorizes every row, so visibility matches the REST API.
    async fn get_list(
        &mut self,
        actor_id: i32,
        limit: i64,
        offset: i32,
    ) -> crate::Result<Vec<DiscussionEntry>>;

    /// Replies to one discussion post.
    async fn get_replies(&mut self, actor_id: i32, parent_id: i32) -> crate::Result<Vec<DiscussionEntry>>;
}

/// A display-oriented discussion row used by the SSR screens.
#[derive(Debug, Clone)]
pub struct DiscussionEntry {
    pub id: i32,
    pub task_id: Option<i32>,
    pub task_name: Option<String>,
    pub author_id: Option<i32>,
    pub author_name: Option<String>,
    pub title: String,
    pub body: String,
    pub parent_id: Option<i32>,
    pub created_at: Option<chrono::NaiveDateTime>,
}

pub struct SqlxDiscussionService<'a> {
    tx: &'a mut sqlx::Transaction<'static, sqlx::Postgres>,
}

impl<'a> SqlxDiscussionService<'a> {
    pub fn new(tx: &'a mut sqlx::Transaction<'static, sqlx::Postgres>) -> Self {
        Self { tx }
    }
}

impl HasRepository<DiscussionServiceRepository> for SqlxUnitOfWork {
    type Repo<'a> = SqlxDiscussionService<'a>;

    fn repo(&mut self) -> Self::Repo<'_> {
        SqlxDiscussionService::new(self.transaction())
    }
}

#[async_trait::async_trait]
impl DiscussionService for SqlxDiscussionService<'_> {
    async fn get_by_id(&mut self, actor_id: i32, id: i32) -> crate::Result<DiscussionPost> {
        Ok(sqlx::query_as!(
            DiscussionPost,
            r#"
            WITH authorized AS (
                SELECT id FROM read_discussion_post($1, $2)
            )
            SELECT
                post.id,
                post.task_id    AS task,
                CASE
                    WHEN post.author IS NULL THEN
                        jsonb_build_object('id', 0, 'referee', NULL)
                    ELSE
                        jsonb_build_object(
                            'id', (post.author->>'author.id')::int,
                            'referee', (post.author - 'author.id')
                                || jsonb_build_object(
                                    'id', (post.author->>'author.id')::int
                                )
                        )
                END AS "author!: sqlx::types::Json<Relation<User>>",
                discussion.title   AS "title!",
                post.body          AS "body!",
                post.parent_id     AS parent
            FROM post_with_author AS post
            JOIN discussion_posts AS discussion ON discussion.id = post.id
            JOIN authorized ON authorized.id = post.id
            "#,
            actor_id,
            id
        )
        .fetch_one(&mut **self.tx)
        .await?)
    }

    async fn create_post(
        &mut self,
        actor_id: i32,
        body: CreateDiscussionDto,
    ) -> crate::Result<DiscussionPost> {
        Ok(sqlx::query_as!(
            DiscussionPost,
            r#"
            SELECT
                id,
                task    AS task,
                author  AS author,
                title   AS "title!",
                body    AS "body!",
                parent  AS parent
            FROM write_discussion_post($1, $2, $3, $4, $5, $6)
            "#,
            actor_id,
            body.task_id,
            body.author_id,
            body.title,
            body.body,
            body.parent_id
        )
        .fetch_one(&mut **self.tx)
        .await?)
    }

    async fn update_post(
        &mut self,
        actor_id: i32,
        id: i32,
        body: UpdateDiscussionDto,
    ) -> crate::Result<DiscussionPost> {
        Ok(sqlx::query_as!(
            DiscussionPost,
            r#"
            SELECT
                id,
                task    AS task,
                author  AS author,
                title   AS "title!",
                body    AS "body!",
                parent  AS parent
            FROM modify_discussion_post($1, $2, $3, $4)
            "#,
            actor_id,
            body.title,
            body.body,
            id
        )
        .fetch_one(&mut **self.tx)
        .await?)
    }

    async fn delete_post(&mut self, actor_id: i32, id: i32) -> crate::Result<()> {
        let affected = sqlx::query_scalar!(
            r#"SELECT delete_discussion_post($1, $2) AS "affected!""#,
            actor_id,
            id
        )
        .fetch_one(&mut **self.tx)
        .await?;
        if affected == 0 {
            tracing::warn!("attempt to remove non-existent discussion post");
        }
        Ok(())
    }

    async fn fetch_by_task(
        &mut self,
        actor_id: i32,
        task_id: i32,
        page: PageRequest,
    ) -> crate::Result<Page<DiscussionPost>> {
        let mut items = sqlx::query_as!(
            DiscussionPost,
            r#"
            SELECT
                id,
                task    AS task,
                author  AS author,
                title   AS "title!",
                body    AS "body!",
                parent  AS parent
            FROM read_discussion_posts_by_task($1, $2)
            "#,
            actor_id,
            task_id
        )
        .fetch_all(&mut **self.tx)
        .await?;

        items.retain(|post| post.id.unwrap_or_default() > page.offset);
        items.truncate(page.limit.max(0) as usize);

        if items.is_empty() {
            Ok(Page::empty(page.limit))
        } else {
            let last = items.last().and_then(|x| x.id).unwrap_or_default();
            Ok(Page::next(last, items, page))
        }
    }

    async fn fetch_by_parent(
        &mut self,
        actor_id: i32,
        parent_id: i32,
        page: PageRequest,
    ) -> crate::Result<Page<DiscussionPost>> {
        let mut items = sqlx::query_as!(
            DiscussionPost,
            r#"
            SELECT
                id,
                task    AS task,
                author  AS author,
                title   AS "title!",
                body    AS "body!",
                parent  AS parent
            FROM read_discussion_posts_by_parent($1, $2)
            "#,
            actor_id,
            parent_id
        )
        .fetch_all(&mut **self.tx)
        .await?;

        items.retain(|post| post.id.unwrap_or_default() > page.offset);
        items.truncate(page.limit.max(0) as usize);

        if items.is_empty() {
            Ok(Page::empty(page.limit))
        } else {
            let last = items.last().and_then(|x| x.id).unwrap_or_default();
            Ok(Page::next(last, items, page))
        }
    }

    async fn get_list(
        &mut self,
        actor_id: i32,
        limit: i64,
        offset: i32,
    ) -> crate::Result<Vec<DiscussionEntry>> {
        type Row = (
            i32,
            Option<i32>,
            Option<String>,
            Option<i32>,
            Option<String>,
            String,
            String,
            Option<i32>,
            Option<chrono::NaiveDateTime>,
        );
        let rows: Vec<Row> = sqlx::query_as(
            r#"
            SELECT dp.id, dp.task_id, t.name, dp.author_id,
                   NULLIF(trim(concat_ws(' ', u.first_name, u.second_name)), ''),
                   dp.title, dp.body, dp.parent_id, dp.created_at
            FROM discussion_posts AS dp
            LEFT JOIN users AS u ON u.id = dp.author_id
            LEFT JOIN tasks AS t ON t.id = dp.task_id
            WHERE EXISTS (SELECT 1 FROM read_discussion_post($1, dp.id))
            ORDER BY dp.id DESC
            "#,
        )
        .bind(actor_id)
        .fetch_all(&mut **self.tx)
        .await?;

        Ok(rows
            .into_iter()
            .skip(offset.max(0) as usize)
            .take(limit.max(0) as usize)
            .map(|row| entry_from_row(row))
            .collect())
    }

    async fn get_replies(
        &mut self,
        actor_id: i32,
        parent_id: i32,
    ) -> crate::Result<Vec<DiscussionEntry>> {
        type Row = (
            i32,
            Option<i32>,
            Option<String>,
            Option<i32>,
            Option<String>,
            String,
            String,
            Option<i32>,
            Option<chrono::NaiveDateTime>,
        );
        let rows: Vec<Row> = sqlx::query_as(
            r#"
            SELECT dp.id, dp.task_id, t.name, dp.author_id,
                   NULLIF(trim(concat_ws(' ', u.first_name, u.second_name)), ''),
                   dp.title, dp.body, dp.parent_id, dp.created_at
            FROM discussion_posts AS dp
            LEFT JOIN users AS u ON u.id = dp.author_id
            LEFT JOIN tasks AS t ON t.id = dp.task_id
            WHERE dp.parent_id = $2
              AND EXISTS (SELECT 1 FROM read_discussion_post($1, dp.id))
            ORDER BY dp.id
            "#,
        )
        .bind(actor_id)
        .bind(parent_id)
        .fetch_all(&mut **self.tx)
        .await?;

        Ok(rows.into_iter().map(|row| entry_from_row(row)).collect())
    }
}

fn entry_from_row(
    (
        id,
        task_id,
        task_name,
        author_id,
        author_name,
        title,
        body,
        parent_id,
        created_at,
    ): (
        i32,
        Option<i32>,
        Option<String>,
        Option<i32>,
        Option<String>,
        String,
        String,
        Option<i32>,
        Option<chrono::NaiveDateTime>,
    ),
) -> DiscussionEntry {
    DiscussionEntry {
        id,
        task_id,
        task_name,
        author_id,
        author_name,
        title,
        body,
        parent_id,
        created_at,
    }
}
