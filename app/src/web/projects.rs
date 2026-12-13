use axum::{
    Form,
    extract::{Path, Query},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use maud::{Markup, html};
use serde::Deserialize;

use crate::entities::{Page, PageRequest, ProjectRole, project::Project, task::Task, user::User};
use crate::features::auth::UserId;
use crate::features::project::{
    AddMemberDro, CreateProjectDto, UpdateProjectDto,
    service::{ProjectService, ProjectServiceRepository},
};
use crate::features::user::service::{UserService, UserServiceRepository};
use crate::uow::{HasRepository, SqlxUnitOfWork, UnitOfWork};
use crate::web::{
    errors::{WebError, WebResult},
    fmt_dt_opt, layout, page_request, parse_dt, respond,
};

#[derive(Debug, Default, Deserialize)]
pub struct ListQuery {
    pub limit: Option<i64>,
    pub offset: Option<i32>,
}

#[derive(Debug, Deserialize)]
pub struct ProjectForm {
    pub manager_id: String,
    pub name: String,
    pub description: Option<String>,
    pub start_time: String,
    pub deadline: String,
}

#[derive(Debug, Deserialize)]
pub struct MemberForm {
    pub member_id: String,
    pub role: String,
}

fn role_name(role: ProjectRole) -> &'static str {
    match role {
        ProjectRole::Observer => "observer",
        ProjectRole::Manager => "manager",
        ProjectRole::Worker => "worker",
    }
}

fn parse_role(value: &str) -> ProjectRole {
    match value {
        "manager" => ProjectRole::Manager,
        "observer" => ProjectRole::Observer,
        _ => ProjectRole::Worker,
    }
}

fn bad_request(message: impl Into<String>) -> WebError {
    WebError::new(StatusCode::BAD_REQUEST, message.into())
}

fn project_form(action: &str, project: Option<&Project>) -> Markup {
    let (manager_id, name, description, start, deadline) = match project {
        Some(project) => (
            project.manager.id().to_string(),
            project.name.clone(),
            project.description.clone().unwrap_or_default(),
            fmt_dt_opt(project.start_time),
            fmt_dt_opt(project.deadline),
        ),
        None => (
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
        ),
    };

    html! {
        form method="post" action=(action) {
            div class="row g-3" {
                div class="col-md-3" {
                    label class="form-label" { "Manager user ID" }
                    input class="form-control" name="manager_id" value=(manager_id) required="";
                }
                div class="col-md-9" {
                    label class="form-label" { "Name" }
                    input class="form-control" name="name" value=(name) required="";
                }
                div class="col-12" {
                    label class="form-label" { "Description" }
                    textarea class="form-control" name="description" rows="3" { (description) }
                }
                div class="col-md-6" {
                    label class="form-label" { "Start" }
                    input class="form-control" type="datetime-local" name="start_time" value=(start) required="";
                }
                div class="col-md-6" {
                    label class="form-label" { "Deadline" }
                    input class="form-control" type="datetime-local" name="deadline" value=(deadline) required="";
                }
            }
            button class="btn btn-primary mt-3" type="submit" {
                @if project.is_some() { "Save project" } @else { "Create project" }
            }
        }
    }
}

