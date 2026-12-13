use axum::{
    Form,
    extract::{Path, Query},
    http::HeaderMap,
    response::{IntoResponse, Response},
};
use maud::{Markup, html};
use serde::Deserialize;

use crate::entities::{Page, PageRequest, status::Status};
use crate::features::auth::UserId;
use crate::features::status::{
    CreateStatusDto, UpdateStatusDto,
    service::{StatusService, StatusServiceRepository},
};
use crate::uow::{HasRepository, SqlxUnitOfWork, UnitOfWork};
use crate::web::{errors::WebResult, hex_color, is_htmx, layout, page_request, respond};

#[derive(Debug, Default, Deserialize)]
pub struct ListQuery {
    pub limit: Option<i64>,
    pub offset: Option<i32>,
}

#[derive(Debug, Deserialize)]
pub struct StatusForm {
    pub name: String,
    pub color: String,
    pub ready: Option<String>,
    pub pending: Option<String>,
}

fn parse_color(value: &str) -> i32 {
    let value = value.trim().trim_start_matches('#');
    i32::from_str_radix(value, 16).unwrap_or(0) & 0x00ff_ffff
}

fn form_values(status: Option<&Status>) -> (String, String, bool, bool) {
    match status {
        Some(status) => (
            status.name.clone(),
            hex_color(status.color),
            status.ready,
            status.pending,
        ),
        None => (String::new(), "#0d6efd".to_string(), false, false),
    }
}

fn form_fields(status: Option<&Status>) -> Markup {
    let (name, color, ready, pending) = form_values(status);
    html! {
        div class="row g-2 align-items-end" {
            div class="col-md-4" {
                label class="form-label small" { "Name" }
                input class="form-control form-control-sm" name="name" value=(name) required="";
            }
            div class="col-md-2" {
                label class="form-label small" { "Colour" }
                input class="form-control form-control-sm form-control-color" type="color"
                    name="color" value=(color);
            }
            div class="col-md-2" {
                div class="form-check form-switch" {
                    input class="form-check-input" type="checkbox" name="ready" id="ready-field"
                        checked?[ready];
                    label class="form-check-label small" for="ready-field" { "Ready" }
                }
                div class="form-check form-switch" {
                    input class="form-check-input" type="checkbox" name="pending" id="pending-field"
                        checked?[pending];
                    label class="form-check-label small" for="pending-field" { "Pending" }
                }
            }
            div class="col-md-4 d-flex gap-2 align-items-center" {
                button class="btn btn-primary btn-sm" type="submit" {
                    @if status.is_some() { "Save" } @else { "Create status" }
                    (layout::spinner())
                }
            }
        }
    }
}

fn status_form(action: &str, status: Option<&Status>, htmx: bool) -> Markup {
    if htmx {
        html! {
            form method="post" action=(action) hx-post=(action) hx-target="#list"
                hx-swap="outerHTML" hx-indicator="#status-spinner" {
                (form_fields(status))
            }
        }
    } else {
        html! {
            form method="post" action=(action) {
                (form_fields(status))
            }
        }
    }
}

