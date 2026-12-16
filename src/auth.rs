use crate::{
    App,
    db::{Error, Result},
    web,
};
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier, password_hash::SaltString};
use axum::{
    Form,
    extract::{Request, State},
    http::{HeaderMap, StatusCode, header},
    middleware::Next,
    response::{Html, IntoResponse, Redirect, Response},
};
use rusqlite::{Connection, params};
use sha2::{Digest, Sha256};
use std::sync::Mutex;
static ATTEMPTS: Mutex<Vec<std::time::Instant>> = Mutex::new(Vec::new());
fn hash(pass: &str) -> Result<String> {
    if !(12..=256).contains(&pass.chars().count()) {
        return Err(Error::Input("Sandi harus 12–256 karakter."));
    }
    let salt = SaltString::encode_b64(uuid::Uuid::new_v4().as_bytes()).unwrap();
    Argon2::default()
        .hash_password(pass.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|_| Error::Input("Gagal menyimpan sandi."))
}
pub fn init(c: &mut Connection) -> Result<()> {
    crate::config::load(c)?;
    if !c.query_row("SELECT EXISTS(SELECT 1 FROM administrator)", [], |r| {
        r.get::<_, bool>(0)
    })? {
        let user = std::env::var("BILLING_ADMIN").unwrap_or_else(|_| "admin".into());
        if user.trim().is_empty() {
            return Err(Error::Input("Nama admin kosong."));
        }
        let pass = std::env::var("BILLING_PASSWORD")
            .map_err(|_| Error::Input("Tetapkan BILLING_PASSWORD untuk admin pertama."))?;
        c.execute(
            "INSERT INTO administrator VALUES(1,?,?)",
            params![user, hash(&pass)?],
        )?;
    }
    Ok(())
}
pub async fn page() -> Html<String> {
    web::page("Masuk sebagai admin",r#"<section><form method=post action="/admin/login"><label>Nama pengguna<input name=user autocomplete=username required></label><label>Kata sandi<input type=password name=password autocomplete=current-password required></label><button>Masuk</button></form></section>"#.into())
}
fn digest(h: &HeaderMap) -> Option<Vec<u8>> {
    let key = h
        .get(header::COOKIE)?
        .to_str()
        .ok()?
        .split(';')
        .find_map(|x| x.trim().strip_prefix("billing_admin="))?;
    Some(Sha256::digest(key).to_vec())
}
pub async fn require(State(app): State<App>, req: Request, next: Next) -> Result<Response> {
    if let Some(d) = digest(req.headers()) {
        if app.query(move|c|Ok(c.query_row("SELECT EXISTS(SELECT 1 FROM admin_sessions WHERE digest=? AND expires>unixepoch())",[d],|r|r.get::<_,bool>(0))?)).await?{
let mut res=next.run(req).await;
res.headers_mut().insert(header::CACHE_CONTROL,header::HeaderValue::from_static("no-store"));
return Ok(res)
}
    }
    Ok(Redirect::to("/admin/login").into_response())
}
#[derive(serde::Deserialize)]
pub struct Credentials {
    user: String,
    password: String,
}
fn cookie(key: &str, ttl: u32, path: &'static str) -> Response {
    let secure = if std::env::var("COOKIE_SECURE").as_deref() == Ok("1") {
        "; Secure"
    } else {
        ""
    };
    (
        [(
            header::SET_COOKIE,
            format!(
                "billing_admin={key}; HttpOnly; SameSite=Strict; Path=/admin; Max-Age={ttl}{secure}"
            ),
        )],
        Redirect::to(path),
    )
        .into_response()
}
pub fn limited() -> bool {
    let mut a = ATTEMPTS.lock().unwrap();
    a.retain(|i| i.elapsed().as_secs() < 60);
    if a.len() >= 10 {
        return true;
    }
    a.push(std::time::Instant::now());
    false
}
pub async fn login(State(app): State<App>, Form(v): Form<Credentials>) -> Result<Response> {
    if limited() {
        return Ok(StatusCode::TOO_MANY_REQUESTS.into_response());
    }
    app.query(move |c| {
        let (user, stored): (String, String) =
            c.query_row("SELECT user,hash FROM administrator", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?;
        if !valid(&v.password, &stored) || user != v.user {
            return Ok((StatusCode::UNAUTHORIZED, "Nama atau sandi salah.").into_response());
        }
        let key = uuid::Uuid::new_v4().simple().to_string();
        c.execute("DELETE FROM admin_sessions WHERE expires<=unixepoch()", [])?;
        if c.execute(
            "INSERT INTO admin_sessions SELECT ?,unixepoch()+28800 FROM administrator WHERE hash=?",
            params![Sha256::digest(&key).to_vec(), stored],
        )? != 1
        {
            return Err(Error::Input("Silakan masuk ulang."));
        }
        Ok(cookie(&key, 28800, "/admin"))
    })
    .await
}
pub fn valid(pass: &str, stored: &str) -> bool {
    PasswordHash::new(stored).is_ok_and(|h| {
        Argon2::default()
            .verify_password(pass.as_bytes(), &h)
            .is_ok()
    })
}
#[derive(serde::Deserialize)]
pub struct Change {
    token: String,
    current: Option<String>,
    new: Option<String>,
}
pub async fn password(State(app): State<App>, Form(v): Form<Change>) -> Result<Response> {
    if v.token != *app.token || limited() {
        return Err(Error::Input("Coba lagi nanti."));
    }
    app.query(move |c| {
        let t = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let old: String = t.query_row("SELECT hash FROM administrator", [], |r| r.get(0))?;
        if !valid(&v.current.unwrap_or_default(), &old) {
            return Err(Error::Input("Sandi lama salah."));
        }
        t.execute(
            "UPDATE administrator SET hash=?",
            [hash(&v.new.unwrap_or_default())?],
        )?;
        t.execute("DELETE FROM admin_sessions", [])?;
        t.commit()?;
        Ok(cookie("", 0, "/admin/login"))
    })
    .await
}
pub async fn logout(
    State(app): State<App>,
    headers: HeaderMap,
    Form(v): Form<Change>,
) -> Result<Response> {
    if v.token != *app.token {
        return Err(Error::Input("Muat ulang."));
    }
    let d = digest(&headers);
    app.query(move |c| {
        c.execute("DELETE FROM admin_sessions WHERE digest=?", [d])?;
        Ok(cookie("", 0, "/admin/login"))
    })
    .await
}
