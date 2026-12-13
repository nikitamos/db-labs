use axum::{
    Form,
    extract::{Path, Query},
    http::HeaderMap,
    response::{IntoResponse, Response},
};
use maud::{Markup, html};
use serde::Deserialize;

use crate::entities::{Page, PageRequest, category::Category};
use crate::features::auth::UserId;
use crate::features::category::{
    CreateCategoryDto, UpdateCategoryDto,
    service::{CategoryService, CategoryServiceRepository},
};
use crate::uow::{HasRepository, SqlxUnitOfWork, UnitOfWork};
use crate::web::{errors::WebResult, hex_color, is_htmx, layout, page_request, respond};

#[derive(Debug, Default, Deserialize)]
pub struct ListQuery {
    pub limit: Option<i64>,
    pub offset: Option<i32>,
}

#[derive(Debug, Deserialize)]
pub struct CategoryForm {
    pub name: String,
    pub badge_color: String,
    pub urgency: String,
}

fn parse_color(value: &str) -> i32 {
    let value = value.trim().trim_start_matches('#');
    i32::from_str_radix(value, 16).unwrap_or(0) & 0x00ff_ffff
}

fn form_fields(category: Option<&Category>) -> Markup {
    let (name, color, urgency) = match category {
        Some(category) => (
            category.name.clone(),
            hex_color(category.badge_color),
            category.urgency,
        ),
        None => (String::new(), "#6c757d".to_string(), 1),
    };
    html! {
        div class="row g-2 align-items-end" {
            div class="col-md-4" {
                label class="form-label small" { "Name" }
                input class="form-control form-control-sm" name="name" value=(name) required="";
            }
            div class="col-md-2" {
                label class="form-label small" { "Badge colour" }
                input class="form-control form-control-sm form-control-color" type="color"
                    name="badge_color" value=(color);
            }
            div class="col-md-2" {
                label class="form-label small" { "Urgency" }
                input class="form-control form-control-sm" type="number" min="1" max="10"
                    name="urgency" value=(urgency) required="";
            }
            div class="col-md-4 d-flex gap-2 align-items-center" {
                button class="btn btn-primary btn-sm" type="submit" {
                    @if category.is_some() { "Save" } @else { "Create category" }
                    (layout::spinner())
                }
            }
        }
    }
}

fn category_form(action: &str, category: Option<&Category>, htmx: bool) -> Markup {
    if htmx {
        html! {
            form method="post" action=(action) hx-post=(action) hx-target="#list"
                hx-swap="outerHTML" hx-indicator="#category-spinner" {
                (form_fields(category))
            }
        }
    } else {
        html! {
            form method="post" action=(action) { (form_fields(category)) }
        }
    }
}