fn list_fragment(page: &Page<Project>, request: &PageRequest) -> Markup {
    html! {
        div id="list" {
            div class="card shadow-sm" {
                div class="table-responsive" {
                    table class="table table-striped align-middle mb-0" {
                        thead {
                            tr {
                                th { "ID" }
                                th { "Name" }
                                th { "Manager" }
                                th { "Start" }
                                th { "Deadline" }
                                th class="text-end" { "Actions" }
                            }
                        }
                        tbody {
                            @if page.items.is_empty() {
                                tr { td colspan="6" class="text-secondary text-center py-4" { "No projects." } }
                            }
                            @for project in &page.items {
                                tr {
                                    td { (project.id.unwrap_or_default()) }
                                    td { (project.name) }
                                    td {
                                        @if let Some(manager) = &project.manager.value {
                                            (manager.first_name) " " (manager.second_name)
                                        } @else {
                                            (project.manager.id())
                                        }
                                    }
                                    td { (fmt_dt_opt(project.start_time)) }
                                    td { (fmt_dt_opt(project.deadline)) }
                                    td class="text-end" {
                                        a class="btn btn-sm btn-outline-secondary"
                                            href=(format!("/projects/{}", project.id.unwrap_or_default())) { "View" }
                                        a class="btn btn-sm btn-outline-secondary ms-1"
                                            href=(format!("/projects/{}/edit", project.id.unwrap_or_default())) { "Edit" }
                                        button class="btn btn-sm btn-outline-danger ms-1"
                                            hx-delete=(format!("/projects/{}", project.id.unwrap_or_default()))
                                            hx-confirm="Delete this project?"
                                            hx-target="body" hx-swap="outerHTML" { "Delete" }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            (layout::pagination(
                "/projects",
                request.limit,
                (page.items.len() as i64 == request.limit).then(|| page.next_request.offset),
            ))
        }
    }
}

async fn fetch_projects(
    uow: &mut SqlxUnitOfWork,
    actor_id: i32,
    request: PageRequest,
) -> WebResult<Page<Project>> {
    let mut repo = <SqlxUnitOfWork as HasRepository<ProjectServiceRepository>>::repo(uow);
    Ok(repo.get_list(actor_id, request).await?)
}

pub async fn list(
    mut uow: SqlxUnitOfWork,
    headers: HeaderMap,
    user: UserId,
    Query(query): Query<ListQuery>,
) -> WebResult<Response> {
    let request = page_request(query.limit, query.offset);
    let page = fetch_projects(&mut uow, user.0, request.clone()).await?;
    uow.commit().await?;

    let full = layout::page(
        "Projects",
        user.0,
        "/projects",
        html! {
            (layout::page_header(
                "Projects",
                Some("Projects, managers and membership."),
                Some(html! { a class="btn btn-primary btn-sm" href="/projects/new" { "New project" } }),
            ))
            (list_fragment(&page, &request))
        },
    );
    Ok(respond(&headers, full, list_fragment(&page, &request)))
}

pub async fn new() -> Markup {
    layout::simple_page(
        "New project",
        html! {
            div class="card shadow-sm" {
                div class="card-body p-4" {
                    h1 class="h4 mb-3" { "New project" }
                    (project_form("/projects", None))
                    a class="btn btn-link btn-sm px-0 mt-3" href="/projects" { "Back to projects" }
                }
            }
        },
    )
}

pub async fn create(
    mut uow: SqlxUnitOfWork,
    _headers: HeaderMap,
    user: UserId,
    Form(form): Form<ProjectForm>,
) -> WebResult<Response> {
    let manager_id = form
        .manager_id
        .trim()
        .parse::<i32>()
        .map_err(|_| bad_request("manager_id must be a number"))?;
    let start = parse_dt(&form.start_time)
        .ok_or_else(|| bad_request("start_time must be a date and time"))?;
    let deadline =
        parse_dt(&form.deadline).ok_or_else(|| bad_request("deadline must be a date and time"))?;

    let project = {
        let mut repo = <SqlxUnitOfWork as HasRepository<ProjectServiceRepository>>::repo(&mut uow);
        repo.create_project(
            user.0,
            CreateProjectDto {
                manager_id,
                name: form.name.trim().to_string(),
                description: form.description.unwrap_or_default(),
                start_time: start.and_utc(),
                deadline: deadline.and_utc(),
            },
        )
        .await?
    };
    uow.commit().await?;
    Ok(crate::web::redirect(&format!(
        "/projects/{}",
        project.id.unwrap_or_default()
    )))
}

pub async fn view(mut uow: SqlxUnitOfWork, user: UserId, Path(id): Path<i32>) -> WebResult<Markup> {
    let request = PageRequest {
        limit: 20,
        offset: 0,
    };
    let (project, members, tasks, users) = {
        let mut repo = <SqlxUnitOfWork as HasRepository<ProjectServiceRepository>>::repo(&mut uow);
        let project = repo.get_by_id(user.0, id).await?;
        tracing::debug!(?project);
        let members = repo.members(user.0, id).await?;
        let tasks = repo.project_tasks(user.0, id, request.clone()).await?;
        drop(repo);

        let mut users_repo =
            <SqlxUnitOfWork as HasRepository<UserServiceRepository>>::repo(&mut uow);
        let users = users_repo
            .fetch_list(
                user.0,
                PageRequest {
                    limit: 200,
                    offset: 0,
                },
            )
            .await?
            .items;
        (project, members, tasks, users)
    };
    uow.commit().await?;

    Ok(layout::page(
        "Project",
        user.0,
        "/projects",
        html! {
            (layout::page_header(
                project.name.as_str(),
                Some("Project details, members and tasks."),
                Some(html! {
                    div class="d-flex gap-2" {
                        a class="btn btn-outline-secondary btn-sm" href=(format!("/projects/{id}/edit")) { "Edit" }
                        button class="btn btn-outline-danger btn-sm"
                            hx-delete=(format!("/projects/{id}"))
                            hx-confirm="Delete this project?"
                            hx-target="body" hx-swap="outerHTML" { "Delete" }
                    }
                }),
            ))
            div class="row g-3" {
                div class="col-lg-5" {
                    div class="card shadow-sm" {
                        div class="card-body" {
                            dl class="row mb-0" {
                                dt class="col-sm-4" { "ID" }
                                dd class="col-sm-8" { (project.id.unwrap_or_default()) }
                                dt class="col-sm-4" { "Manager" }
                                dd class="col-sm-8" {
                                    @if let Some(manager) = &project.manager.value {
                                        (manager.first_name) " " (manager.second_name)
                                    } @else { (project.manager.id()) }
                                }
                                dt class="col-sm-4" { "Start" }
                                dd class="col-sm-8" { (fmt_dt_opt(project.start_time)) }
                                dt class="col-sm-4" { "Deadline" }
                                dd class="col-sm-8" { (fmt_dt_opt(project.deadline)) }
                                dt class="col-sm-4" { "Description" }
                                dd class="col-sm-8" {
                                    @if let Some(description) = &project.description { (description) }
                                    @else { span class="text-secondary" { "—" } }
                                }
                            }
                        }
                    }
                }
                div class="col-lg-7" {
                    div class="card shadow-sm" {
                        div class="card-header" { "Members" }
                        div class="card-body" {
                            (members_fragment(id, &members))
                            form method="post" action=(format!("/projects/{id}/members"))
                                hx-post=(format!("/projects/{id}/members"))
                                hx-target="#members" hx-swap="outerHTML" class="row g-2 mt-2" {
                                div class="col-md-6" {
                                    label class="form-label small" { "User" }
                                    select class="form-select form-select-sm" name="member_id" required="" {
                                        @for candidate in &users {
                                            option value=(candidate.id.unwrap_or_default()) {
                                                (candidate.username) " (#" (candidate.id.unwrap_or_default()) ")"
                                            }
                                        }
                                    }
                                }
                                div class="col-md-3" {
                                    label class="form-label small" { "Role" }
                                    select class="form-select form-select-sm" name="role" {
                                        option value="worker" { "worker" }
                                        option value="observer" { "observer" }
                                        option value="manager" { "manager" }
                                    }
                                }
                                div class="col-md-3 d-flex align-items-end" {
                                    button class="btn btn-primary btn-sm w-100" type="submit" { "Add member" }
                                }
                            }
                        }
                    }
                }
            }
            div class="card shadow-sm mt-3" {
                div class="card-header d-flex justify-content-between align-items-center" {
                    span { "Tasks" }
                    a class="btn btn-sm btn-outline-primary" href=(format!("/tasks/new?project_id={id}")) { "New task" }
                }
                (tasks_table(&tasks))
            }
        },
    ))
}

fn members_fragment(project_id: i32, members: &[(ProjectRole, User)]) -> Markup {
    html! {
        div id="members" {
            @if members.is_empty() {
                p class="text-secondary small mb-0" { "No members yet." }
            } @else {
                div class="table-responsive" {
                    table class="table table-sm align-middle mb-0" {
                        thead { tr { th { "User" } th { "Role" } th class="text-end" { "Actions" } } }
                        tbody {
                            @for (role, member) in members {
                                tr {
                                    td {
                                        (member.first_name) " " (member.second_name)
                                        div class="small text-secondary" { (member.username) }
                                    }
                                    td { span class="badge text-bg-secondary" { (role_name(*role)) } }
                                    td class="text-end" {
                                        button class="btn btn-sm btn-outline-danger"
                                            hx-delete=(format!("/projects/{project_id}/members/{}", member.id.unwrap_or_default()))
                                            hx-target="#members" hx-swap="outerHTML"
                                            hx-confirm="Remove this member?" { "Remove" }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn tasks_table(page: &Page<Task>) -> Markup {
    html! {
        div class="table-responsive" {
            table class="table table-striped align-middle mb-0" {
                thead {
                    tr {
                        th { "ID" }
                        th { "Name" }
                        th { "Status" }
                        th { "Assignee" }
                        th { "Deadline" }
                    }
                }
                tbody {
                    @if page.items.is_empty() {
                        tr { td colspan="5" class="text-secondary text-center py-4" { "No tasks." } }
                    }
                    @for task in &page.items {
                        tr {
                            td { a href=(format!("/tasks/{}", task.id.unwrap_or_default())) { (task.id.unwrap_or_default()) } }
                            td { (task.name) }
                            td {
                                @if let Some(status) = &task.status.value {
                                    (status.name)
                                } @else { (task.status.id()) }
                            }
                            td {
                                @if let Some(assignee) = &task.assignee.value {
                                    (assignee.first_name) " " (assignee.second_name)
                                } @else { (task.assignee.id()) }
                            }
                            td { (task.deadline.format("%Y-%m-%d %H:%M")) }
                        }
                    }
                }
            }
        }
    }
}

pub async fn edit(mut uow: SqlxUnitOfWork, user: UserId, Path(id): Path<i32>) -> WebResult<Markup> {
    let project = {
        let mut repo = <SqlxUnitOfWork as HasRepository<ProjectServiceRepository>>::repo(&mut uow);
        repo.get_by_id(user.0, id).await?
    };
    uow.commit().await?;
    Ok(layout::page(
        "Edit project",
        user.0,
        "/projects",
        html! {
            (layout::page_header("Edit project", None, None))
            div class="card shadow-sm" {
                div class="card-body" {
                    (project_form(&format!("/projects/{id}"), Some(&project)))
                    a class="btn btn-link btn-sm px-0 mt-3" href="/projects" { "Back to projects" }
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
    Form(form): Form<ProjectForm>,
) -> WebResult<Response> {
    let manager_id = form
        .manager_id
        .trim()
        .parse::<i32>()
        .map_err(|_| bad_request("manager_id must be a number"))?;
    let start = parse_dt(&form.start_time)
        .ok_or_else(|| bad_request("start_time must be a date and time"))?;
    let deadline =
        parse_dt(&form.deadline).ok_or_else(|| bad_request("deadline must be a date and time"))?;

    {
        let mut repo = <SqlxUnitOfWork as HasRepository<ProjectServiceRepository>>::repo(&mut uow);
        repo.update_project(
            user.0,
            id,
            UpdateProjectDto {
                manager_id: Some(manager_id),
                name: Some(form.name.trim().to_string()),
                description: form.description,
                start_time: Some(start.and_utc()),
                deadline: Some(deadline.and_utc()),
            },
        )
        .await?;
    }
    uow.commit().await?;
    Ok(crate::web::htmx_redirect(
        &headers,
        &format!("/projects/{id}"),
    ))
}

pub async fn add_member(
    mut uow: SqlxUnitOfWork,
    _headers: HeaderMap,
    user: UserId,
    Path(id): Path<i32>,
    Form(form): Form<MemberForm>,
) -> WebResult<Response> {
    let member_id = form
        .member_id
        .trim()
        .parse::<i32>()
        .map_err(|_| bad_request("member_id must be a number"))?;
    let members = {
        let mut repo = <SqlxUnitOfWork as HasRepository<ProjectServiceRepository>>::repo(&mut uow);
        repo.add_member(
            user.0,
            id,
            AddMemberDro {
                member_id,
                role: parse_role(&form.role),
            },
        )
        .await?;
        repo.members(user.0, id).await?
    };
    uow.commit().await?;
    Ok(members_fragment(id, &members).into_response())
}

pub async fn remove_member(
    mut uow: SqlxUnitOfWork,
    _headers: HeaderMap,
    user: UserId,
    Path((id, member_id)): Path<(i32, i32)>,
) -> WebResult<Response> {
    let members = {
        let mut repo = <SqlxUnitOfWork as HasRepository<ProjectServiceRepository>>::repo(&mut uow);
        repo.remove_member(
            user.0,
            crate::features::project::RemoveMemberDto {
                project_id: id,
                user_id: member_id,
            },
        )
        .await?;
        repo.members(user.0, id).await?
    };
    uow.commit().await?;
    Ok(members_fragment(id, &members).into_response())
}

pub async fn delete(
    mut uow: SqlxUnitOfWork,
    headers: HeaderMap,
    user: UserId,
    Path(id): Path<i32>,
) -> WebResult<Response> {
    {
        let mut repo = <SqlxUnitOfWork as HasRepository<ProjectServiceRepository>>::repo(&mut uow);
        repo.delete_project(user.0, id).await?;
    }
    uow.commit().await?;
    Ok(crate::web::htmx_redirect(&headers, "/projects"))
}
