use super::CreateProjectDto;
use super::UpdateProjectDto;
use crate::features::auth::UserId;
use crate::features::project::AddMemberDro;
use crate::features::project::RemoveMemberDto;
use crate::{
    entities::{
        Page, PageRequest, ProjectRole, Relation, project::Project, task::Task, user::User,
    },
    extract::WithRejection,
};
use crate::uow::{HasRepository, SqlxUnitOfWork};
use aide::axum::routing::{delete_with as delete, get_with as get, post_with as post};
use axum::extract::{Json, Path, Query};
use chrono::DateTime;
use sqlx::PgExecutor;

type Unit = ();

#[autoendpoint::endpoints(error=crate::HttpError, router=aide::axum::ApiRouter,method=get, tag="project")]
#[async_trait::async_trait]
pub trait ProjectService {
    #[endpoint(ok=Json::<Project>,path="/{id}")]
    async fn get_by_id(
        &mut self,
        #[extract(UserId)] actor_id: i32,
        #[extract(Path)] id: i32,
    ) -> crate::Result<Project>;

    #[endpoint(ok=Json::<Page::<Task>>,path="/{id}/tasks")]
    async fn project_tasks(
        &mut self,
        #[extract(UserId)] actor_id: i32,
        #[extract(Path)] id: i32,
        #[extract(Query)] pagination: PageRequest,
    ) -> crate::Result<Page<Task>>;

    #[endpoint(ok=Json::<Page::<Project>>,path="/")]
    async fn get_list(
        &mut self,
        #[extract(UserId)] actor_id: i32,
        #[extract(Query)] pagination: PageRequest,
    ) -> crate::Result<Page<Project>>;

    #[endpoint(ok=Json::<Project>,path="/",method=post)]
    async fn create_project(
        &mut self,
        #[extract(UserId)] actor_id: i32,
        #[extract(WithRejection<Json>)] body: CreateProjectDto,
    ) -> crate::Result<Project>;

    #[endpoint(ok=Json::<Project>,path="/{id}",method=post)]
    async fn update_project(
        &mut self,
        #[extract(UserId)] actor_id: i32,
        #[extract(Path)] id: i32,
        #[extract(WithRejection<Json>)] body: UpdateProjectDto,
    ) -> crate::Result<Project>;

    #[endpoint(ok=Unit,path="/{id}/member",method=post)]
    async fn add_member(
        &mut self,
        #[extract(UserId)] actor_id: i32,
        #[extract(Path)] id: i32,
        #[extract(WithRejection<Json>)] member: AddMemberDro,
    ) -> crate::Result<()>;

    #[endpoint(ok=Unit,path="/{id}",method=delete)]
    async fn delete_project(
        &mut self,
        #[extract(UserId)] actor_id: i32,
        #[extract(Path)] id: i32,
    ) -> crate::Result<()>;

    #[endpoint(ok=Unit,path="/{project_id}/member/{user_id}",method=delete)]
    async fn remove_member(
        &mut self,
        #[extract(UserId)] actor_id: i32,
        #[extract(Path)] dto: RemoveMemberDto,
    ) -> crate::Result<()>;

    async fn get_role(
        &mut self,
        actor_id: i32,
        project_id: i32,
        user_id: i32,
    ) -> crate::Result<Option<ProjectRole>>;

    /// Project members with their project role, used by the browser detail
    /// screen. `project_with_navigation` only exposes the manager, so members
    /// are loaded separately.
    async fn members(
        &mut self,
        actor_id: i32,
        project_id: i32,
    ) -> crate::Result<Vec<(ProjectRole, User)>>;
}

pub struct SqlxProjectService<'a> {
    tx: &'a mut sqlx::Transaction<'static, sqlx::Postgres>,
}

impl<'a> SqlxProjectService<'a> {
    pub fn new(tx: &'a mut sqlx::Transaction<'static, sqlx::Postgres>) -> Self {
        Self { tx }
    }
}

impl HasRepository<ProjectServiceRepository> for SqlxUnitOfWork {
    type Repo<'a> = SqlxProjectService<'a>;

    fn repo(&mut self) -> Self::Repo<'_> {
        SqlxProjectService::new(self.transaction())
    }
}

