//! HTML error pages and the SSR response-mapping middleware.
//!
//! The REST API keeps returning JSON errors. This module only wraps the SSR
//! router, where a browser (or HTMX) must receive HTML.

use axum::{
    extract::Request,
    http::{HeaderValue, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Redirect, Response},
};
use maud::{Markup, html};

use crate::{HttpError, web::layout};

/// Error type used by every SSR handler. `?` converts service/database errors
/// into an HTML response instead of JSON.
#[derive(Debug)]
pub struct WebError {
    pub code: StatusCode,
    pub details: String,
}

impl WebError {
    pub fn new(code: StatusCode, details: impl ToString) -> Self {
        Self {
            code,
            details: details.to_string(),
        }
    }
}

impl From<HttpError> for WebError {
    fn from(value: HttpError) -> Self {
        Self {
            code: value.code,
            details: value.details,
        }
    }
}

impl From<crate::Error> for WebError {
    fn from(value: crate::Error) -> Self {
        HttpError::from(value).into()
    }
}

impl From<sqlx::Error> for WebError {
    fn from(value: sqlx::Error) -> Self {
        HttpError::from(value).into()
    }
}

pub type WebResult<T> = std::result::Result<T, WebError>;

fn heading(status: StatusCode) -> (&'static str, &'static str, &'static str) {
    match status {
        StatusCode::UNAUTHORIZED => (
            "Please sign in",
            "You need an active session to view this page.",
            "warning",
        ),
        StatusCode::FORBIDDEN => (
            "Access denied",
            "Your account does not have permission to do that.",
            "warning",
        ),
        StatusCode::NOT_FOUND => (
            "Not found",
            "The page or record you asked for does not exist.",
            "warning",
        ),
        status if status.is_server_error() => (
            "Something went wrong",
            "The server could not complete the request. Please try again.",
            "danger",
        ),
        _ => (
            "Request failed",
            "The request could not be completed.",
            "danger",
        ),
    }
}

/// Full styled error page in the shared (public) layout.
pub fn error_page(status: StatusCode, details: &str) -> Markup {
    let (title, message, kind) = heading(status);
    let show_details = !status.is_server_error()
        && status != StatusCode::UNAUTHORIZED
        && status != StatusCode::FORBIDDEN
        && status != StatusCode::NOT_FOUND;
    html! {
        div class="card shadow-sm" {
            div class="card-body p-4" {
                h1 class="h4" { (title) }
                p class="text-secondary" { (message) }
                @if show_details && !details.is_empty() {
                    div class=(format!("alert alert-{kind} mb-3")) { (details) }
                }
                p class="mb-0 small text-secondary" { "HTTP " (status.as_u16()) }
                div class="mt-3 d-flex gap-2" {
                    a class="btn btn-primary btn-sm" href="/" { "Back to dashboard" }
                    a class="btn btn-outline-secondary btn-sm" href="/login" { "Sign in" }
                }
            }
        }
    }
}

/// HTMX variant: a Bootstrap alert fragment.
pub fn error_fragment(status: StatusCode, details: &str) -> Markup {
    let (title, message, kind) = heading(status);
    html! {
        div class=(format!("alert alert-{kind}")) role="alert" {
            strong { (title) ". " }
            (message)
            @if status.is_client_error() && !details.is_empty() {
                div class="small mt-1" { (details) }
            }
        }
    }
}

impl IntoResponse for WebError {
    fn into_response(self) -> Response {
        let page = layout::simple_page(
            heading(self.code).0,
            error_page(self.code, &self.details),
        );
        (self.code, page).into_response()
    }
}

/// A browser-safe `next` value. Rejects absolute URLs and login loops.
pub fn safe_next(next: Option<&str>) -> String {
    match next {
        Some(value)
            if value.starts_with('/')
                && !value.starts_with("//")
                && !value.starts_with("/login")
                && !value.starts_with("/logout") =>
        {
            value.to_string()
        }
        _ => "/".to_string(),
    }
}

fn encode_next(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

fn is_html(response: &Response) -> bool {
    response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.starts_with("text/html"))
}

/// Router-level response mapping. It catches rejections produced by Axum
/// extractors (which are JSON by default) and turns every 4xx/5xx from the SSR
/// router into the shared HTML page or HTMX fragment.
pub async fn map_error_response(request: Request, next: Next) -> Response {
    let path = request
        .uri()
        .path_and_query()
        .map(|value| value.as_str().to_string())
        .unwrap_or_else(|| request.uri().path().to_string());
    let is_htmx = crate::web::is_htmx(request.headers());
    let exempt = request.uri().path() == "/login" || request.uri().path() == "/logout";

    let response = next.run(request).await;
    let status = response.status();
    if !status.is_client_error() && !status.is_server_error() {
        return response;
    }
    if exempt {
        return response;
    }

    if is_htmx {
        if status == StatusCode::UNAUTHORIZED {
            let mut response = "".into_response();
            let target = format!(
                "/login?next={}",
                encode_next(&path)
            );
            if let Ok(value) = HeaderValue::from_str(&target) {
                response.headers_mut().insert("HX-Redirect", value);
            }
            return response;
        }
        return (
            StatusCode::OK,
            error_fragment(status, &status_message(status)),
        )
            .into_response();
    }

    if status == StatusCode::UNAUTHORIZED {
        return Redirect::to(&format!("/login?next={}", encode_next(&path))).into_response();
    }

    // `WebError` already produced a styled page; leave it alone.
    if is_html(&response) {
        return response;
    }

    (
        status,
        layout::simple_page(heading(status).0, error_page(status, &status_message(status))),
    )
        .into_response()
}

fn status_message(status: StatusCode) -> String {
    status
        .canonical_reason()
        .unwrap_or("request failed")
        .to_string()
}

/// SSR router fallback: unmatched paths get a styled 404.
pub async fn fallback(request: Request) -> Response {
    let status = StatusCode::NOT_FOUND;
    if crate::web::is_htmx(request.headers()) {
        (StatusCode::OK, error_fragment(status, "")).into_response()
    } else {
        (
            status,
            layout::simple_page("Not found", error_page(status, "")),
        )
            .into_response()
    }
}
