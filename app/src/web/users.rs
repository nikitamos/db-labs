use axum::{
    Form,
    extract::{Path, Query},
    http::HeaderMap,
    response::{IntoResponse, Response},
};
use maud::{Markup, html};
use serde::Deserialize;

use crate::entities::{Page, PageRequest, user::User};
use crate::features::auth::{
    SignupDto,
    service::{AuthService, AuthServiceRepository},
};
use crate::features::auth::UserId;
use crate::features::user::{
    UpdateUserDto,
    service::{UserService, UserServiceRepository},
};
use crate::uow::{HasRepository, SqlxUnitOfWork, UnitOfWork};
use crate::web::{errors::WebResult, is_htmx, layout, page_request, respond};

#[derive(Debug, Default, Deserialize)]
pub struct ListQuery {
    pub limit: Option<i64>,
    pub offset: Option<i32>,
}

#[derive(Debug, Deserialize)]
pub struct CreateUserForm {
    pub username: String,
    pub email: String,
    pub password: String,
    pub first_name: String,
    pub second_name: String,
    pub bio: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct UserForm {
    pub first_name: String,
    pub second_name: String,
    pub bio: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct RoleForm {
    pub role: String,
}

fn list_fragment(page: &Page<User>, request: &PageRequest) -> Markup {
    html! {
        div id="list" {
            div class="card shadow-sm" {
                div class="table-responsive" {
                    table class="table table-striped align-middle mb-0" {
                        thead {
                            tr {
                                th { "ID" }
                                th { "Username" }
                                th { "Email" }
                                th { "Name" }
                                th class="text-end" { "Actions" }
                            }
                        }
                        tbody {
                            @if page.items.is_empty() {
                                tr { td colspan="5" class="text-secondary text-center py-4" { "No users." } }
                            }
                            @for user in &page.items {
                                tr {
                                    td { (user.id.unwrap_or_default()) }
                                    td { (user.username) }
                                    td { (user.email) }
                                    td { (user.first_name) " " (user.second_name) }
                                    td class="text-end" {
                                        a class="btn btn-sm btn-outline-secondary"
                                            href=(format!("/users/{}", user.id.unwrap_or_default())) { "View" }
                                        a class="btn btn-sm btn-outline-secondary ms-1"
                                            href=(format!("/users/{}/edit", user.id.unwrap_or_default())) { "Edit" }
                                        button class="btn btn-sm btn-outline-danger ms-1"
                                            hx-delete=(format!("/users/{}", user.id.unwrap_or_default()))
                                            hx-target="#list" hx-swap="outerHTML"
                                            hx-confirm="Delete this user?" { "Delete" }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            (layout::pagination(
                "/users",
                request.limit,
                (page.items.len() as i64 == request.limit).then(|| page.next_request.offset),
            ))
        }
    }
}

async fn fetch_users(
    uow: &mut SqlxUnitOfWork,
    actor_id: i32,
    request: PageRequest,
) -> WebResult<Page<User>> {
    let mut repo = <SqlxUnitOfWork as HasRepository<UserServiceRepository>>::repo(uow);
    Ok(repo.fetch_list(actor_id, request).await?)
}

fn create_form() -> Markup {
    html! {
        form method="post" action="/users" hx-post="/users" hx-target="#list"
            hx-swap="outerHTML" hx-indicator="#user-spinner" {
            div class="row g-2" {
                div class="col-md-4" {
                    label class="form-label small" { "Username" }
                    input class="form-control form-control-sm" name="username" required="";
                }
                div class="col-md-4" {
                    label class="form-label small" { "Email" }
                    input class="form-control form-control-sm" name="email" type="email" required="";
                }
                div class="col-md-4" {
                    label class="form-label small" { "Password" }
                    input class="form-control form-control-sm" name="password" type="password" required="";
                }
                div class="col-md-3" {
                    label class="form-label small" { "First name" }
                    input class="form-control form-control-sm" name="first_name" required="";
                }
                div class="col-md-3" {
                    label class="form-label small" { "Second name" }
                    input class="form-control form-control-sm" name="second_name" required="";
                }
                div class="col-md-6" {
                    label class="form-label small" { "Bio" }
                    input class="form-control form-control-sm" name="bio";
                }
                div class="col-12 d-flex align-items-center gap-2" {
                    button class="btn btn-primary btn-sm" type="submit" {
                        "Create user" (layout::spinner())
                    }
                }
            }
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
    let page = fetch_users(&mut uow, user.0, request.clone()).await?;
    uow.commit().await?;

    let full = layout::page(
        "Users",
        user.0,
        "/users",
        html! {
            (layout::page_header(
                "Users",
                Some("Accounts and role assignments."),
                Some(html! { a class="btn btn-outline-secondary btn-sm" href="/users/new" { "Full form" } }),
            ))
            div class="card shadow-sm mb-3" {
                div class="card-body" { (create_form()) }
            }
            (list_fragment(&page, &request))
        },
    );
    Ok(respond(&headers, full, list_fragment(&page, &request)))
}

pub async fn new() -> Markup {
    layout::simple_page(
        "New user",
        html! {
            div class="card shadow-sm" {
                div class="card-body p-4" {
                    h1 class="h4 mb-3" { "New user" }
                    form method="post" action="/users" {
                        div class="row g-3" {
                            div class="col-md-6" {
                                label class="form-label" { "Username" }
                                input class="form-control" name="username" required="";
                            }
                            div class="col-md-6" {
                                label class="form-label" { "Email" }
                                input class="form-control" name="email" type="email" required="";
                            }
                            div class="col-md-6" {
                                label class="form-label" { "First name" }
                                input class="form-control" name="first_name" required="";
                            }
                            div class="col-md-6" {
                                label class="form-label" { "Second name" }
                                input class="form-control" name="second_name" required="";
                            }
                            div class="col-md-6" {
                                label class="form-label" { "Password" }
                                input class="form-control" name="password" type="password" required="";
                            }
                            div class="col-12" {
                                label class="form-label" { "Bio" }
                                textarea class="form-control" name="bio" rows="3" {}
                            }
                        }
                        button class="btn btn-primary mt-3" type="submit" { "Create user" }
                    }
                    a class="btn btn-link btn-sm px-0 mt-3" href="/users" { "Back to users" }
                }
            }
        },
    )
}

pub async fn create(
    mut uow: SqlxUnitOfWork,
    headers: HeaderMap,
    user: UserId,
    Form(form): Form<CreateUserForm>,
) -> WebResult<Response> {
    {
        let mut repo = <SqlxUnitOfWork as HasRepository<AuthServiceRepository>>::repo(&mut uow);
        repo.signup(SignupDto {
            email: form.email,
            username: form.username,
            password: form.password,
            first_name: form.first_name,
            second_name: form.second_name,
            bio: form.bio.filter(|value| !value.trim().is_empty()),
        })
        .await?;
    }
    let request = PageRequest {
        limit: 20,
        offset: 0,
    };
    let page = fetch_users(&mut uow, user.0, request.clone()).await?;
    uow.commit().await?;

    if is_htmx(&headers) {
        Ok(list_fragment(&page, &request).into_response())
    } else {
        Ok(crate::web::redirect("/users"))
    }
}

pub async fn view(
    mut uow: SqlxUnitOfWork,
    user: UserId,
    Path(id): Path<i32>,
) -> WebResult<Markup> {
    let (target, roles) = {
        let mut repo = <SqlxUnitOfWork as HasRepository<UserServiceRepository>>::repo(&mut uow);
        let target = repo.get_by_id(user.0, id).await?;
        let roles = repo.get_roles(user.0, id).await?;
        (target, roles)
    };
    uow.commit().await?;

    Ok(layout::page(
        "User",
        user.0,
        "/users",
        html! {
            (layout::page_header(
                format!("{} {}", target.first_name, target.second_name).as_str(),
                Some(target.username.as_str()),
                Some(html! {
                    div class="d-flex gap-2" {
                        a class="btn btn-outline-secondary btn-sm" href=(format!("/users/{id}/edit")) { "Edit" }
                        button class="btn btn-outline-danger btn-sm"
                            hx-delete=(format!("/users/{id}"))
                            hx-confirm="Delete this user?"
                            hx-target="body" hx-swap="outerHTML" { "Delete" }
                    }
                }),
            ))
            div class="row g-3" {
                div class="col-lg-8" {
                    div class="card shadow-sm" {
                        div class="card-body" {
                            dl class="row mb-0" {
                                dt class="col-sm-3" { "ID" }
                                dd class="col-sm-9" { (target.id.unwrap_or_default()) }
                                dt class="col-sm-3" { "Username" }
                                dd class="col-sm-9" { (target.username) }
                                dt class="col-sm-3" { "Email" }
                                dd class="col-sm-9" { (target.email) }
                                dt class="col-sm-3" { "Bio" }
                                dd class="col-sm-9" {
                                    @if let Some(bio) = &target.bio { (bio) } @else { span class="text-secondary" { "—" } }
                                }
                            }
                        }
                    }
                }
                div class="col-lg-4" {
                    div class="card shadow-sm" {
                        div class="card-header" { "Roles" }
                        div class="card-body" {
                            @if roles.is_empty() {
                                p class="text-secondary small" { "No roles assigned." }
                            } @else {
                                div class="mb-3 d-flex flex-wrap gap-1" {
                                    @for role in &roles {
                                        span class="badge text-bg-secondary d-inline-flex align-items-center gap-2 py-1 ps-2 pe-1" {
                                            (role)
                                            button type="button"
                                                class="btn-close btn-close-white p-0 m-0"
                                                style="font-size:0.55em;"
                                                aria-label=(format!("Remove role {}", role))
                                                hx-delete=(format!("/users/{id}/role/{}", role))
                                                hx-confirm=(format!("Remove role \"{}\" from this user?", role))
                                                hx-target="body" hx-swap="outerHTML" {}
                                        }
                                    }
                                }
                            }
                            form method="post" action=(format!("/users/{id}/role"))
                                hx-post=(format!("/users/{id}/role")) hx-target="#roles" hx-swap="outerHTML" {
                                label class="form-label small" { "Add role" }
                                div class="input-group input-group-sm" {
                                    select class="form-select" name="role" {
                                        option value="employee" { "employee" }
                                        option value="manager" { "manager" }
                                        option value="admin" { "admin" }
                                    }
                                    button class="btn btn-primary" type="submit" { "Add" }
                                }
                            }
                            div id="roles" class="mt-2 small text-secondary" {
                                "Roles are additive; the database still authorizes every action."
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
    let target = {
        let mut repo = <SqlxUnitOfWork as HasRepository<UserServiceRepository>>::repo(&mut uow);
        repo.get_by_id(user.0, id).await?
    };
    uow.commit().await?;

    Ok(layout::page(
        "Edit user",
        user.0,
        "/users",
        html! {
            (layout::page_header("Edit user", Some("Identity fields are fixed; profile fields can be changed."), None))
            div class="card shadow-sm" {
                div class="card-body" {
                    form method="post" action=(format!("/users/{id}")) {
                        div class="row g-3" {
                            div class="col-md-6" {
                                label class="form-label" { "First name" }
                                input class="form-control" name="first_name" value=(target.first_name) required="";
                            }
                            div class="col-md-6" {
                                label class="form-label" { "Second name" }
                                input class="form-control" name="second_name" value=(target.second_name) required="";
                            }
                            div class="col-12" {
                                label class="form-label" { "Bio" }
                                textarea class="form-control" name="bio" rows="3" {
                                    @if let Some(bio) = &target.bio { (bio) }
                                }
                            }
                        }
                        button class="btn btn-primary mt-3" type="submit" { "Save" }
                    }
                    a class="btn btn-link btn-sm px-0 mt-3" href="/users" { "Back to users" }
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
    Form(form): Form<UserForm>,
) -> WebResult<Response> {
    let dto = UpdateUserDto {
        first_name: Some(form.first_name),
        second_name: Some(form.second_name),
        bio: form.bio.filter(|value| !value.trim().is_empty()),
    };
    {
        let mut repo = <SqlxUnitOfWork as HasRepository<UserServiceRepository>>::repo(&mut uow);
        repo.update(user.0, id, dto).await?;
    }
    uow.commit().await?;
    Ok(crate::web::htmx_redirect(&headers, &format!("/users/{id}")))
}

pub async fn add_role(
    mut uow: SqlxUnitOfWork,
    headers: HeaderMap,
    user: UserId,
    Path(id): Path<i32>,
    Form(form): Form<RoleForm>,
) -> WebResult<Response> {
    {
        let mut repo = <SqlxUnitOfWork as HasRepository<UserServiceRepository>>::repo(&mut uow);
        repo.add_role(user.0, id, form.role).await?;
    }
    uow.commit().await?;
    Ok(crate::web::htmx_redirect(
        &headers,
        &format!("/users/{id}"),
    ))
}

pub async fn remove_role(
    mut uow: SqlxUnitOfWork,
    headers: HeaderMap,
    user: UserId,
    Path((id, role)): Path<(i32, String)>,
) -> WebResult<Response> {
    {
        let mut repo = <SqlxUnitOfWork as HasRepository<UserServiceRepository>>::repo(&mut uow);
        repo.remove_role(user.0, id, role).await?;
    }
    uow.commit().await?;
    Ok(crate::web::htmx_redirect(&headers, &format!("/users/{id}")))
}

pub async fn delete(
    mut uow: SqlxUnitOfWork,
    headers: HeaderMap,
    user: UserId,
    Path(id): Path<i32>,
) -> WebResult<Response> {
    {
        let mut repo = <SqlxUnitOfWork as HasRepository<UserServiceRepository>>::repo(&mut uow);
        repo.delete(user.0, id).await?;
    }
    uow.commit().await?;
    Ok(crate::web::htmx_redirect(&headers, "/users"))
}