#[async_trait::async_trait]
impl ProjectService for SqlxProjectService<'_> {
    async fn get_by_id(&mut self, actor_id: i32, id: i32) -> crate::Result<Project> {
        Ok(Self::fetch_full(&mut **self.tx, actor_id, id).await?)
    }

    async fn project_tasks(
        &mut self,
        actor_id: i32,
        id: i32,
        pagination: PageRequest,
    ) -> crate::Result<Page<Task>> {
        let mut items = sqlx::query_as!(
            Task,
            r#"
                SELECT
                    id,
                    name            AS "name!",
                    description,
                    deadline        AS "deadline!",
                    status          AS "status!",
                    assignee,
                    estimated_time  AS "estimated_time!"
                FROM read_project_tasks($1, $2)
            "#,
            actor_id,
            id
        )
        .fetch_all(&mut **self.tx)
        .await?;

        items.retain(|task| task.id.unwrap_or_default() > pagination.offset);
        items.truncate(pagination.limit.max(0) as usize);

        if items.is_empty() {
            Ok(Page::empty(pagination.limit))
        } else {
            let last = items.last().and_then(|task| task.id).unwrap_or_default();
            Ok(Page::next(last, items, pagination))
        }
    }

    async fn get_list(
        &mut self,
        actor_id: i32,
        pagination: PageRequest,
    ) -> crate::Result<Page<Project>> {
        let mut items = sqlx::query_as!(
            Project,
            r#"
            SELECT
                manager         AS "manager!",
                id,
                name            AS "name!",
                description,
                start_time,
                deadline,
                members         AS "members!",
                tasks           AS "tasks!"
            FROM read_projects($1)
            "#,
            actor_id
        )
        .fetch_all(&mut **self.tx)
        .await?;

        items.retain(|project| project.id.unwrap_or_default() > pagination.offset);
        items.truncate(pagination.limit.max(0) as usize);

        if items.is_empty() {
            Ok(Page::empty(pagination.limit))
        } else {
            let last = items
                .last()
                .and_then(|project| project.id)
                .unwrap_or_default();
            Ok(Page::next(last, items, pagination))
        }
    }

    async fn create_project(
        &mut self,
        actor_id: i32,
        CreateProjectDto {
            manager_id,
            name,
            description,
            start_time,
            deadline,
        }: CreateProjectDto,
    ) -> crate::Result<Project> {
        // TODO: trigger that adds manager to members
        let project_id = sqlx::query_scalar!(
            r#"
                SELECT write_project($1, $2, $3, $4, $5, $6) AS "id!"
            "#,
            actor_id,
            manager_id,
            name,
            description,
            start_time.naive_utc(),
            deadline.naive_utc()
        )
        .fetch_one(&mut **self.tx)
        .await?;
        let project = Self::fetch_full(&mut **self.tx, actor_id, project_id).await?;
        Ok(project)
    }

    async fn update_project(
        &mut self,
        actor_id: i32,
        id: i32,
        UpdateProjectDto {
            manager_id,
            name,
            description,
            start_time,
            deadline,
        }: UpdateProjectDto,
    ) -> crate::Result<Project> {
        let _ = sqlx::query_scalar!(
            "SELECT modify_project($1, $2, $3, $4, $5, $6, $7)",
            actor_id,
            manager_id,
            name,
            description,
            start_time.as_ref().map(DateTime::naive_utc),
            deadline.as_ref().map(DateTime::naive_utc),
            id
        )
        .fetch_one(&mut **self.tx)
        .await?;
        let project = Self::fetch_no_nav(&mut **self.tx, actor_id, id).await?;
        Ok(project)
    }
    async fn add_member(&mut self, actor_id: i32, id: i32, member: AddMemberDro) -> crate::Result<()> {
        let _ = sqlx::query!(
            "SELECT write_project_member($1, $2, $3, $4)",
            actor_id,
            member.member_id,
            id,
            member.role as ProjectRole
        )
        .fetch_one(&mut **self.tx)
        .await?;
        Ok(())
    }

    async fn remove_member(&mut self, actor_id: i32, dto: RemoveMemberDto) -> crate::Result<()> {
        let _ = sqlx::query_scalar!(
            r#"SELECT delete_project_member($1, $2, $3) AS "affected!""#,
            actor_id,
            dto.project_id,
            dto.user_id
        )
        .fetch_one(&mut **self.tx)
        .await?;
        Ok(())
    }

    async fn get_role(
        &mut self,
        actor_id: i32,
        project_id: i32,
        user_id: i32,
    ) -> crate::Result<Option<ProjectRole>> {
        let role = sqlx::query_scalar!(
            r#"
            SELECT project_role AS "project_role!: ProjectRole"
            FROM read_project_member_role($1, $2, $3)
            "#,
            actor_id,
            project_id,
            user_id
        )
        .fetch_optional(&mut **self.tx)
        .await?;
        Ok(role)
    }

    async fn members(
        &mut self,
        actor_id: i32,
        project_id: i32,
    ) -> crate::Result<Vec<(ProjectRole, User)>> {
        type Row = (
            ProjectRole,
            i32,
            String,
            Option<String>,
            String,
            String,
            String,
            Option<String>,
        );
        let rows: Vec<Row> = sqlx::query_as(
            r#"
            SELECT pm.project_role, u.id, u.username, u.password_hash,
                   u.email, u.first_name, u.second_name, u.bio
            FROM project_members AS pm
            JOIN users AS u ON u.id = pm.user_id
            WHERE pm.project_id = $1
              AND EXISTS (SELECT 1 FROM read_project($2, $1))
            ORDER BY u.id
            "#,
        )
        .bind(project_id)
        .bind(actor_id)
        .fetch_all(&mut **self.tx)
        .await?;

        Ok(rows
            .into_iter()
            .map(
                |(role, id, username, password_hash, email, first_name, second_name, bio)| {
                    (
                        role,
                        User {
                            id: Some(id),
                            username,
                            password_hash,
                            email,
                            first_name,
                            second_name,
                            bio,
                        },
                    )
                },
            )
            .collect())
    }

    async fn delete_project(&mut self, actor_id: i32, id: i32) -> crate::Result<()> {
        let affected = sqlx::query_scalar!(
            r#"SELECT delete_project($1, $2) AS "affected!""#,
            actor_id,
            id
        )
        .fetch_one(&mut **self.tx)
        .await?;
        if affected == 0 {
            tracing::warn!("attempt to remove non-existent project");
        }
        Ok(())
    }
}

