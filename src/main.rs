mod db;
mod portal;
mod web;
use axum::{
    Router,
    routing::{get, post},
};
use std::{path::PathBuf, sync::Arc};
use tower_http::validate_request::ValidateRequestHeaderLayer;

#[derive(Clone)]
struct App {
    path: Arc<PathBuf>,
    token: Arc<String>,
}
impl App {
    async fn query<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut rusqlite::Connection) -> db::Result<T> + Send + 'static,
    ) -> db::Result<T> {
        let path = self.path.clone();
        tokio::task::spawn_blocking(move || f(&mut db::open(&path)?))
            .await
            .expect("pekerja database gagal")
    }
}
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let user = std::env::var("BILLING_ADMIN").unwrap_or_else(|_| "admin".into());
    let pass = std::env::var("BILLING_PASSWORD")
        .map_err(|_| "Tetapkan BILLING_PASSWORD sebelum menjalankan server.")?;
    if pass.len() < 12 || user.is_empty() || user.contains(':') {
        return Err("Nama admin atau sandi tidak valid (minimal 12 byte).".into());
    }
    let path = PathBuf::from(
        std::env::var_os("BILLING_DB").unwrap_or_else(|| "data/billing-rust.db".into()),
    );
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    let app = App {
        path: Arc::new(path),
        token: Arc::new(uuid::Uuid::new_v4().to_string()),
    };
    app.query(db::init)
        .await
        .map_err(|e| format!("Database gagal: {e:?}"))?;
    let routes = Router::new()
        .route(
            "/",
            get(|| async { axum::response::Redirect::temporary("/admin") }),
        )
        .route("/admin", get(web::home))
        .route("/admin/action/{action}", post(web::change))
        .route("/admin/invoice/{id}", get(web::invoice))
        .route("/admin/portal-key", post(portal::issue))
        .layer(ValidateRequestHeaderLayer::basic(&user, &pass))
        .route("/customer", get(portal::dashboard))
        .route(
            "/customer/login",
            get(portal::login_form).post(portal::login),
        )
        .route("/customer/logout", post(portal::logout))
        .route("/customer/invoice/{id}", get(portal::invoice))
        .route("/health", get(|| async { "ok" }))
        .with_state(app);
    let address = std::env::var("BILLING_LISTEN").unwrap_or_else(|_| "127.0.0.1:3001".into());
    let listener = tokio::net::TcpListener::bind(&address).await?;
    println!("Billing tersedia pada http://{address}/admin");
    axum::serve(listener, routes).await?;
    Ok(())
}