fn list_fragment(page: &Page<Category>, request: &PageRequest) -> Markup {
    html! {
        div id="list" {
            div class="card shadow-sm" {
                div class="table-responsive" {
                    table class="table table-striped align-middle mb-0" {
                        thead {
                            tr {
                                th { "ID" }
                                th { "Name" }
                                th { "Badge" }
                                th { "Urgency" }
                                th class="text-end" { "Actions" }
                            }
                        }
                        tbody {
                            @if page.items.is_empty() {
                                tr { td colspan="5" class="text-secondary text-center py-4" { "No categories." } }
                            }
                            @for category in &page.items {
                                tr {
                                    td { (category.id.unwrap_or_default()) }
                                    td { (category.name) }
                                    td {
                                        span class="badge"
                                            style=(format!("background-color:{}", hex_color(category.badge_color))) {
                                            (hex_color(category.badge_color))
                                        }
                                    }
                                    td { (category.urgency) }
                                    td class="text-end" {
                                        a class="btn btn-sm btn-outline-secondary"
                                            href=(format!("/categories/{}/edit", category.id.unwrap_or_default())) { "Edit" }
                                        button class="btn btn-sm btn-outline-danger ms-1"
                                            hx-delete=(format!("/categories/{}", category.id.unwrap_or_default()))
                                            hx-target="#list" hx-swap="outerHTML"
                                            hx-confirm="Delete this category?" { "Delete" }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            (layout::pagination(
                "/categories",
                request.limit,
                (page.items.len() as i64 == request.limit).then(|| page.next_request.offset),
            ))
        }
    }
}

async fn fetch_categories(
    uow: &mut SqlxUnitOfWork,
    actor_id: i32,
    request: PageRequest,
) -> WebResult<Page<Category>> {
    let mut repo = <SqlxUnitOfWork as HasRepository<CategoryServiceRepository>>::repo(uow);
    Ok(repo.get_list(actor_id, request).await?)
}

pub async fn list(
    mut uow: SqlxUnitOfWork,
    headers: HeaderMap,
    user: UserId,
    Query(query): Query<ListQuery>,
) -> WebResult<Response> {
    let request = page_request(query.limit, query.offset);
    let page = fetch_categories(&mut uow, user.0, request.clone()).await?;
    uow.commit().await?;

    let full = layout::page(
        "Categories",
        user.0,
        "/categories",
        html! {
            (layout::page_header(
                "Categories",
                Some("Task categories and their urgency."),
                Some(html! { a class="btn btn-outline-secondary btn-sm" href="/categories/new" { "Full form" } }),
            ))
            div class="card shadow-sm mb-3" {
                div class="card-body" { (category_form("/categories", None, true)) }
            }
            (list_fragment(&page, &request))
        },
    );
    Ok(respond(&headers, full, list_fragment(&page, &request)))
}

pub async fn new() -> Markup {
    layout::simple_page(
        "New category",
        html! {
            div class="card shadow-sm" {
                div class="card-body p-4" {
                    h1 class="h4 mb-3" { "New category" }
                    (category_form("/categories", None, false))
                    a class="btn btn-link btn-sm px-0 mt-3" href="/categories" { "Back to categories" }
                }
            }
        },
    )
}

pub async fn create(
    mut uow: SqlxUnitOfWork,
    headers: HeaderMap,
    user: UserId,
    Form(form): Form<CategoryForm>,
) -> WebResult<Response> {
    let dto = CreateCategoryDto {
        name: form.name.trim().to_string(),
        badge_color: parse_color(&form.badge_color),
        urgency: form.urgency.trim().parse().unwrap_or(1),
    };
    {
        let mut repo = <SqlxUnitOfWork as HasRepository<CategoryServiceRepository>>::repo(&mut uow);
        repo.create_category(user.0, dto).await?;
    }
    let request = PageRequest {
        limit: 20,
        offset: 0,
    };
    let page = fetch_categories(&mut uow, user.0, request.clone()).await?;
    uow.commit().await?;

    if is_htmx(&headers) {
        Ok(list_fragment(&page, &request).into_response())
    } else {
        Ok(crate::web::redirect("/categories"))
    }
}

pub async fn edit(
    mut uow: SqlxUnitOfWork,
    user: UserId,
    Path(id): Path<i32>,
) -> WebResult<Markup> {
    let category = {
        let mut repo = <SqlxUnitOfWork as HasRepository<CategoryServiceRepository>>::repo(&mut uow);
        repo.get_by_id(user.0, id).await?
    };
    uow.commit().await?;
    Ok(layout::page(
        "Edit category",
        user.0,
        "/categories",
        html! {
            (layout::page_header("Edit category", None, None))
            div class="card shadow-sm" {
                div class="card-body" {
                    (category_form(&format!("/categories/{id}"), Some(&category), false))
                    a class="btn btn-link btn-sm px-0 mt-3" href="/categories" { "Back to categories" }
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
    Form(form): Form<CategoryForm>,
) -> WebResult<Response> {
    let dto = UpdateCategoryDto {
        name: Some(form.name.trim().to_string()),
        badge_color: Some(parse_color(&form.badge_color)),
        urgency: Some(form.urgency.trim().parse().unwrap_or(1)),
    };
    {
        let mut repo = <SqlxUnitOfWork as HasRepository<CategoryServiceRepository>>::repo(&mut uow);
        repo.update_category(user.0, id, dto).await?;
    }
    uow.commit().await?;
    Ok(crate::web::htmx_redirect(&headers, "/categories"))
}

pub async fn delete(
    mut uow: SqlxUnitOfWork,
    headers: HeaderMap,
    user: UserId,
    Path(id): Path<i32>,
) -> WebResult<Response> {
    {
        let mut repo = <SqlxUnitOfWork as HasRepository<CategoryServiceRepository>>::repo(&mut uow);
        repo.delete_category(user.0, id).await?;
    }
    let request = PageRequest {
        limit: 20,
        offset: 0,
    };
    let page = fetch_categories(&mut uow, user.0, request.clone()).await?;
    uow.commit().await?;

    if is_htmx(&headers) {
        Ok(list_fragment(&page, &request).into_response())
    } else {
        Ok(crate::web::redirect("/categories"))
    }
}