impl SqlxProjectService<'_> {
    fn fetch_full<'a>(
        exec: impl PgExecutor<'a> + 'a,
        actor_id: i32,
        id: i32,
    ) -> impl Future<Output = Result<Project, sqlx::Error>> + 'a {
        sqlx::query_as!(
            Project,
            r#"
            WITH authorized AS (
                SELECT id FROM read_project($1, $2)
            )
            SELECT
                jsonb_build_object(
                    'id', (project.manager->>'id')::int,
                    'referee', project.manager
                ) AS "manager!: sqlx::types::Json<Relation<User>>",
                project.id,
                project.name            AS "name!",
                project.description,
                project.start_time,
                project.deadline,
                jsonb_build_object('id', 0, 'referee', NULL)
                    AS "members!: sqlx::types::Json<Relation<Page<User>>>",
                jsonb_build_object('id', 0, 'referee', NULL)
                    AS "tasks!: sqlx::types::Json<Relation<Page<()>>>"
            FROM project_with_navigation AS project
            JOIN authorized ON authorized.id = project.id
            "#,
            actor_id,
            id
        )
        .fetch_one(exec)
    }
    fn fetch_no_nav<'a>(
        exec: impl PgExecutor<'a> + 'a,
        actor_id: i32,
        id: i32,
    ) -> impl Future<Output = Result<Project, sqlx::Error>> + 'a {
        sqlx::query_as!(
            Project,
            r#"
            SELECT
                manager         AS "manager!",
                id,
                name            AS "name!",
                description,
                start_time,
                deadline,
                members         AS "members!",
                tasks           AS "tasks!"
            FROM read_project($1, $2)
            "#,
            actor_id,
            id
        )
        .fetch_one(exec)
    }
}
