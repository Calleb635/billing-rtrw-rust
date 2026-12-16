use crate::{
    App,
    db::{self, Error},
    web::{esc, page},
};
use axum::{
    Form,
    extract::{Path, State},
    http::{HeaderMap, StatusCode, header},
    response::{Html, IntoResponse, Redirect, Response},
};
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::fmt::Write;

#[derive(Deserialize)]
pub struct Issue {
    id: i64,
    token: String,
}
#[derive(Deserialize)]
pub struct Login {
    code: String,
}
fn digest(code: &str) -> Vec<u8> {
    Sha256::digest(code.as_bytes()).to_vec()
}
pub async fn issue(State(app): State<App>, Form(v): Form<Issue>) -> db::Result<Response> {
    if &v.token != app.token.as_ref() {
        return Err(Error::Input("Muat ulang formulir."));
    }
    let code = uuid::Uuid::new_v4().simple().to_string();
    let hash = digest(&code);
    app.query(move|c|{
        c.execute("INSERT INTO portal_keys(subscriber,digest) VALUES(?,?) ON CONFLICT(subscriber) DO UPDATE SET digest=excluded.digest",params![v.id,hash])?;
        Ok(())
    }).await?;
    Ok(([(header::CACHE_CONTROL,"no-store")],page("Kode akses pelanggan",format!("<section><p>Kode baru untuk pelanggan #{}. Berikan melalui saluran pribadi. Kode lama telah dinonaktifkan.</p><code>{}</code><p>Masukkan kode di /customer/login.</p></section>",v.id,code))).into_response())
}
pub async fn login_form() -> Html<String> {
    page("Masuk portal pelanggan","<form method=post action='/customer/login'><label>Kode akses<input name=code type=password required autocomplete=current-password></label><button>Masuk</button></form>".into())
}
pub(crate) async fn owner(app: &App, code: &str) -> db::Result<Option<i64>> {
    if code.len() != 32 || !code.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Ok(None);
    }
    let hash = digest(code);
    app.query(move |c| {
        Ok(c.query_row(
            "SELECT subscriber FROM portal_keys WHERE digest=?",
            [hash],
            |r| r.get(0),
        )
        .optional()?)
    })
    .await
}
pub(crate) fn cookie(headers: &HeaderMap) -> &str {
    headers
        .get(header::COOKIE)
        .and_then(|s| s.to_str().ok())
        .unwrap_or("")
        .split(';')
        .find_map(|kv| kv.trim().strip_prefix("billing_customer="))
        .unwrap_or("")
}
pub async fn login(State(app): State<App>, Form(v): Form<Login>) -> db::Result<Response> {
    if owner(&app, &v.code).await?.is_none() {
        return Ok((StatusCode::UNAUTHORIZED, "Kode akses tidak valid.").into_response());
    }
    let value = format!(
        "billing_customer={}; HttpOnly; SameSite=Strict; Path=/customer",
        v.code
    );
    Ok(([(header::SET_COOKIE, value)], Redirect::to("/customer")).into_response())
}
pub async fn logout() -> Response {
    (
        [(
            header::SET_COOKIE,
            "billing_customer=; HttpOnly; SameSite=Strict; Path=/customer; Max-Age=0",
        )],
        Redirect::to("/customer/login"),
    )
        .into_response()
}
pub async fn dashboard(State(app): State<App>, headers: HeaderMap) -> db::Result<Response> {
    let Some(id) = owner(&app, cookie(&headers)).await? else {
        return Ok(Redirect::to("/customer/login").into_response());
    };
    app.query(move|c|{
        let (name,expiry):(String,Option<String>)=c.query_row("SELECT name,active_until FROM subscribers WHERE id=?",[id],|r|Ok((r.get(0)?,r.get(1)?)))?;
        let mut html=format!("<section><h2>{}</h2><p>Masa aktif sampai {}</p><table><tr><th>Invoice</th><th>Periode</th><th>Total (Rp)</th><th>Status</th></tr>",esc(&name),esc(expiry.as_deref().unwrap_or("—")));
        let mut q=c.prepare("SELECT b.id,b.period,(SELECT sum(amount) FROM lines WHERE bill=b.id)-discount,paid_at IS NOT NULL FROM bills b WHERE subscriber=? ORDER BY period DESC,id DESC")?;
        let mut rows=q.query([id])?;
        while let Some(r)=rows.next()?{
            let bill:i64=r.get(0)?;
            write!(html,"<tr><td><a href='/customer/invoice/{bill}'>#{bill}</a></td><td>{}</td><td>{}</td><td>{}</td></tr>",esc(&r.get::<_,String>(1)?),r.get::<_,i64>(2)?,if r.get::<_,bool>(3)?{"Lunas"}else{"Belum lunas"}).unwrap();
        }
        html+="</table></section><form method=post action='/customer/logout'><button>Keluar</button></form>";
        if crate::config::var_os("GENIEACS_URL").is_some(){
            html+="<section><h2>Modem</h2><form method=post action='/customer/device'><label>Nama WiFi<input name=value minlength=1 maxlength=32 required></label><button name=action value=ssid>Simpan SSID</button></form><form method=post action='/customer/device'><label>Sandi WiFi<input type=password name=value minlength=8 maxlength=63 required></label><button name=action value=key>Simpan sandi</button></form><form method=post action='/customer/device'><button name=action value=reboot>Reboot ONU</button></form></section>";
        }
        Ok(([(header::CACHE_CONTROL,"no-store")],page("Tagihan saya",html)).into_response())
    }).await
}
pub async fn invoice(
    State(app): State<App>,
    headers: HeaderMap,
    Path(bill): Path<i64>,
) -> db::Result<Response> {
    let Some(id) = owner(&app, cookie(&headers)).await? else {
        return Ok(Redirect::to("/customer/login").into_response());
    };
    let html = app
        .query(move |c| crate::web::render_invoice(c, bill, Some(id), None))
        .await?;
    Ok(([(header::CACHE_CONTROL, "no-store")], html).into_response())
}
