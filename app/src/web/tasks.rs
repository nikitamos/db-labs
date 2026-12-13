use axum::{
    Form,
    extract::{Path, Query},
    http::{HeaderMap, StatusCode},
    response::Response,
};
use maud::{Markup, html};
use serde::Deserialize;

use crate::entities::{
    Page, PageRequest,
    category::Category,
    status::Status,
    task::Task,
    user::User,
};
use crate::features::auth::UserId;
use crate::features::category::service::{CategoryService, CategoryServiceRepository};
use crate::features::status::service::{StatusService, StatusServiceRepository};
use crate::features::task::{
    CreateTaskDto, DependencyDto, UpdateTaskDto,
    service::{TaskService, TaskServiceRepository},
};
use crate::features::user::service::{UserService, UserServiceRepository};
use crate::uow::{HasRepository, SqlxUnitOfWork, UnitOfWork};
use crate::web::{
    errors::{WebError, WebResult},
    fmt_dt, hex_color, layout, page_request, parse_dt, respond,
};

#[derive(Debug, Default, Deserialize)]
pub struct ListQuery {
    pub limit: Option<i64>,
    pub offset: Option<i32>,
}

#[derive(Debug, Deserialize)]
pub struct TaskForm {
    #[serde(default)]
    pub project_id: Option<String>,
    pub name: String,
    pub description: Option<String>,
    pub deadline: String,
    pub status_id: String,
    pub assignee_id: String,
    pub estimated_time: String,
}

#[derive(Debug, Deserialize)]
pub struct StatusPick {
    pub status_id: String,
}

#[derive(Debug, Deserialize)]
pub struct AssigneePick {
    pub assignee_id: String,
}

#[derive(Debug, Deserialize)]
pub struct DependencyForm {
    pub dependency_id: String,
}

#[derive(Debug, Deserialize)]
pub struct CategoryPick {
    pub category_id: String,
}

fn bad_request(message: impl Into<String>) -> WebError {
    WebError::new(StatusCode::BAD_REQUEST, message.into())
}

fn parse_number<T: std::str::FromStr>(value: &str, field: &str) -> WebResult<T> {
    value
        .trim()
        .parse()
        .map_err(|_| bad_request(format!("{field} must be a number")))
}

/// Lookup tables shared by the task screens. They keep the list and detail
/// pages from showing raw foreign keys.
struct Lookups {
    statuses: Vec<Status>,
    users: Vec<User>,
    categories: Vec<Category>,
}

impl Lookups {
    fn status(&self, id: i32) -> Option<&Status> {
        self.statuses.iter().find(|status| status.id == Some(id))
    }

    fn status_name(&self, id: i32) -> String {
        self.status(id)
            .map(|status| status.name.clone())
            .unwrap_or_else(|| format!("#{id}"))
    }

    fn user_name(&self, id: i32) -> String {
        self.users
            .iter()
            .find(|user| user.id == Some(id))
            .map(|user| format!("{} {}", user.first_name, user.second_name))
            .unwrap_or_else(|| format!("#{id}"))
    }
}

async fn load_lookups(uow: &mut SqlxUnitOfWork, actor_id: i32) -> WebResult<Lookups> {
    let page = PageRequest {
        limit: 200,
        offset: 0,
    };
    let statuses = {
        let mut repo = <SqlxUnitOfWork as HasRepository<StatusServiceRepository>>::repo(uow);
        repo.get_list(actor_id, page.clone()).await?.items
    };
    let users = {
        let mut repo = <SqlxUnitOfWork as HasRepository<UserServiceRepository>>::repo(uow);
        repo.fetch_list(actor_id, page.clone()).await?.items
    };
    let categories = {
        let mut repo = <SqlxUnitOfWork as HasRepository<CategoryServiceRepository>>::repo(uow);
        repo.get_list(actor_id, page).await?.items
    };
    Ok(Lookups {
        statuses,
        users,
        categories,
    })
}

fn status_badge(lookups: &Lookups, id: i32) -> Markup {
    let color = lookups.status(id).map(|status| status.color).unwrap_or(0x6c757d);
    html! {
        span class="badge" style=(format!("background-color:{}", hex_color(color))) {
            (lookups.status_name(id))
        }
    }
}

fn option_selected(current: &str, value: i32) -> bool {
    current == value.to_string()
}