fn list_fragment(page: &Page<Status>, request: &PageRequest) -> Markup {
    html! {
        div id="list" {
            div class="card shadow-sm" {
                div class="table-responsive" {
                    table class="table table-striped align-middle mb-0" {
                        thead {
                            tr {
                                th { "ID" }
                                th { "Name" }
                                th { "Colour" }
                                th { "State" }
                                th class="text-end" { "Actions" }
                            }
                        }
                        tbody {
                            @if page.items.is_empty() {
                                tr { td colspan="5" class="text-secondary text-center py-4" { "No statuses." } }
                            }
                            @for status in &page.items {
                                tr {
                                    td { (status.id.unwrap_or_default()) }
                                    td { (status.name) }
                                    td {
                                        span class="badge"
                                            style=(format!("background-color:{}", hex_color(status.color))) {
                                            (hex_color(status.color))
                                        }
                                    }
                                    td {
                                        @if status.ready { span class="badge text-bg-success me-1" { "ready" } }
                                        @if status.pending { span class="badge text-bg-warning" { "pending" } }
                                        @if !status.ready && !status.pending { span class="badge text-bg-secondary" { "open" } }
                                    }
                                    td class="text-end" {
                                        a class="btn btn-sm btn-outline-secondary"
                                            href=(format!("/statuses/{}/edit", status.id.unwrap_or_default())) { "Edit" }
                                        button class="btn btn-sm btn-outline-danger ms-1"
                                            hx-delete=(format!("/statuses/{}", status.id.unwrap_or_default()))
                                            hx-target="#list" hx-swap="outerHTML"
                                            hx-confirm="Delete this status?" { "Delete" }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            (layout::pagination(
                "/statuses",
                request.limit,
                (page.items.len() as i64 == request.limit).then(|| page.next_request.offset),
            ))
        }
    }
}

async fn fetch_statuses(
    uow: &mut SqlxUnitOfWork,
    actor_id: i32,
    request: PageRequest,
) -> WebResult<Page<Status>> {
    let mut repo = <SqlxUnitOfWork as HasRepository<StatusServiceRepository>>::repo(uow);
    Ok(repo.get_list(actor_id, request).await?)
}

pub async fn list(
    mut uow: SqlxUnitOfWork,
    headers: HeaderMap,
    user: UserId,
    Query(query): Query<ListQuery>,
) -> WebResult<Response> {
    let request = page_request(query.limit, query.offset);
    let page = fetch_statuses(&mut uow, user.0, request.clone()).await?;
    uow.commit().await?;

    let full = layout::page(
        "Statuses",
        user.0,
        "/statuses",
        html! {
            (layout::page_header(
                "Statuses",
                Some("Create, edit and delete task statuses."),
                Some(html! { a class="btn btn-outline-secondary btn-sm" href="/statuses/new" { "Full form" } }),
            ))
            div class="card shadow-sm mb-3" {
                div class="card-body" { (status_form("/statuses", None, true)) }
            }
            (list_fragment(&page, &request))
        },
    );
    Ok(respond(&headers, full, list_fragment(&page, &request)))
}

pub async fn new() -> Markup {
    layout::simple_page(
        "New status",
        html! {
            div class="card shadow-sm" {
                div class="card-body p-4" {
                    h1 class="h4 mb-3" { "New status" }
                    (status_form("/statuses", None, false))
                    a class="btn btn-link btn-sm px-0 mt-3" href="/statuses" { "Back to statuses" }
                }
            }
        },
    )
}

pub async fn create(
    mut uow: SqlxUnitOfWork,
    headers: HeaderMap,
    user: UserId,
    Form(form): Form<StatusForm>,
) -> WebResult<Response> {
    let dto = CreateStatusDto {
        name: form.name.trim().to_string(),
        color: parse_color(&form.color),
        ready: form.ready.is_some(),
        pending: form.pending.is_some(),
    };
    {
        let mut repo = <SqlxUnitOfWork as HasRepository<StatusServiceRepository>>::repo(&mut uow);
        repo.create_status(user.0, dto).await?;
    }
    let request = PageRequest {
        limit: 20,
        offset: 0,
    };
    let page = fetch_statuses(&mut uow, user.0, request.clone()).await?;
    uow.commit().await?;

    if is_htmx(&headers) {
        Ok(list_fragment(&page, &request).into_response())
    } else {
        Ok(crate::web::redirect("/statuses"))
    }
}

pub async fn edit(
    mut uow: SqlxUnitOfWork,
    user: UserId,
    Path(id): Path<i32>,
) -> WebResult<Markup> {
    let status = {
        let mut repo = <SqlxUnitOfWork as HasRepository<StatusServiceRepository>>::repo(&mut uow);
        repo.get_by_id(user.0, id).await?
    };
    uow.commit().await?;
    Ok(layout::page(
        "Edit status",
        user.0,
        "/statuses",
        html! {
            (layout::page_header("Edit status", Some("Changes apply to every task using this status."), None))
            div class="card shadow-sm" {
                div class="card-body" {
                    (status_form(&format!("/statuses/{id}"), Some(&status), false))
                    a class="btn btn-link btn-sm px-0 mt-3" href="/statuses" { "Back to statuses" }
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
    Form(form): Form<StatusForm>,
) -> WebResult<Response> {
    let dto = UpdateStatusDto {
        name: Some(form.name.trim().to_string()),
        color: Some(parse_color(&form.color)),
        ready: Some(form.ready.is_some()),
        pending: Some(form.pending.is_some()),
    };
    {
        let mut repo = <SqlxUnitOfWork as HasRepository<StatusServiceRepository>>::repo(&mut uow);
        repo.update_status(user.0, id, dto).await?;
    }
    uow.commit().await?;
    Ok(crate::web::htmx_redirect(&headers, "/statuses"))
}

pub async fn delete(
    mut uow: SqlxUnitOfWork,
    headers: HeaderMap,
    user: UserId,
    Path(id): Path<i32>,
) -> WebResult<Response> {
    {
        let mut repo = <SqlxUnitOfWork as HasRepository<StatusServiceRepository>>::repo(&mut uow);
        repo.delete_status(user.0, id).await?;
    }
    let request = PageRequest {
        limit: 20,
        offset: 0,
    };
    let page = fetch_statuses(&mut uow, user.0, request.clone()).await?;
    uow.commit().await?;

    if is_htmx(&headers) {
        Ok(list_fragment(&page, &request).into_response())
    } else {
        Ok(crate::web::redirect("/statuses"))
    }
}
