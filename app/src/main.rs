use aide::axum::ApiRouter;
use aide::axum::routing::get;
use aide::openapi::{Info, OpenApi};
use aide::scalar::Scalar;
use aide::transform::TransformOpenApi;
use app::features::auth::UserId;
use app::features::user::service::UserService;
use app::uow::{HasRepository, SqlxUnitOfWork, UnitOfWork};
use app::{
    AppState,
    config::AppConfig,
    features::{
        auth::service::AuthServiceEndpoints,
        category::service::CategoryServiceEndpoints,
        discussion::service::DiscussionServiceEndpoints,
        project::service::ProjectServiceEndpoints,
        status::service::StatusServiceEndpoints,
        task::service::TaskServiceEndpoints,
        user::service::UserServiceEndpoints,
    },
};
use axum::response::Html;
use axum::{Extension, Json};
use opentelemetry_appender_tracing::layer::OpenTelemetryTracingBridge;
use opentelemetry_otlp::WithTonicConfig;
use tonic::transport::ClientTlsConfig;
use tower_http::trace::TraceLayer;
use tracing::instrument::WithSubscriber;

use opentelemetry::trace::TracerProvider;
use opentelemetry_sdk::{logs::SdkLoggerProvider, trace::SdkTracerProvider};
use tracing_opentelemetry::OpenTelemetryLayer;

fn setup_tracing() {
    use tracing_subscriber::fmt;
    use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

    let provider = setup_otel_tracing();
    let log_provider = setup_otel_logging();
    let otel_trace = OpenTelemetryLayer::new(provider.tracer("ceaser"));

    let otel_log = OpenTelemetryTracingBridge::new(&log_provider);
    tracing_subscriber::registry()
        .with(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|e| {
                eprintln!("error reading tracing env: {e}");
                format!(
                    "sqlx=info,tower_http=debug,{}=debug",
                    env!("CARGO_CRATE_NAME")
                )
                .into()
            }),
        )
        .with(fmt::layer().event_format(fmt::format().without_time()))
        .with(otel_trace)
        .with(otel_log)
        .init();
}

fn setup_otel_tracing() -> SdkTracerProvider {
    let exporter = opentelemetry_otlp::SpanExporter::builder()
        .with_tonic()
        .with_tls_config(ClientTlsConfig::new().with_native_roots())
        .build()
        .unwrap();
    SdkTracerProvider::builder()
        .with_batch_exporter(exporter)
        .build()
}

fn setup_otel_logging() -> SdkLoggerProvider {
    let exporter = opentelemetry_otlp::LogExporter::builder()
        .with_tonic()
        .with_tls_config(ClientTlsConfig::new().with_enabled_roots())
        .build()
        .unwrap();
    SdkLoggerProvider::builder()
        .with_batch_exporter(exporter)
        .build()
}

async fn serve_api(Extension(api): Extension<OpenApi>) -> Json<OpenApi> {
    Json(api)
}

fn add_security(api: TransformOpenApi) -> TransformOpenApi {
    api.security_scheme(
        "bearerAuth",
        aide::openapi::SecurityScheme::Http {
            scheme: "bearer".into(),
            bearer_format: Some("JWT".into()),
            description: Some("JWT Token".into()),
            extensions: Default::default(),
        },
    )
}

#[tokio::main]
async fn main() {
    let config: AppConfig = envy::from_env().unwrap();
    setup_tracing();

    let listener = tokio::net::TcpListener::bind(format!("0.0.0.0:{}", config.port))
        .await
        .unwrap();

    let state = AppState::from_config(config).await;
    let _ = state.migrate_db().with_current_subscriber().await;

    let mut api = OpenApi {
        info: Info {
            title: "DMaDBMS API".to_string(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            description: Some("Project management API".to_string()),
            ..Default::default()
        },
        ..Default::default()
    };
    let transform = TransformOpenApi::new(&mut api);
    let _ = add_security(transform);

    let api_router = ApiRouter::new()
        .merge(app::features::maintenance::routes())
        .nest(
            "/category",
            CategoryServiceEndpoints::routes(),
        )
        .nest(
            "/discussion",
            DiscussionServiceEndpoints::routes(),
        )
        .nest(
            "/project",
            ProjectServiceEndpoints::routes(),
        )
        .nest(
            "/status",
            StatusServiceEndpoints::routes(),
        )
        .nest(
            "/auth",
            AuthServiceEndpoints::routes(),
        )
        .nest(
            "/user",
            UserServiceEndpoints::routes(),
        )
        .nest(
            "/task",
            TaskServiceEndpoints::routes(),
        )
        .nest("/reports", app::features::reports::routes())
        .api_route("/index", get(index))
        .route("/api.json", get(serve_api))
        .route("/ffff", get(multiple))
        .route("/docs", Scalar::new("/api.json").axum_route())
        .finish_api(&mut api);

    // The REST router keeps its JSON errors and stays out of the SSR error
    // mapping. The browser router is merged on top as a plain Axum router.
    let app: axum::Router<AppState> = api_router.into();
    let app = app
        .merge(app::web::routes())
        .layer(TraceLayer::new_for_http())
        .layer(Extension(api))
        .with_state(state);

    axum::serve(listener, app).await.unwrap();
}

async fn multiple(_uow: SqlxUnitOfWork, _user: UserId) -> Html<&'static str> {
    Html("accepted")
}

async fn index(mut uow: SqlxUnitOfWork, user: UserId) -> Html<String> {
    let result = {
        let mut repo = <SqlxUnitOfWork as HasRepository<
            app::features::user::service::UserServiceRepository,
        >>::repo(&mut uow);
        repo.get_by_id(user.0, user.0).await
    };
    let _ = uow.commit().await;
    if let Ok(user) = result {
        Html(format!("Hello, <i>{} {}</i>", user.first_name(), user.second_name()))
    } else {
        Html(format!("No such user!"))
    }
}