fn task_form(
    action: &str,
    task: Option<&Task>,
    lookups: &Lookups,
    project_id: Option<i32>,
    htmx: bool,
) -> Markup {
    let (name, description, deadline, status_id, assignee_id, estimated) = match task {
        Some(task) => (
            task.name.clone(),
            task.description.clone().unwrap_or_default(),
            fmt_dt(task.deadline),
            task.status.id().to_string(),
            task.assignee.id().to_string(),
            task.estimated_time.to_string(),
        ),
        None => (
            String::new(),
            String::new(),
            String::new(),
            lookups
                .statuses
                .first()
                .and_then(|status| status.id)
                .map(|id| id.to_string())
                .unwrap_or_default(),
            lookups
                .users
                .first()
                .and_then(|user| user.id)
                .map(|id| id.to_string())
                .unwrap_or_default(),
            "60".to_string(),
        ),
    };
    let project_id = project_id.map(|id| id.to_string()).unwrap_or_default();
    html! {
        form method="post" action=(action)
            hx-post=[htmx.then_some(action)] hx-target="body" hx-swap="outerHTML"
            hx-indicator="#task-spinner" {
            input type="hidden" name="project_id" value=(project_id);
            div class="row g-3" {
                div class="col-md-8" {
                    label class="form-label" { "Name" }
                    input class="form-control" name="name" value=(name) required="";
                }
                div class="col-md-4" {
                    label class="form-label" { "Deadline" }
                    input class="form-control" type="datetime-local" name="deadline"
                        value=(deadline) required="";
                }
                div class="col-12" {
                    label class="form-label" { "Description" }
                    textarea class="form-control" name="description" rows="3" { (description) }
                }
                div class="col-md-4" {
                    label class="form-label" { "Status" }
                    select class="form-select" name="status_id" required="" {
                        @for status in &lookups.statuses {
                            @let id = status.id.unwrap_or_default();
                            option value=(id) selected?[option_selected(&status_id, id)] {
                                (status.name)
                            }
                        }
                    }
                }
                div class="col-md-4" {
                    label class="form-label" { "Assignee" }
                    select class="form-select" name="assignee_id" required="" {
                        @for user in &lookups.users {
                            @let id = user.id.unwrap_or_default();
                            option value=(id) selected?[option_selected(&assignee_id, id)] {
                                (user.first_name) " " (user.second_name) " (" (user.username) ")"
                            }
                        }
                    }
                }
                div class="col-md-4" {
                    label class="form-label" { "Estimated minutes" }
                    input class="form-control" type="number" min="1" name="estimated_time"
                        value=(estimated) required="";
                }
            }
            button class="btn btn-primary mt-3" type="submit" {
                @if task.is_some() { "Save task" } @else { "Create task" }
                (layout::spinner())
            }
        }
    }
}

