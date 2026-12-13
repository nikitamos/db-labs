//! Login, signup and logout pages. These are the only public SSR routes.

use axum::{
    Form,
    extract::Query,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use maud::{Markup, html};
use serde::Deserialize;

use crate::features::auth::{
    SigninDto, SignupDto,
    jwt::AUTH_COOKIE,
    service::{AuthService, AuthServiceRepository},
};
use crate::uow::{HasRepository, SqlxUnitOfWork, UnitOfWork};
use crate::web::{errors, layout, with_cookie};

#[derive(Debug, Default, Deserialize)]
pub struct LoginQuery {
    pub next: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct LoginForm {
    pub identity: String,
    pub password: String,
    pub next: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct SignupForm {
    pub email: String,
    pub username: String,
    pub password: String,
    pub first_name: String,
    pub second_name: String,
    pub bio: Option<String>,
}

fn auth_cookie(token: &str) -> String {
    format!(
        "{AUTH_COOKIE}={token}; HttpOnly; Secure; SameSite=Lax; Path=/; Max-Age=6000"
    )
}

fn clear_cookie() -> String {
    format!("{AUTH_COOKIE}=; HttpOnly; Secure; SameSite=Lax; Path=/; Max-Age=0")
}

fn login_markup(next: &str, error: Option<&str>) -> Markup {
    layout::simple_page(
        "Sign in",
        html! {
            div class="card shadow-sm" {
                div class="card-body p-4" {
                    h1 class="h4 mb-1" { "Sign in" }
                    p class="text-secondary mb-4" { "Use your DMaDBMS account to continue." }
                    @if let Some(error) = error {
                        (layout::alert("danger", error))
                    }
                    form method="post" action="/login" {
                        input type="hidden" name="next" value=(next);
                        div class="mb-3" {
                            label class="form-label" for="identity" { "Username or email" }
                            input class="form-control" id="identity" name="identity"
                                autocomplete="username" required="";
                        }
                        div class="mb-3" {
                            label class="form-label" for="password" { "Password" }
                            input class="form-control" id="password" name="password"
                                type="password" autocomplete="current-password" required="";
                        }
                        button class="btn btn-primary w-100" type="submit" { "Sign in" }
                    }
                    p class="small text-secondary mt-3 mb-0" {
                        "No account? "
                        a href="/signup" { "Create one" }
                    }
                }
            }
        },
    )
}

pub async fn login_page(Query(query): Query<LoginQuery>) -> Markup {
    login_markup(&errors::safe_next(query.next.as_deref()), None)
}

pub async fn login(mut uow: SqlxUnitOfWork, Form(form): Form<LoginForm>) -> Response {
    let next = errors::safe_next(form.next.as_deref());
    let result = {
        let mut repo = <SqlxUnitOfWork as HasRepository<AuthServiceRepository>>::repo(&mut uow);
        repo.login(SigninDto {
            identity: form.identity,
            password: form.password,
        })
        .await
    };

    match result {
        Ok(session) => match uow.commit().await {
            Ok(()) => with_cookie(crate::web::redirect(&next), auth_cookie(&session.access_token)),
            Err(error) => {
                let http: crate::HttpError = error.into();
                (StatusCode::INTERNAL_SERVER_ERROR, login_markup(&next, Some(&http.details)))
                    .into_response()
            }
        },
        Err(error) => {
            let _ = uow.abort().await;
            let http: crate::HttpError = error.into();
            (StatusCode::OK, login_markup(&next, Some(&http.details))).into_response()
        }
    }
}

fn signup_markup(error: Option<&str>) -> Markup {
    layout::simple_page(
        "Create account",
        html! {
            div class="card shadow-sm" {
                div class="card-body p-4" {
                    h1 class="h4 mb-1" { "Create account" }
                    p class="text-secondary mb-4" {
                        "New accounts receive the admin role so the demo is usable immediately."
                    }
                    @if let Some(error) = error {
                        (layout::alert("danger", error))
                    }
                    form method="post" action="/signup" {
                        div class="row g-3" {
                            div class="col-md-6" {
                                label class="form-label" for="username" { "Username" }
                                input class="form-control" id="username" name="username" required="";
                            }
                            div class="col-md-6" {
                                label class="form-label" for="email" { "Email" }
                                input class="form-control" id="email" name="email" type="email" required="";
                            }
                            div class="col-md-6" {
                                label class="form-label" for="first_name" { "First name" }
                                input class="form-control" id="first_name" name="first_name" required="";
                            }
                            div class="col-md-6" {
                                label class="form-label" for="second_name" { "Second name" }
                                input class="form-control" id="second_name" name="second_name" required="";
                            }
                            div class="col-12" {
                                label class="form-label" for="password" { "Password" }
                                input class="form-control" id="password" name="password"
                                    type="password" autocomplete="new-password" required="";
                            }
                            div class="col-12" {
                                label class="form-label" for="bio" { "Bio" }
                                textarea class="form-control" id="bio" name="bio" rows="3" {}
                            }
                        }
                        button class="btn btn-primary w-100 mt-4" type="submit" { "Create account" }
                    }
                    p class="small text-secondary mt-3 mb-0" {
                        "Already registered? "
                        a href="/login" { "Sign in" }
                    }
                }
            }
        },
    )
}

pub async fn signup_page() -> Markup {
    signup_markup(None)
}

pub async fn signup(mut uow: SqlxUnitOfWork, Form(form): Form<SignupForm>) -> Response {
    let result = {
        let mut repo = <SqlxUnitOfWork as HasRepository<AuthServiceRepository>>::repo(&mut uow);
        repo.signup_session(SignupDto {
            email: form.email,
            username: form.username,
            password: form.password,
            first_name: form.first_name,
            second_name: form.second_name,
            bio: form.bio.filter(|value| !value.trim().is_empty()),
        })
        .await
    };

    match result {
        Ok(session) => match uow.commit().await {
            Ok(()) => with_cookie(crate::web::redirect("/"), auth_cookie(&session.access_token)),
            Err(error) => {
                let http: crate::HttpError = error.into();
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    signup_markup(Some(&http.details)),
                )
                    .into_response()
            }
        },
        Err(error) => {
            let _ = uow.abort().await;
            let http: crate::HttpError = error.into();
            (StatusCode::OK, signup_markup(Some(&http.details))).into_response()
        }
    }
}

pub async fn logout() -> Response {
    with_cookie(crate::web::redirect("/login"), clear_cookie())
}
