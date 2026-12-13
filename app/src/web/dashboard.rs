use axum::http::HeaderMap;
use maud::{Markup, html};

use crate::entities::PageRequest;
use crate::features::auth::UserId;
use crate::features::status::service::StatusService;
use crate::uow::{HasRepository, SqlxUnitOfWork, UnitOfWork};
use crate::web::{errors::WebResult, layout};

pub async fn index(mut uow: SqlxUnitOfWork, user: UserId) -> WebResult<Markup> {
    let statuses = {
        let mut repo = <SqlxUnitOfWork as HasRepository<
            crate::features::status::service::StatusServiceRepository,
        >>::repo(&mut uow);
        repo.get_list(
            user.0,
            PageRequest {
                limit: 5,
                offset: 0,
            },
        )
        .await?
    };
    uow.commit().await?;

    Ok(layout::page(
        "Dashboard",
        user.0,
        "/",
        html! {
            (layout::page_header(
                "Dashboard",
                Some("Server-rendered front-end for the project management demo."),
                None,
            ))
            div class="row g-3" {
                div class="col-lg-8" {
                    div class="card shadow-sm h-100" {
                        div class="card-header d-flex justify-content-between align-items-center" {
                            span { "Statuses" }
                            a class="btn btn-sm btn-outline-primary" href="/statuses" { "All statuses" }
                        }
                        div class="card-body p-0" {
                            @if statuses.items.is_empty() {
                                p class="text-secondary m-3 mb-0" { "No statuses yet." }
                            } @else {
                                ul class="list-group list-group-flush" {
                                    @for status in &statuses.items {
                                        li class="list-group-item d-flex justify-content-between align-items-center" {
                                            span {
                                                span class="badge me-2"
                                                    style=(format!("background-color:{}", crate::web::hex_color(status.color)))
                                                    { " " }
                                                (status.name)
                                            }
                                            span class="small text-secondary" {
                                                @if status.ready { "ready" } @else if status.pending { "pending" } @else { "open" }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                div class="col-lg-4" {
                    div class="card shadow-sm h-100" {
                        div class="card-body" {
                            h2 class="h5" { "Manage" }
                            p class="text-secondary small" {
                                "Every screen uses HTMX for partial updates and the same request transaction as the API."
                            }
                            div class="d-grid gap-2" {
                                a class="btn btn-outline-primary btn-sm" href="/projects/new" { "New project" }
                                a class="btn btn-outline-primary btn-sm" href="/tasks/new" { "New task" }
                                a class="btn btn-outline-primary btn-sm" href="/discussions/new" { "New discussion" }
                                a class="btn btn-outline-secondary btn-sm" href="/reports-ui" { "Reports" }
                            }
                        }
                    }
                }
            }
        },
    ))
}

pub async fn reports(uow: SqlxUnitOfWork, user: UserId) -> WebResult<Markup> {
    uow.commit().await?;
    Ok(layout::page(
        "Reports",
        user.0,
        "/reports-ui",
        html! {
            (layout::page_header("Reports", Some("Read-only analytical queries."), None))
            div class="card shadow-sm" {
                div class="card-body" {
                    p class="text-secondary" {
                        "Reports run inside the request transaction so the database still sees the authenticated actor."
                    }
                    div class="d-grid gap-2 d-md-flex" {
                        a class="btn btn-primary btn-sm" href="/reports-ui/statuses" { "Status overview" }
                        a class="btn btn-outline-secondary btn-sm" href="/reports/deadline-rank?project_id=1" { "Deadline ranking (JSON)" }
                        a class="btn btn-outline-secondary btn-sm" href="/reports/least-busy?max_tasks=5" { "Least busy (JSON)" }
                        a class="btn btn-outline-secondary btn-sm" href="/reports/search/projects?query=project&threshold=0.1&limit=20&offset=0" { "Search projects (JSON)" }
                    }
                }
            }
        },
    ))
}

pub async fn report_statuses(mut uow: SqlxUnitOfWork, user: UserId) -> WebResult<Markup> {
    let statuses = {
        let mut repo = <SqlxUnitOfWork as HasRepository<
            crate::features::status::service::StatusServiceRepository,
        >>::repo(&mut uow);
        repo.get_list(
            user.0,
            PageRequest {
                limit: 50,
                offset: 0,
            },
        )
        .await?
    };
    uow.commit().await?;

    let content = html! {
        (layout::page_header("Status overview", Some("All statuses visible to your account."), None))
        div class="card shadow-sm" {
            div class="table-responsive" {
                table class="table table-striped mb-0 align-middle" {
                    thead { tr { th { "ID" } th { "Name" } th { "Colour" } th { "Ready" } th { "Pending" } } }
                    tbody {
                        @for status in &statuses.items {
                            tr {
                                td { (status.id.unwrap_or_default()) }
                                td { (status.name) }
                                td {
                                    span class="badge"
                                        style=(format!("background-color:{}", crate::web::hex_color(status.color))) {
                                        (crate::web::hex_color(status.color))
                                    }
                                }
                                td { (status.ready) }
                                td { (status.pending) }
                            }
                        }
                    }
                }
            }
        }
    };
    Ok(layout::page("Status overview", user.0, "/reports-ui", content))
}

/// Small helper kept here so the report page can share the standard response
/// shape if it grows into a fragment-based screen.
#[allow(dead_code)]
pub fn _unused(_: &HeaderMap) {}