fn list_fragment(page: &Page<Task>, request: &PageRequest, lookups: &Lookups) -> Markup {
    html! {
        div id="list" {
            div class="card shadow-sm" {
                div class="table-responsive" {
                    table class="table table-striped align-middle mb-0" {
                        thead {
                            tr {
                                th { "ID" }
                                th { "Name" }
                                th { "Status" }
                                th { "Assignee" }
                                th { "Deadline" }
                                th { "Est." }
                                th class="text-end" { "Actions" }
                            }
                        }
                        tbody {
                            @if page.items.is_empty() {
                                tr { td colspan="7" class="text-secondary text-center py-4" { "No tasks." } }
                            }
                            @for task in &page.items {
                                @let id = task.id.unwrap_or_default();
                                tr {
                                    td { (id) }
                                    td { a href=(format!("/tasks/{id}")) { (task.name) } }
                                    td { (status_badge(lookups, task.status.id())) }
                                    td { (lookups.user_name(task.assignee.id())) }
                                    td { (task.deadline.format("%Y-%m-%d %H:%M")) }
                                    td { (task.estimated_time) }
                                    td class="text-end" {
                                        a class="btn btn-sm btn-outline-secondary"
                                            href=(format!("/tasks/{id}/edit")) { "Edit" }
                                        button class="btn btn-sm btn-outline-danger ms-1"
                                            hx-delete=(format!("/tasks/{id}"))
                                            hx-target="#list" hx-swap="outerHTML"
                                            hx-confirm="Delete this task?" { "Delete" }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            (layout::pagination(
                "/tasks",
                request.limit,
                (page.items.len() as i64 == request.limit).then(|| page.next_request.offset),
            ))
        }
    }
}

fn dependencies_fragment(id: i32, tasks: &Page<Task>) -> Markup {
    html! {
        div id="dependencies" {
            @if tasks.items.is_empty() {
                p class="text-secondary small mb-2" { "No dependencies." }
            } @else {
                ul class="list-group list-group-flush mb-2" {
                    @for task in &tasks.items {
                        @let dep_id = task.id.unwrap_or_default();
                        li class="list-group-item d-flex justify-content-between align-items-center px-0" {
                            a href=(format!("/tasks/{dep_id}")) { "#" (dep_id) " " (task.name) }
                            button class="btn btn-sm btn-outline-danger"
                                hx-delete=(format!("/tasks/{id}/dependencies/{dep_id}"))
                                hx-target="#dependencies" hx-swap="outerHTML"
                                hx-confirm="Remove this dependency?" { "Remove" }
                        }
                    }
                }
            }
            p class="small text-secondary mb-0" {
                "Dependencies are tasks that must finish first."
            }
        }
    }
}

fn categories_fragment(id: i32, categories: &[Category]) -> Markup {
    html! {
        div id="categories" {
            @if categories.is_empty() {
                p class="text-secondary small mb-2" { "No categories." }
            } @else {
                div class="d-flex flex-wrap gap-1 mb-2" {
                    @for category in categories {
                        @let category_id = category.id.unwrap_or_default();
                        span class="badge text-bg-secondary d-inline-flex align-items-center gap-1" {
                            span class="badge me-1"
                                style=(format!("background-color:{}", hex_color(category.badge_color))) { " " }
                            (category.name)
                            button class="btn btn-sm btn-link text-white p-0 ms-1"
                                hx-delete=(format!("/tasks/{id}/categories/{category_id}"))
                                hx-target="#categories" hx-swap="outerHTML"
                                hx-confirm="Remove this category?" { "×" }
                        }
                    }
                }
            }
        }
    }
}

async fn fetch_tasks(
    uow: &mut SqlxUnitOfWork,
    actor_id: i32,
    request: PageRequest,
) -> WebResult<Page<Task>> {
    let mut repo = <SqlxUnitOfWork as HasRepository<TaskServiceRepository>>::repo(uow);
    Ok(repo.get_list(actor_id, request).await?)
}

pub async fn list(
    mut uow: SqlxUnitOfWork,
    headers: HeaderMap,
    user: UserId,
    Query(query): Query<ListQuery>,
) -> WebResult<Response> {
    let request = page_request(query.limit, query.offset);
    let lookups = load_lookups(&mut uow, user.0).await?;
    let page = fetch_tasks(&mut uow, user.0, request.clone()).await?;
    uow.commit().await?;

    let full = layout::page(
        "Tasks",
        user.0,
        "/tasks",
        html! {
            (layout::page_header(
                "Tasks",
                Some("Tasks with status, assignee, dependencies and categories."),
                Some(html! { a class="btn btn-primary btn-sm" href="/tasks/new" { "New task" } }),
            ))
            (list_fragment(&page, &request, &lookups))
        },
    );
    Ok(respond(&headers, full, list_fragment(&page, &request, &lookups)))
}

#[derive(Debug, Default, Deserialize)]
pub struct NewQuery {
    pub project_id: Option<i32>,
}

pub async fn new(
    mut uow: SqlxUnitOfWork,
    user: UserId,
    Query(query): Query<NewQuery>,
) -> WebResult<Markup> {
    let lookups = load_lookups(&mut uow, user.0).await?;
    uow.commit().await?;
    Ok(layout::page(
        "New task",
        user.0,
        "/tasks",
        html! {
            (layout::page_header("New task", Some("Tasks belong to a project."), None))
            div class="card shadow-sm" {
                div class="card-body" {
                    (task_form("/tasks", None, &lookups, query.project_id, false))
                    a class="btn btn-link btn-sm px-0 mt-3" href="/tasks" { "Back to tasks" }
                }
            }
        },
    ))
}

pub async fn create(
    mut uow: SqlxUnitOfWork,
    _headers: HeaderMap,
    user: UserId,
    Form(form): Form<TaskForm>,
) -> WebResult<Response> {
    let project_id = parse_number::<i32>(
        form.project_id.as_deref().unwrap_or_default(),
        "project_id",
    )?;
    let status_id = parse_number(&form.status_id, "status_id")?;
    let assignee_id = parse_number(&form.assignee_id, "assignee_id")?;
    let estimated_time = parse_number(&form.estimated_time, "estimated_time")?;
    let deadline = parse_dt(&form.deadline)
        .ok_or_else(|| bad_request("deadline must be a date and time"))?;

    let task = {
        let mut repo = <SqlxUnitOfWork as HasRepository<TaskServiceRepository>>::repo(&mut uow);
        repo.create_task(
            user.0,
            CreateTaskDto {
                project_id,
                name: form.name.trim().to_string(),
                description: form.description.filter(|value| !value.trim().is_empty()),
                deadline: deadline.and_utc(),
                status_id,
                assignee_id,
                estimated_time,
            },
        )
        .await?
    };
    uow.commit().await?;
    Ok(crate::web::redirect(&format!(
        "/tasks/{}",
        task.id.unwrap_or_default()
    )))
}

pub async fn view(
    mut uow: SqlxUnitOfWork,
    user: UserId,
    Path(id): Path<i32>,
) -> WebResult<Markup> {
    let (task, dependencies, categories, candidates) = {
        let mut repo = <SqlxUnitOfWork as HasRepository<TaskServiceRepository>>::repo(&mut uow);
        let task = repo.get_by_id(user.0, id).await?;
        let dependencies = repo.dependencies(user.0, id).await?;
        let categories = repo.categories(user.0, id).await?;
        let candidates = repo
            .get_list(
                user.0,
                PageRequest {
                    limit: 200,
                    offset: 0,
                },
            )
            .await?;
        (task, dependencies, categories, candidates)
    };
    let lookups = load_lookups(&mut uow, user.0).await?;
    uow.commit().await?;

    let dependency_page = Page::next(0, dependencies, PageRequest { limit: 200, offset: 0 });
    let candidates: Vec<&Task> = candidates
        .items
        .iter()
        .filter(|candidate| candidate.id != Some(id))
        .collect();

    Ok(layout::page(
        "Task",
        user.0,
        "/tasks",
        html! {
            (layout::page_header(
                task.name.as_str(),
                Some(&format!(
                    "Task #{id} · {} minutes estimated",
                    task.estimated_time
                )),
                Some(html! {
                    div class="d-flex gap-2" {
                        a class="btn btn-outline-secondary btn-sm" href=(format!("/tasks/{id}/edit")) { "Edit" }
                        button class="btn btn-outline-danger btn-sm"
                            hx-delete=(format!("/tasks/{id}"))
                            hx-confirm="Delete this task?"
                            hx-target="body" hx-swap="outerHTML" { "Delete" }
                    }
                }),
            ))
            div class="row g-3" {
                div class="col-lg-8" {
                    div class="card shadow-sm" {
                        div class="card-body" {
                            dl class="row mb-0" {
                                dt class="col-sm-3" { "Status" }
                                dd class="col-sm-9" { (status_badge(&lookups, task.status.id())) }
                                dt class="col-sm-3" { "Assignee" }
                                dd class="col-sm-9" {
                                    @if let Some(assignee) = &task.assignee.value {
                                        (assignee.first_name) " " (assignee.second_name)
                                    } @else {
                                        (lookups.user_name(task.assignee.id()))
                                    }
                                }
                                dt class="col-sm-3" { "Deadline" }
                                dd class="col-sm-9" { (task.deadline.format("%Y-%m-%d %H:%M")) }
                                dt class="col-sm-3" { "Description" }
                                dd class="col-sm-9" {
                                    @if let Some(description) = &task.description {
                                        (description)
                                    } @else {
                                        span class="text-secondary" { "—" }
                                    }
                                }
                            }
                        }
                    }
                    div class="card shadow-sm mt-3" {
                        div class="card-header" { "Dependencies" }
                        div class="card-body" {
                            (dependencies_fragment(id, &dependency_page))
                            form class="row g-2 mt-2" method="post"
                                action=(format!("/tasks/{id}/dependencies"))
                                hx-post=(format!("/tasks/{id}/dependencies"))
                                hx-target="#dependencies" hx-swap="outerHTML" {
                                div class="col-md-9" {
                                    select class="form-select form-select-sm" name="dependency_id" required="" {
                                        @for candidate in &candidates {
                                            option value=(candidate.id.unwrap_or_default()) {
                                                "#" (candidate.id.unwrap_or_default()) " " (candidate.name)
                                            }
                                        }
                                    }
                                }
                                div class="col-md-3" {
                                    button class="btn btn-primary btn-sm w-100" type="submit" { "Add" }
                                }
                            }
                        }
                    }
                }
                div class="col-lg-4" {
                    div class="card shadow-sm" {
                        div class="card-header" { "Quick changes" }
                        div class="card-body" {
                            form method="post" action=(format!("/tasks/{id}/status"))
                                hx-post=(format!("/tasks/{id}/status")) hx-target="body" hx-swap="outerHTML" {
                                label class="form-label small" { "Status" }
                                div class="input-group input-group-sm mb-3" {
                                    select class="form-select" name="status_id" {
                                        @for status in &lookups.statuses {
                                            @let status_id = status.id.unwrap_or_default();
                                            option value=(status_id)
                                                selected?[task.status.id() == status_id] { (status.name) }
                                        }
                                    }
                                    button class="btn btn-outline-primary" type="submit" { "Set" }
                                }
                            }
                            form method="post" action=(format!("/tasks/{id}/assignee"))
                                hx-post=(format!("/tasks/{id}/assignee")) hx-target="body" hx-swap="outerHTML" {
                                label class="form-label small" { "Assignee" }
                                div class="input-group input-group-sm" {
                                    select class="form-select" name="assignee_id" {
                                        @for user in &lookups.users {
                                            @let user_id = user.id.unwrap_or_default();
                                            option value=(user_id)
                                                selected?[task.assignee.id() == user_id] {
                                                (user.first_name) " " (user.second_name)
                                            }
                                        }
                                    }
                                    button class="btn btn-outline-primary" type="submit" { "Set" }
                                }
                            }
                        }
                    }
                    div class="card shadow-sm mt-3" {
                        div class="card-header" { "Categories" }
                        div class="card-body" {
                            (categories_fragment(id, &categories))
                            form class="row g-2 mt-2" method="post"
                                action=(format!("/tasks/{id}/categories"))
                                hx-post=(format!("/tasks/{id}/categories"))
                                hx-target="#categories" hx-swap="outerHTML" {
                                div class="col-8" {
                                    select class="form-select form-select-sm" name="category_id" required="" {
                                        @for category in &lookups.categories {
                                            option value=(category.id.unwrap_or_default()) { (category.name) }
                                        }
                                    }
                                }
                                div class="col-4" {
                                    button class="btn btn-primary btn-sm w-100" type="submit" { "Add" }
                                }
                            }
                        }
                    }
                }
            }
        },
    ))
}

pub async fn edit(
    mut uow: SqlxUnitOfWork,
    user: UserId,
    Path(id): Path<i32>,
) -> WebResult<Markup> {
    let task = {
        let mut repo = <SqlxUnitOfWork as HasRepository<TaskServiceRepository>>::repo(&mut uow);
        repo.get_by_id(user.0, id).await?
    };
    let lookups = load_lookups(&mut uow, user.0).await?;
    uow.commit().await?;
    Ok(layout::page(
        "Edit task",
        user.0,
        "/tasks",
        html! {
            (layout::page_header("Edit task", Some("Project and dependencies are edited from the task page."), None))
            div class="card shadow-sm" {
                div class="card-body" {
                    (task_form(&format!("/tasks/{id}"), Some(&task), &lookups, None, false))
                    a class="btn btn-link btn-sm px-0 mt-3" href=(format!("/tasks/{id}")) { "Back to task" }
                }
            }
        },
    ))
}

pub async fn update(
    mut uow: SqlxUnitOfWork,
    headers: HeaderMap,
    user: UserId,
    Path(id): Path<i32>,
    Form(form): Form<TaskForm>,
) -> WebResult<Response> {
    let status_id = parse_number(&form.status_id, "status_id")?;
    let assignee_id = parse_number(&form.assignee_id, "assignee_id")?;
    let estimated_time = parse_number(&form.estimated_time, "estimated_time")?;
    let deadline = parse_dt(&form.deadline)
        .ok_or_else(|| bad_request("deadline must be a date and time"))?;
    {
        let mut repo = <SqlxUnitOfWork as HasRepository<TaskServiceRepository>>::repo(&mut uow);
        repo.update_task(
            id,
            user.0,
            UpdateTaskDto {
                name: Some(form.name.trim().to_string()),
                description: form.description.filter(|value| !value.trim().is_empty()),
                deadline: Some(deadline.and_utc()),
                status_id: Some(status_id),
                assignee_id: Some(assignee_id),
                estimated_time: Some(estimated_time),
            },
        )
        .await?;
    }
    uow.commit().await?;
    Ok(crate::web::htmx_redirect(&headers, &format!("/tasks/{id}")))
}

pub async fn change_status(
    mut uow: SqlxUnitOfWork,
    headers: HeaderMap,
    user: UserId,
    Path(id): Path<i32>,
    Form(form): Form<StatusPick>,
) -> WebResult<Response> {
    let status_id = parse_number(&form.status_id, "status_id")?;
    {
        let mut repo = <SqlxUnitOfWork as HasRepository<TaskServiceRepository>>::repo(&mut uow);
        repo.update_task(
            id,
            user.0,
            UpdateTaskDto {
                name: None,
                description: None,
                deadline: None,
                status_id: Some(status_id),
                assignee_id: None,
                estimated_time: None,
            },
        )
        .await?;
    }
    uow.commit().await?;
    Ok(crate::web::htmx_redirect(&headers, &format!("/tasks/{id}")))
}

pub async fn change_assignee(
    mut uow: SqlxUnitOfWork,
    headers: HeaderMap,
    user: UserId,
    Path(id): Path<i32>,
    Form(form): Form<AssigneePick>,
) -> WebResult<Response> {
    let assignee_id = parse_number(&form.assignee_id, "assignee_id")?;
    {
        let mut repo = <SqlxUnitOfWork as HasRepository<TaskServiceRepository>>::repo(&mut uow);
        repo.update_task(
            id,
            user.0,
            UpdateTaskDto {
                name: None,
                description: None,
                deadline: None,
                status_id: None,
                assignee_id: Some(assignee_id),
                estimated_time: None,
            },
        )
        .await?;
    }
    uow.commit().await?;
    Ok(crate::web::htmx_redirect(&headers, &format!("/tasks/{id}")))
}

pub async fn add_dependency(
    mut uow: SqlxUnitOfWork,
    headers: HeaderMap,
    user: UserId,
    Path(id): Path<i32>,
    Form(form): Form<DependencyForm>,
) -> WebResult<Response> {
    let dependency = parse_number(&form.dependency_id, "dependency_id")?;
    {
        let mut repo = <SqlxUnitOfWork as HasRepository<TaskServiceRepository>>::repo(&mut uow);
        repo.add_dependency(
            user.0,
            DependencyDto {
                dependent: id,
                dependency,
            },
        )
        .await?;
    }
    uow.commit().await?;
    Ok(crate::web::htmx_redirect(&headers, &format!("/tasks/{id}")))
}

pub async fn remove_dependency(
    mut uow: SqlxUnitOfWork,
    headers: HeaderMap,
    user: UserId,
    Path((id, dependency)): Path<(i32, i32)>,
) -> WebResult<Response> {
    {
        let mut repo = <SqlxUnitOfWork as HasRepository<TaskServiceRepository>>::repo(&mut uow);
        repo.remove_dependency(
            user.0,
            DependencyDto {
                dependent: id,
                dependency,
            },
        )
        .await?;
    }
    uow.commit().await?;
    Ok(crate::web::htmx_redirect(&headers, &format!("/tasks/{id}")))
}

pub async fn add_category(
    mut uow: SqlxUnitOfWork,
    headers: HeaderMap,
    user: UserId,
    Path(id): Path<i32>,
    Form(form): Form<CategoryPick>,
) -> WebResult<Response> {
    let category_id = parse_number(&form.category_id, "category_id")?;
    {
        let mut repo = <SqlxUnitOfWork as HasRepository<TaskServiceRepository>>::repo(&mut uow);
        repo.add_to_categories(user.0, id, vec![category_id]).await?;
    }
    uow.commit().await?;
    Ok(crate::web::htmx_redirect(&headers, &format!("/tasks/{id}")))
}

pub async fn remove_category(
    mut uow: SqlxUnitOfWork,
    headers: HeaderMap,
    user: UserId,
    Path((id, category)): Path<(i32, i32)>,
) -> WebResult<Response> {
    {
        let mut repo = <SqlxUnitOfWork as HasRepository<TaskServiceRepository>>::repo(&mut uow);
        repo.remove_from_categories(user.0, id, vec![category]).await?;
    }
    uow.commit().await?;
    Ok(crate::web::htmx_redirect(&headers, &format!("/tasks/{id}")))
}

pub async fn delete(
    mut uow: SqlxUnitOfWork,
    headers: HeaderMap,
    user: UserId,
    Path(id): Path<i32>,
) -> WebResult<Response> {
    {
        let mut repo = <SqlxUnitOfWork as HasRepository<TaskServiceRepository>>::repo(&mut uow);
        repo.delete_task(user.0, id).await?;
    }
    uow.commit().await?;
    Ok(crate::web::htmx_redirect(&headers, "/tasks"))
}
