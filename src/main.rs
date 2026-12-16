mod acs;
mod auth;
mod config;
mod db;
mod manage;
mod network;
mod operations;
mod payments;
mod portal;
mod radius;
mod schedule;
mod staff;
mod transfer;
mod web;
use axum::{
    Router,
    routing::{get, post},
};
use std::{path::PathBuf, sync::Arc};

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
    let path = PathBuf::from(
        crate::config::var_os("BILLING_DB").unwrap_or_else(|| "data/billing-rust.db".into()),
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
    let args: Vec<String> = std::env::args().skip(1).collect();
    if !args.is_empty() {
        if args.len() != 2 || !matches!(args[0].as_str(), "import-node" | "import-csv") {
            return Err("Gunakan import-node FILE atau import-csv FILE".into());
        }
        app.query(move |c| transfer::import(c, &args[0], std::path::Path::new(&args[1])))
            .await
            .map_err(|e| format!("Impor dibatalkan: {e:?}"))?;
        println!("Impor selesai.");
        return Ok(());
    }
    app.query(auth::init)
        .await
        .map_err(|e| format!("Admin: {e:?}"))?;
    let routes = Router::new()
        .route(
            "/",
            get(|| async { axum::response::Redirect::temporary("/admin") }),
        )
        .route("/admin", get(web::home))
        .route("/admin/action/{action}", post(web::change))
        .route("/admin/invoice/{id}", get(web::invoice))
        .route("/admin/portal-key", post(portal::issue))
        .route("/admin/manage", get(manage::manage))
        .route("/admin/customers.csv", get(transfer::export))
        .route("/admin/qr/{id}", post(payments::admin))
        .route("/admin/team", get(staff::team).post(staff::create))
        .route("/admin/provision", post(operations::provision))
        .route("/admin/setup", get(operations::setup))
        .route("/admin/network", get(network::panel))
        .route("/admin/network/{action}", post(network::command))
        .route("/admin/logout", post(auth::logout))
        .route("/admin/password", post(auth::password))
        .route("/admin/integrations", post(config::save))
        .layer(axum::middleware::from_fn_with_state(
            app.clone(),
            auth::require,
        ))
        .route("/admin/login", get(auth::page).post(auth::login))
        .route("/customer", get(portal::dashboard))
        .route(
            "/customer/login",
            get(portal::login_form).post(portal::login),
        )
        .route("/customer/logout", post(portal::logout))
        .route("/customer/invoice/{id}", get(portal::invoice))
        .route("/customer/qr/{id}", post(payments::customer))
        .route("/api/webhook/qris", post(payments::webhook))
        .route("/api/webhook/mpwa", post(operations::incoming))
        .route("/api/v1/work", get(operations::work))
        .route("/customer/device", post(operations::device))
        .route("/api/v1/me", get(staff::me))
        .route("/staff", get(staff::login).post(staff::dashboard))
        .route("/health", get(|| async { "ok" }))
        .merge(acs::routes()?)
        .with_state(app.clone());
    let address = crate::config::var("BILLING_LISTEN").unwrap_or_else(|_| "127.0.0.1:3001".into());
    let listener = tokio::net::TcpListener::bind(&address).await?;
    radius::start(app.clone()).await?;
    operations::isolation(app.clone()).await?;
    if crate::config::var("ROS_AUTO_DISCONNECT").as_deref() == Ok("1") {
        if crate::config::var("ISOLIR_POOL")
            .unwrap_or_default()
            .is_empty()
            || crate::config::var_os("RADIUS_BIND").is_none()
        {
            return Err("Atur ISOLIR_POOL dan RADIUS_BIND untuk pemutusan otomatis".into());
        }
        tokio::spawn(network::monitor(app.clone()));
    }
    tokio::spawn(schedule::run(app.clone()));
    println!("Billing tersedia pada http://{address}/admin");
    axum::serve(listener, routes).await?;
    Ok(())
}
