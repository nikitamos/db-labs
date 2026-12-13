use maud::{DOCTYPE, Markup, html};

const BOOTSTRAP_CSS: &str =
    "https://cdn.jsdelivr.net/npm/bootstrap@5.3.3/dist/css/bootstrap.min.css";
const BOOTSTRAP_JS: &str =
    "https://cdn.jsdelivr.net/npm/bootstrap@5.3.3/dist/js/bootstrap.bundle.min.js";
const HTMX_JS: &str = "https://unpkg.com/htmx.org@2.0.3";

fn head(title: &str) -> Markup {
    html! {
        head {
            meta charset="utf-8";
            meta name="viewport" content="width=device-width, initial-scale=1";
            title { (title) " · DMaDBMS" }
            link rel="stylesheet" href=(BOOTSTRAP_CSS);
            script src=(HTMX_JS) {};
            script src=(BOOTSTRAP_JS) {};
            style {
                ".htmx-indicator{opacity:0;transition:opacity .15s ease-in}"
                ".htmx-request .htmx-indicator,.htmx-request.htmx-indicator{opacity:1}"
                ".navbar-brand{letter-spacing:.03em}"
            }
        }
    }
}

fn nav(actor_id: i32, active: &str) -> Markup {
    let items = [
        ("/", "Dashboard"),
        ("/projects", "Projects"),
        ("/tasks", "Tasks"),
        ("/discussions", "Discussions"),
        ("/statuses", "Statuses"),
        ("/categories", "Categories"),
        ("/users", "Users"),
        ("/reports-ui", "Reports"),
    ];
    html! {
        nav class="navbar navbar-expand-lg navbar-dark bg-dark" {
            div class="container" {
                a class="navbar-brand fw-semibold" href="/" { "DMaDBMS" }
                button class="navbar-toggler" type="button"
                    data-bs-toggle="collapse" data-bs-target="#main-nav" {
                    span class="navbar-toggler-icon" {}
                }
                div class="collapse navbar-collapse" id="main-nav" {
                    ul class="navbar-nav me-auto mb-2 mb-lg-0" {
                        @for (href, label) in items {
                            li class="nav-item" {
                                a class=(if active == href { "nav-link active" } else { "nav-link" })
                                    href=(href) { (label) }
                            }
                        }
                    }
                    span class="navbar-text me-3 small" { "user #" (actor_id) }
                    form method="post" action="/logout" class="d-flex" {
                        button class="btn btn-outline-light btn-sm" type="submit" { "Log out" }
                    }
                }
            }
        }
    }
}

/// Full application page shown to an authenticated browser.
pub fn page(title: &str, actor_id: i32, active: &str, content: Markup) -> Markup {
    html! {
        (DOCTYPE)
        html lang="en" {
            (head(title))
            body class="bg-body-tertiary" {
                (nav(actor_id, active))
                main class="container py-4" {
                    (content)
                }
            }
        }
    }
}

/// Minimal page used by login/signup and error screens.
pub fn simple_page(title: &str, content: Markup) -> Markup {
    html! {
        (DOCTYPE)
        html lang="en" {
            (head(title))
            body class="bg-body-tertiary" {
                main class="container py-5" {
                    div class="row justify-content-center" {
                        div class="col-12 col-md-9 col-lg-7" {
                            (content)
                        }
                    }
                }
            }
        }
    }
}

pub fn alert(kind: &str, message: &str) -> Markup {
    html! {
        div class=(format!("alert alert-{kind}")) role="alert" { (message) }
    }
}

pub fn spinner() -> Markup {
    html! {
        span class="spinner-border spinner-border-sm htmx-indicator ms-2" role="status" {
            span class="visually-hidden" { "Loading…" }
        }
    }
}

pub fn page_header(title: &str, subtitle: Option<&str>, action: Option<Markup>) -> Markup {
    html! {
        div class="d-flex flex-wrap align-items-end justify-content-between gap-2 mb-3" {
            div {
                h1 class="h3 mb-1" { (title) }
                @if let Some(subtitle) = subtitle {
                    p class="text-secondary mb-0" { (subtitle) }
                }
            }
            @if let Some(action) = action {
                div { (action) }
            }
        }
    }
}

pub fn pagination(base: &str, limit: i64, next_offset: Option<i32>) -> Markup {
    html! {
        @if let Some(offset) = next_offset {
            @let next = crate::web::page_url(base, limit, offset);
            nav class="mt-3" {
                ul class="pagination pagination-sm mb-0" {
                    li class="page-item" {
                        a class="page-link" href=(next)
                            hx-get=(next) hx-target="#list" hx-swap="outerHTML" { "Next" }
                    }
                }
            }
        }
    }
}
