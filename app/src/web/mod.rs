//! Server-rendered browser front-end.
//!
//! The REST API and its OpenAPI description are untouched. Everything here is
//! plain Maud + HTMX + Bootstrap (CDN) mounted on the same Axum state.

use axum::{
    Router, extract::State, http::{HeaderMap, HeaderValue, StatusCode, header}, response::{IntoResponse, Redirect, Response}, routing::{delete, get},
};
use chrono::NaiveDateTime;
use maud::html;

use crate::{AppState, entities::PageRequest, web::layout::simple_page};

pub mod auth;
pub mod categories;
pub mod dashboard;
pub mod discussions;
pub mod errors;
pub mod layout;
pub mod projects;
pub mod statuses;
pub mod tasks;
pub mod users;

pub async fn health(State(app): State<AppState>) -> impl IntoResponse {
    let result = (*app.health.lock()).clone();
    let (title, description, code) = match result {
        crate::features::maintenance::HealthStatus::Healthy => {
            ("Healthy", "The app is running normally", StatusCode::OK)
        }
        crate::features::maintenance::HealthStatus::DbSetupFailed(ref reason) => (
            "DB Setup failed",
            reason.as_str(),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    };
    (
        code,
        simple_page(
            title,
            html! {
                div class="card shadow-sm" {
                    div class="card-body p-4" {
                        h1 class="h4" { (title) }
                        p class="text-secondary" { (description) }
                        div class="mt-3 d-flex gap-2" {
                            a class="btn btn-primary btn-sm" href="/" { "Back to dashboard" }
                        }
                    }
                }
            },
        ),
    )
}

/// The browser front-end router. It is deliberately a plain `axum::Router`
/// so its handlers do not appear in the OpenAPI document.
pub fn routes() -> Router<AppState> {
    let protected = Router::new()
        .route("/", get(dashboard::index))
        .route("/dashboard", get(dashboard::index))
        .route("/statuses", get(statuses::list).post(statuses::create))
        .route("/statuses/new", get(statuses::new))
        .route("/statuses/{id}/edit", get(statuses::edit))
        .route(
            "/statuses/{id}",
            axum::routing::post(statuses::update).delete(statuses::delete),
        )
        .route(
            "/categories",
            get(categories::list).post(categories::create),
        )
        .route("/categories/new", get(categories::new))
        .route("/categories/{id}/edit", get(categories::edit))
        .route(
            "/categories/{id}",
            axum::routing::post(categories::update).delete(categories::delete),
        )
        .route("/users", get(users::list).post(users::create))
        .route("/users/new", get(users::new))
        .route(
            "/users/{id}",
            get(users::view).delete(users::delete).post(users::update),
        )
        .route("/users/{id}/edit", get(users::edit))
        .route("/users/{id}/role", axum::routing::post(users::add_role))
        .route("/users/{id}/role/{role}", delete(users::remove_role))
        .route("/projects", get(projects::list).post(projects::create))
        .route("/projects/new", get(projects::new))
        .route(
            "/projects/{id}",
            get(projects::view)
                .post(projects::update)
                .delete(projects::delete),
        )
        .route("/projects/{id}/edit", get(projects::edit))
        .route(
            "/projects/{id}/members",
            axum::routing::post(projects::add_member),
        )
        .route(
            "/projects/{id}/members/{user_id}",
            axum::routing::delete(projects::remove_member),
        )
        .route("/tasks", get(tasks::list).post(tasks::create))
        .route("/tasks/new", get(tasks::new))
        .route(
            "/tasks/{id}",
            get(tasks::view).post(tasks::update).delete(tasks::delete),
        )
        .route("/tasks/{id}/edit", get(tasks::edit))
        .route(
            "/tasks/{id}/status",
            axum::routing::post(tasks::change_status),
        )
        .route(
            "/tasks/{id}/assignee",
            axum::routing::post(tasks::change_assignee),
        )
        .route(
            "/tasks/{id}/dependencies",
            axum::routing::post(tasks::add_dependency),
        )
        .route(
            "/tasks/{id}/dependencies/{dependency}",
            axum::routing::delete(tasks::remove_dependency),
        )
        .route(
            "/tasks/{id}/categories",
            axum::routing::post(tasks::add_category),
        )
        .route(
            "/tasks/{id}/categories/{category}",
            axum::routing::delete(tasks::remove_category),
        )
        .route(
            "/discussions",
            get(discussions::list).post(discussions::create),
        )
        .route("/discussions/new", get(discussions::new))
        .route(
            "/discussions/{id}",
            get(discussions::view)
                .post(discussions::update)
                .delete(discussions::delete),
        )
        .route("/discussions/{id}/edit", get(discussions::edit))
        .route(
            "/discussions/{id}/reply",
            axum::routing::post(discussions::reply),
        )
        .route("/reports-ui", get(dashboard::reports))
        .route("/reports-ui/statuses", get(dashboard::report_statuses))
        .route("/health", get(health));

    Router::new()
        .route("/login", get(auth::login_page).post(auth::login))
        .route("/signup", get(auth::signup_page).post(auth::signup))
        .route("/logout", axum::routing::post(auth::logout))
        // Protected routes get the HTML error mapping; login/logout are
        // intentionally exempt so a missing cookie never causes a loop.
        .merge(protected.layer(axum::middleware::from_fn(errors::map_error_response)))
        .fallback(errors::fallback)
}

/// True when the request came from HTMX. Absence always means a full page.
pub fn is_htmx(headers: &HeaderMap) -> bool {
    headers
        .get("HX-Request")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.eq_ignore_ascii_case("true"))
}

