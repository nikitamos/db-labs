use axum::{
    Form,
    extract::{Path, Query},
    http::{HeaderMap, StatusCode},
    response::Response,
};
use maud::{Markup, html};
use serde::Deserialize;

use crate::entities::{PageRequest, task::Task};
use crate::features::auth::UserId;
use crate::features::discussion::{
    CreateDiscussionDto, UpdateDiscussionDto,
    service::{
        DiscussionEntry, DiscussionService, DiscussionServiceRepository,
    },
};
use crate::features::task::service::{TaskService, TaskServiceRepository};
use crate::uow::{HasRepository, SqlxUnitOfWork, UnitOfWork};
use crate::web::{
    errors::{WebError, WebResult},
    htmx_redirect, is_htmx, layout, page_request, respond,
};

#[derive(Debug, Default, Deserialize)]
pub struct ListQuery {
    pub limit: Option<i64>,
    pub offset: Option<i32>,
}

#[derive(Debug, Deserialize)]
pub struct DiscussionForm {
    pub task_id: String,
    pub title: String,
    pub body: String,
}

#[derive(Debug, Deserialize)]
pub struct ReplyForm {
    pub title: String,
    pub body: String,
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

fn task_options(tasks: &[Task]) -> Markup {
    html! {
        @for task in tasks {
            option value=(task.id.unwrap_or_default()) {
                "#" (task.id.unwrap_or_default()) " " (task.name)
            }
        }
    }
}

async fn load_tasks(uow: &mut SqlxUnitOfWork, actor_id: i32) -> WebResult<Vec<Task>> {
    let mut repo = <SqlxUnitOfWork as HasRepository<TaskServiceRepository>>::repo(uow);
    Ok(repo
        .get_list(
            actor_id,
            PageRequest {
                limit: 200,
                offset: 0,
            },
        )
        .await?
        .items)
}

fn entry_card(entry: &DiscussionEntry, link: bool) -> Markup {
    html! {
        div class="card shadow-sm mb-2" {
            div class="card-body" {
                div class="d-flex justify-content-between align-items-start gap-2" {
                    div {
                        h2 class="h6 mb-1" {
                            @if link {
                                a href=(format!("/discussions/{}", entry.id)) { (entry.title) }
                            } @else {
                                (entry.title)
                            }
                        }
                        div class="small text-secondary" {
                            @if let Some(author) = &entry.author_name { (author) }
                            @else { "unknown author" }
                            @if let Some(task_name) = &entry.task_name {
                                " · task " (task_name)
                            }
                            @if let Some(created) = entry.created_at {
                                " · " (created.format("%Y-%m-%d %H:%M"))
                            }
                            @if let Some(parent) = entry.parent_id {
                                " · reply to #" (parent)
                            }
                        }
                    }
                    button class="btn btn-sm btn-outline-danger"
                        hx-delete=(format!("/discussions/{}", entry.id))
                        hx-target="#list" hx-swap="outerHTML"
                        hx-confirm="Delete this discussion post?" { "Delete" }
                }
                p class="mb-0 mt-2" { (entry.body) }
            }
        }
    }
}

fn list_fragment(
    entries: &[DiscussionEntry],
    request: &PageRequest,
) -> Markup {
    let has_more = entries.len() as i64 == request.limit;
    let next_offset = entries
        .last()
        .map(|entry| entry.id)
        .filter(|_| has_more);
    html! {
        div id="list" {
            @if entries.is_empty() {
                p class="text-secondary" { "No discussions yet." }
            }
            @for entry in entries {
                (entry_card(entry, true))
            }
            (layout::pagination("/discussions", request.limit, next_offset))
        }
    }
}

pub async fn list(
    mut uow: SqlxUnitOfWork,
    headers: HeaderMap,
    user: UserId,
    Query(query): Query<ListQuery>,
) -> WebResult<Response> {
    let request = page_request(query.limit, query.offset);
    let entries = {
        let mut repo =
            <SqlxUnitOfWork as HasRepository<DiscussionServiceRepository>>::repo(&mut uow);
        repo.get_list(user.0, request.limit, request.offset).await?
    };
    uow.commit().await?;

    let full = layout::page(
        "Discussions",
        user.0,
        "/discussions",
        html! {
            (layout::page_header(
                "Discussions",
                Some("Task discussions and replies."),
                Some(html! { a class="btn btn-primary btn-sm" href="/discussions/new" { "New discussion" } }),
            ))
            (list_fragment(&entries, &request))
        },
    );
    Ok(respond(&headers, full, list_fragment(&entries, &request)))
}

pub async fn new(mut uow: SqlxUnitOfWork, user: UserId) -> WebResult<Markup> {
    let tasks = load_tasks(&mut uow, user.0).await?;
    uow.commit().await?;
    Ok(layout::page(
        "New discussion",
        user.0,
        "/discussions",
        html! {
            (layout::page_header("New discussion", Some("Start a thread on any task."), None))
            div class="card shadow-sm" {
                div class="card-body" {
                    form method="post" action="/discussions" {
                        div class="mb-3" {
                            label class="form-label" { "Task" }
                            select class="form-select" name="task_id" required="" {
                                (task_options(&tasks))
                            }
                        }
                        div class="mb-3" {
                            label class="form-label" { "Title" }
                            input class="form-control" name="title" maxlength="48" required="";
                        }
                        div class="mb-3" {
                            label class="form-label" { "Body" }
                            textarea class="form-control" name="body" rows="5" maxlength="512" required="" {}
                        }
                        button class="btn btn-primary" type="submit" { "Post discussion" }
                    }
                    a class="btn btn-link btn-sm px-0 mt-3" href="/discussions" { "Back to discussions" }
                }
            }
        },
    ))
}

pub async fn create(
    mut uow: SqlxUnitOfWork,
    _headers: HeaderMap,
    user: UserId,
    Form(form): Form<DiscussionForm>,
) -> WebResult<Response> {
    let task_id = parse_number(&form.task_id, "task_id")?;
    let post = {
        let mut repo =
            <SqlxUnitOfWork as HasRepository<DiscussionServiceRepository>>::repo(&mut uow);
        repo.create_post(
            user.0,
            CreateDiscussionDto {
                task_id,
                author_id: user.0,
                title: form.title.trim().to_string(),
                body: form.body.trim().to_string(),
                parent_id: None,
            },
        )
        .await?
    };
    uow.commit().await?;
    Ok(crate::web::redirect(&format!(
        "/discussions/{}",
        post.id.unwrap_or_default()
    )))
}

pub async fn view(
    mut uow: SqlxUnitOfWork,
    user: UserId,
    Path(id): Path<i32>,
) -> WebResult<Markup> {
    let (post, replies) = {
        let mut repo =
            <SqlxUnitOfWork as HasRepository<DiscussionServiceRepository>>::repo(&mut uow);
        let post = repo.get_by_id(user.0, id).await?;
        let replies = repo.get_replies(user.0, id).await?;
        (post, replies)
    };
    uow.commit().await?;

    let author = post
        .author
        .value
        .as_ref()
        .map(|author| format!("{} {}", author.first_name, author.second_name))
        .unwrap_or_else(|| "unknown author".to_string());
    let task_name = post
        .task
        .value
        .as_ref()
        .map(|task| task.name.clone())
        .unwrap_or_else(|| format!("#{}", post.task.id()));

    Ok(layout::page(
        "Discussion",
        user.0,
        "/discussions",
        html! {
            (layout::page_header(
                post.title.as_str(),
                Some(&format!("{author} · task {task_name}")),
                Some(html! {
                    div class="d-flex gap-2" {
                        a class="btn btn-outline-secondary btn-sm"
                            href=(format!("/discussions/{id}/edit")) { "Edit" }
                        button class="btn btn-outline-danger btn-sm"
                            hx-delete=(format!("/discussions/{id}"))
                            hx-confirm="Delete this discussion post?"
                            hx-target="body" hx-swap="outerHTML" { "Delete" }
                    }
                }),
            ))
            div class="card shadow-sm" {
                div class="card-body" {
                    p class="mb-0" { (post.body) }
                }
            }
            h2 class="h5 mt-4" { "Replies" }
            @if replies.is_empty() {
                p class="text-secondary" { "No replies yet." }
            }
            @for reply in &replies {
                (entry_card(reply, true))
            }
            div class="card shadow-sm mt-3" {
                div class="card-header" { "Reply" }
                div class="card-body" {
                    form method="post" action=(format!("/discussions/{id}/reply")) {
                        div class="mb-3" {
                            label class="form-label" { "Title" }
                            input class="form-control" name="title" maxlength="48"
                                value=(format!("Re: {}", post.title)) required="";
                        }
                        div class="mb-3" {
                            label class="form-label" { "Body" }
                            textarea class="form-control" name="body" rows="4"
                                maxlength="512" required="" {}
                        }
                        button class="btn btn-primary" type="submit" { "Post reply" }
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
    let post = {
        let mut repo =
            <SqlxUnitOfWork as HasRepository<DiscussionServiceRepository>>::repo(&mut uow);
        repo.get_by_id(user.0, id).await?
    };
    uow.commit().await?;
    Ok(layout::page(
        "Edit discussion",
        user.0,
        "/discussions",
        html! {
            (layout::page_header("Edit discussion", None, None))
            div class="card shadow-sm" {
                div class="card-body" {
                    form method="post" action=(format!("/discussions/{id}")) {
                        div class="mb-3" {
                            label class="form-label" { "Title" }
                            input class="form-control" name="title" maxlength="48"
                                value=(post.title) required="";
                        }
                        div class="mb-3" {
                            label class="form-label" { "Body" }
                            textarea class="form-control" name="body" rows="5"
                                maxlength="512" required="" { (post.body) }
                        }
                        button class="btn btn-primary" type="submit" { "Save" }
                    }
                    a class="btn btn-link btn-sm px-0 mt-3" href=(format!("/discussions/{id}")) { "Back" }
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
    Form(form): Form<ReplyForm>,
) -> WebResult<Response> {
    {
        let mut repo =
            <SqlxUnitOfWork as HasRepository<DiscussionServiceRepository>>::repo(&mut uow);
        repo.update_post(
            user.0,
            id,
            UpdateDiscussionDto {
                title: Some(form.title.trim().to_string()),
                body: Some(form.body.trim().to_string()),
            },
        )
        .await?;
    }
    uow.commit().await?;
    Ok(htmx_redirect(&headers, &format!("/discussions/{id}")))
}

pub async fn reply(
    mut uow: SqlxUnitOfWork,
    headers: HeaderMap,
    user: UserId,
    Path(id): Path<i32>,
    Form(form): Form<ReplyForm>,
) -> WebResult<Response> {
    {
        let mut repo =
            <SqlxUnitOfWork as HasRepository<DiscussionServiceRepository>>::repo(&mut uow);
        let parent = repo.get_by_id(user.0, id).await?;
        let task_id = parent.task.id();
        repo.create_post(
            user.0,
            CreateDiscussionDto {
                task_id,
                author_id: user.0,
                title: form.title.trim().to_string(),
                body: form.body.trim().to_string(),
                parent_id: Some(id),
            },
        )
        .await?;
    }
    uow.commit().await?;
    Ok(htmx_redirect(&headers, &format!("/discussions/{id}")))
}

pub async fn delete(
    mut uow: SqlxUnitOfWork,
    headers: HeaderMap,
    user: UserId,
    Path(id): Path<i32>,
) -> WebResult<Response> {
    {
        let mut repo =
            <SqlxUnitOfWork as HasRepository<DiscussionServiceRepository>>::repo(&mut uow);
        repo.delete_post(user.0, id).await?;
    }
    uow.commit().await?;
    Ok(htmx_redirect(&headers, "/discussions"))
}

#[allow(dead_code)]
fn _unused(_: &HeaderMap) {
    let _ = is_htmx;
}
