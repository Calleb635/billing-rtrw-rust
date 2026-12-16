use crate::{
    App,
    db::{Error, Result},
    portal, staff,
    web::{esc, page},
};
use axum::{
    Form, Json, Router,
    extract::{ConnectInfo, State},
    http::{HeaderMap, StatusCode, header},
    response::{Html, IntoResponse, Response},
    routing::get,
};
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{net::SocketAddr, time::Duration};
use subtle::ConstantTimeEq;
fn unavailable() -> Error {
    Error::Input("Periksa konfigurasi dan respons layanan.")
}
fn setting(name: &str) -> Result<String> {
    crate::config::var(name)
        .ok()
        .filter(|v| !v.is_empty())
        .ok_or_else(unavailable)
}
fn client() -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(12))
        .build()
        .map_err(|_| unavailable())
}
pub async fn setup(State(app): State<App>) -> Result<Html<String>> {
    let mut s = String::new();
    for (title, link, vars) in [
        (
            "Profil ISP dan jadwal",
            "/admin/manage",
            &["BILLING_LISTEN"][..],
        ),
        (
            "Router dan isolir",
            "/admin/network",
            &["ROS_ADDR", "ROS_USER", "ROS_PASSWORD", "ISOLIR_POOL"][..],
        ),
        (
            "Gateway WhatsApp",
            "/admin/manage",
            &["MPWA_URL", "MPWA_SENDER", "MPWA_KEY", "MPWA_SECRET"][..],
        ),
        ("Paket dan pelanggan pertama", "/admin#paket", &[][..]),
    ] {
        s += &format!("<section><h2><a href='{link}'>{title}</a></h2>");
        for var in vars {
            s += &format!(
                "<p>{var} · {}</p>",
                if setting(var).is_ok() {
                    "terisi"
                } else {
                    "belum diatur"
                }
            );
        }
        s += "</section>";
    }
    s += &crate::config::form(&app).await?;
    Ok(page("Penyiapan ISP", s))
}
#[derive(Deserialize)]
pub struct Provision {
    token: String,
    request: String,
    id: i64,
    serial: String,
    pon: String,
    profile: String,
}
pub async fn provision(State(app): State<App>, Form(v): Form<Provision>) -> Result<Html<String>> {
    if &v.token != app.token.as_ref()
        || uuid::Uuid::parse_str(&v.request).is_err()
        || [&v.serial, &v.pon, &v.profile]
            .iter()
            .any(|s| s.is_empty() || s.len() > 80 || s.chars().any(char::is_control))
    {
        return Err(Error::Input("Periksa data ONU."));
    }
    let url = setting("OLT_GATEWAY")?;
    let key = setting("OLT_TOKEN")?;
    let payload = json!({"serial":v.serial,"pon":v.pon,"profile":v.profile,"subscriber":v.id});
    let request = v.request.clone();
    let done=app.query(move|c|{
        c.execute("INSERT OR IGNORE INTO provisioning(request,subscriber,serial,pon,profile) VALUES(?,?,?,?,?)",params![request,v.id,v.serial,v.pon,v.profile])?;
        Ok(c.query_row("SELECT status='done' FROM provisioning WHERE request=? AND subscriber=? AND serial=? AND pon=? AND profile=?",params![request,v.id,v.serial,v.pon,v.profile],|r|r.get::<_,bool>(0)).optional()?.ok_or(Error::Input("Gunakan formulir baru."))?)
    }).await?;
    if !done {
        let res = client()?
            .post(format!("{}/provision", url.trim_end_matches('/')))
            .bearer_auth(key)
            .header("Idempotency-Key", &v.request)
            .json(&payload)
            .send()
            .await
            .map_err(|_| unavailable())?;
        if !res.status().is_success()
            || res.json::<Value>().await.map_err(|_| unavailable())?["success"] != true
        {
            return Err(unavailable());
        }
        app.query(move |c| {
            c.execute(
                "UPDATE provisioning SET status='done' WHERE request=?",
                [v.request],
            )?;
            Ok(())
        })
        .await?;
    }
    Ok(page(
        "Provision ONU",
        "<p>Gateway mengonfirmasi provisioning.</p>".into(),
    ))
}
#[derive(Deserialize)]
pub struct Device {
    action: String,
    #[serde(default)]
    value: String,
}
pub async fn device(
    State(app): State<App>,
    headers: HeaderMap,
    Form(v): Form<Device>,
) -> Result<Html<String>> {
    let id = portal::owner(&app, portal::cookie(&headers))
        .await?
        .ok_or(Error::Missing)?;
    let device = app
        .query(move |c| {
            Ok(c.query_row(
                "SELECT device FROM access WHERE subscriber=? AND device<>''",
                [id],
                |r| r.get::<_, String>(0),
            )
            .optional()?
            .ok_or(Error::Missing)?)
        })
        .await?;
    let mut url = reqwest::Url::parse(&setting("GENIEACS_URL")?).map_err(|_| unavailable())?;
    if matches!(device.as_str(), "." | "..") {
        return Err(unavailable());
    }
    url.path_segments_mut()
        .map_err(|_| unavailable())?
        .pop_if_empty()
        .extend(["devices", device.as_str(), "tasks"]);
    let body = match v.action.as_str() {
        "reboot" => json!({"name":"reboot"}),
        "ssid" if (1..=32).contains(&v.value.len()) => {
            json!({"name":"setParameterValues","parameterValues":[[setting("GENIE_SSID_PATH")?,v.value,"xsd:string"]]})
        }
        "key" if (8..=63).contains(&v.value.len()) => {
            json!({"name":"setParameterValues","parameterValues":[[setting("GENIE_KEY_PATH")?,v.value,"xsd:string"]]})
        }
        _ => return Err(Error::Input("Periksa input WiFi.")),
    };
    let res = client()?
        .post(url)
        .json(&body)
        .send()
        .await
        .map_err(|_| unavailable())?;
    if !res.status().is_success() {
        return Err(unavailable());
    }
    Ok(page(
        "Modem",
        "<p>GenieACS menerima tugas. Periksa perangkat setelah terhubung.</p>".into(),
    ))
}
#[derive(Deserialize)]
pub struct Message {
    message_id: String,
    from: String,
    message: String,
    #[serde(rename = "isGroup", default)]
    group: bool,
}
pub async fn incoming(
    State(app): State<App>,
    headers: HeaderMap,
    Json(v): Json<Message>,
) -> Result<StatusCode> {
    let secret = setting("MPWA_SECRET")?;
    if secret.len() < 32
        || !bool::from(
            secret.as_bytes().ct_eq(
                headers
                    .get("x-webhook-secret")
                    .map(|v| v.as_bytes())
                    .unwrap_or_default(),
            ),
        )
    {
        return Ok(StatusCode::UNAUTHORIZED);
    }
    if v.group || v.message.trim().to_lowercase() != "cek tagihan" {
        return Ok(StatusCode::NO_CONTENT);
    }
    if v.from.is_empty()
        || !v.from.bytes().all(|b| b.is_ascii_digit())
        || v.message_id.is_empty()
        || v.message_id.len() > 160
    {
        return Ok(StatusCode::BAD_REQUEST);
    }
    let number = v.from.clone();
    let key = v.message_id.clone();
    let result=app.query(move|c|{
        let sum:i64=c.query_row("SELECT coalesce(sum((SELECT sum(amount) FROM lines WHERE bill=b.id)-discount),0) FROM bills b JOIN access a ON a.subscriber=b.subscriber WHERE b.paid_at IS NULL AND a.phone=?",[v.from],|r|r.get(0))?;
        Ok((sum,c.execute("INSERT OR IGNORE INTO incoming_wa(message_id) VALUES(?)",[key])?))
    }).await?;
    if result.1 == 0 {
        return Ok(StatusCode::NO_CONTENT);
    }
    let url = setting("MPWA_URL")?;
    let res=client()?.post(format!("{}/api/send-message",url.trim_end_matches('/'))).header("x-api-key",setting("MPWA_KEY")?).json(&json!({"sender":setting("MPWA_SENDER")?,"number":number,"message":format!("Total tagihan belum lunas Rp {}",result.0)})).send().await;
    if !res.is_ok_and(|v| v.status().is_success()) {
        app.query(move |c| {
            c.execute("DELETE FROM incoming_wa WHERE message_id=?", [v.message_id])?;
            Ok(())
        })
        .await?;
        return Ok(StatusCode::BAD_GATEWAY);
    }
    Ok(StatusCode::OK)
}
pub async fn work(State(app): State<App>, headers: HeaderMap) -> Result<Json<Value>> {
    let key = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .ok_or(Error::Missing)?
        .to_owned();
    app.query(move|c|{
        let (id,_,role,_)=staff::identity(c,&key)?;
        let sql=match role.as_str(){
            "teknisi"=>"SELECT j.id,j.details FROM jobs j WHERE technician=?1 AND completed IS NULL",
            "kasir"=>"SELECT id,CAST((SELECT sum(amount) FROM lines WHERE bill=b.id)-discount AS TEXT) FROM bills b WHERE paid_at IS NULL AND ?1>0",
            _=>"SELECT id,CAST(price AS TEXT) FROM vouchers WHERE agent IS NULL AND ?1>0"
        };
        let data=c.prepare(sql)?.query_map([id],|r|Ok(json!({"id":r.get::<_,i64>(0)?,"value":r.get::<_,String>(1)?})))?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(Json(json!({"role":role,"items":data})))
    }).await
}
pub async fn isolation(app: App) -> std::result::Result<(), Box<dyn std::error::Error>> {
    let Ok(addr) = crate::config::var("ISOLIR_LISTEN") else {
        return Ok(());
    };
    let tcp = tokio::net::TcpListener::bind(addr).await?;
    let page = Router::new().fallback(get(isolated_page)).with_state(app);
    tokio::spawn(async move {
        if let Err(e) = axum::serve(
            tcp,
            page.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        {
            eprintln!("Isolir: {e}");
        }
    });
    Ok(())
}
async fn isolated_page(
    State(app): State<App>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
) -> Result<Response> {
    let ip = peer.ip().to_canonical().to_string();
    app.query(move|c|{
        let company:String=c.query_row("SELECT company FROM preferences",[],|r|r.get(0))?;
        let info:Option<(String,i64)>=c.query_row("SELECT s.name,coalesce((SELECT sum((SELECT sum(amount) FROM lines WHERE bill=b.id)-discount) FROM bills b WHERE b.subscriber=s.id AND b.paid_at IS NULL),0) FROM subscribers s JOIN access_state a ON a.subscriber=s.id JOIN sessions t ON t.username=a.username WHERE a.isolated AND t.ip=?1 AND t.updated>unixepoch()-900 AND (SELECT count(*) FROM sessions WHERE ip=?1 AND updated>unixepoch()-900)=1",[ip],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
        let detail=info.map(|(name,total)|format!("<p>{} · Rp {total}</p>",esc(&name))).unwrap_or_default();
        Ok(([(header::CACHE_CONTROL,"no-store")],page("Layanan terisolir",format!("<section><h2>{}</h2>{detail}<p>Silakan hubungi operator untuk verifikasi layanan.</p></section>",esc(&company)))).into_response())
    }).await
}