/// Renders `fragment` for HTMX requests and `full` otherwise.
pub fn respond(headers: &HeaderMap, full: maud::Markup, fragment: maud::Markup) -> Response {
    if is_htmx(headers) {
        fragment.into_response()
    } else {
        full.into_response()
    }
}

/// Redirect used by non-HTMX form posts.
pub fn redirect(to: impl Into<String>) -> Response {
    Redirect::to(&to.into()).into_response()
}

/// HTMX-aware redirect: `HX-Redirect` makes HTMX navigate client-side.
pub fn htmx_redirect(headers: &HeaderMap, to: &str) -> Response {
    if is_htmx(headers) {
        let mut response = "".into_response();
        if let Ok(value) = HeaderValue::from_str(to) {
            response.headers_mut().insert("HX-Redirect", value);
        }
        response
    } else {
        redirect(to)
    }
}

/// Parses `limit`/`offset` with the SSR defaults (20/0). The REST API keeps
/// requiring both parameters; this helper is only for browser handlers.
pub fn page_request(limit: Option<i64>, offset: Option<i32>) -> PageRequest {
    PageRequest {
        limit: limit.unwrap_or(20).clamp(1, 200),
        offset: offset.unwrap_or(0).max(0),
    }
}

/// URL for a page of a list. The service layer treats `offset` as the last
/// seen id, so callers pass `Page::next_request.offset`.
pub fn page_url(base: &str, limit: i64, offset: i32) -> String {
    format!("{base}?limit={limit}&offset={offset}")
}

/// `0xRRGGBB` integer -> CSS color.
pub fn hex_color(value: i32) -> String {
    format!("#{:06x}", value & 0x00ff_ffff)
}

pub fn fmt_dt(value: NaiveDateTime) -> String {
    value.format("%Y-%m-%dT%H:%M").to_string()
}

pub fn fmt_dt_opt(value: Option<NaiveDateTime>) -> String {
    value.map(fmt_dt).unwrap_or_default()
}

pub fn parse_dt(value: &str) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(value, "%Y-%m-%dT%H:%M")
        .or_else(|_| NaiveDateTime::parse_from_str(value, "%Y-%m-%dT%H:%M:%S"))
        .ok()
}

pub fn parse_i32(value: &str) -> Option<i32> {
    value.trim().parse().ok()
}

pub fn parse_i64(value: &str) -> Option<i64> {
    value.trim().parse().ok()
}

/// Adds a `Set-Cookie` header to an existing response.
pub fn with_cookie(mut response: Response, cookie: String) -> Response {
    if let Ok(value) = HeaderValue::from_str(&cookie) {
        response.headers_mut().append(header::SET_COOKIE, value);
    }
    response
}
