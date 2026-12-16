use crate::{
    App, auth,
    db::{Error, Result},
    web::esc,
};
use axum::{Form, extract::State, response::Html};
use rusqlite::{Connection, params};
use std::{collections::HashMap, sync::OnceLock};
type Map = HashMap<String, String>;
static SETTINGS: OnceLock<Map> = OnceLock::new();
const GROUPS: &[(&str, &str)] = &[
    (
        "MikroTik",
        "ROS_ADDR ROS_USER ROS_PASSWORD ROS_AUTO_DISCONNECT ISOLIR_POOL ISOLIR_PROFILE ISOLIR_LISTEN",
    ),
    (
        "RADIUS",
        "RADIUS_BIND RADIUS_NAS RADIUS_SECRET RADIUS_LEGACY",
    ),
    ("WhatsApp", "MPWA_URL MPWA_KEY MPWA_SENDER MPWA_SECRET"),
    ("QRIS", "QRIS_PAYLOAD QRIS_SECRET"),
    (
        "ACS",
        "ACS_USER ACS_PASSWORD GENIEACS_URL GENIE_SSID_PATH GENIE_KEY_PATH",
    ),
    ("OLT", "OLT_ADDR OLT_OID OLT_GATEWAY OLT_TOKEN"),
];
fn read(c: &Connection) -> Result<Map> {
    let mut q = c.prepare("SELECT name,value FROM integration_config")?;
    Ok(q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<Map>>()?)
}
pub fn load(c: &Connection) -> Result<()> {
    let _ = SETTINGS.set(read(c)?);
    Ok(())
}
pub fn var(name: &str) -> std::result::Result<String, std::env::VarError> {
    match SETTINGS.get().and_then(|s| s.get(name)) {
        Some(v) if v.is_empty() => Err(std::env::VarError::NotPresent),
        Some(v) => Ok(v.clone()),
        None => std::env::var(name),
    }
}
pub fn var_os(name: &str) -> Option<std::ffi::OsString> {
    var(name).ok().map(Into::into)
}
pub async fn form(app: &App) -> Result<String> {
    let values = app.query(|c| read(c)).await?;
    let token = &app.token;
    let mut out = format!(
        "<section><h2>Integrasi</h2><p>Kolom kosong mempertahankan nilai. Hapus menonaktifkan nilai termasuk dari environment. Perubahan berlaku setelah restart layanan. RADIUS memerlukan RADIUS_USERS_FILE di server.</p><form method=post action='/admin/integrations' autocomplete=off><input type=hidden name=token value='{token}'>"
    );
    for (title, keys) in GROUPS {
        out += &format!("<fieldset><legend>{title}</legend>");
        for k in keys.split_whitespace() {
            let v = values
                .get(k)
                .cloned()
                .unwrap_or_else(|| std::env::var(k).unwrap_or_default());
            let secret = [
                "PASSWORD", "KEY", "TOKEN", "SECRET", "PAYLOAD", "URL", "GATEWAY",
            ]
            .iter()
            .any(|s| k.ends_with(s));
            let value = if secret { String::new() } else { esc(&v) };
            let hint = if v.is_empty() {
                "belum diatur"
            } else {
                "tersimpan"
            };
            let typ = if secret { "password" } else { "text" };
            out += &format!(
                "<label>{k}<input type={typ} name='{k}' value='{value}' placeholder='{hint}' autocomplete='new-password'></label><label><input type=checkbox name='clear_{k}'> Hapus</label>"
            );
        }
        out += "</fieldset>";
    }
    out += &format!(
        "<label>Sandi admin<input type=password name=current required></label><button>Simpan integrasi</button></form></section><section><h2>Ganti sandi admin</h2><form action='/admin/password' method=post><input type=hidden name=token value='{token}'><label>Sandi lama<input type=password name=current required></label><label>Sandi baru<input type=password name=new minlength=12 required></label><button>Simpan dan keluar dari semua sesi</button></form></section>"
    );
    Ok(out)
}
pub async fn save(State(app): State<App>, Form(v): Form<Map>) -> Result<Html<String>> {
    if v.get("token") != Some(app.token.as_ref()) || auth::limited() {
        return Err(Error::Input("Muat ulang atau coba lagi nanti."));
    }
    app.query(move |c| {
        let t = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let hash: String = t.query_row("SELECT hash FROM administrator", [], |r| r.get(0))?;
        if !auth::valid(v.get("current").map_or("", String::as_str), &hash) {
            return Err(Error::Input("Sandi salah."));
        }
        for (_, keys) in GROUPS {
            for k in keys.split_whitespace() {
                let x = if v.contains_key(&format!("clear_{k}")) {
                    ""
                } else if let Some(x) = v.get(k).filter(|v| !v.is_empty()) {
                    x.as_str()
                } else {
                    continue;
                };
                if !x.is_empty()
                    && (x.len() > 4096
                        || x.chars().any(char::is_control)
                        || match k {
                            "OLT_ADDR" | "RADIUS_BIND" | "RADIUS_NAS" => {
                                x.parse::<std::net::IpAddr>().is_err()
                            }
                            "ISOLIR_LISTEN" => x.parse::<std::net::SocketAddr>().is_err(),
                            "RADIUS_LEGACY" | "ROS_AUTO_DISCONNECT" => !matches!(x, "0" | "1"),
                            "MPWA_URL" | "GENIEACS_URL" | "OLT_GATEWAY" => !reqwest::Url::parse(x)
                                .is_ok_and(|u| {
                                    matches!(u.scheme(), "https" | "http") && u.host().is_some()
                                }),
                            "RADIUS_SECRET" | "ACS_PASSWORD" => x.len() < 16,
                            _ => false,
                        })
                {
                    return Err(Error::Input(
                        "Periksa IP, port, URL, flag 0/1 dan panjang sandi integrasi.",
                    ));
                }
                t.execute(
                    "INSERT OR REPLACE INTO integration_config VALUES(?,?)",
                    params![k, x],
                )?;
            }
        }
        let settings = read(&t)?;
        let get = |key: &str| {
            settings
                .get(key)
                .cloned()
                .unwrap_or_else(|| std::env::var(key).unwrap_or_default())
        };
        if !get("ACS_USER").is_empty() && get("ACS_PASSWORD").len() < 16 {
            return Err(Error::Input("ACS memerlukan sandi minimal 16 byte."));
        }
        if !get("RADIUS_BIND").is_empty() {
            if get("RADIUS_NAS").parse::<std::net::IpAddr>().is_err()
                || get("RADIUS_SECRET").len() < 16
                || !std::fs::read(get("RADIUS_USERS_FILE"))
                    .ok()
                    .is_some_and(|b| serde_json::from_slice::<Map>(&b).is_ok())
            {
                return Err(Error::Input(
                    "Periksa NAS, secret, dan berkas JSON RADIUS_USERS_FILE di server.",
                ));
            }
        }
        if get("ROS_AUTO_DISCONNECT") == "1"
            && (get("ISOLIR_POOL").is_empty() || get("RADIUS_BIND").is_empty())
        {
            return Err(Error::Input(
                "Pemutusan otomatis memerlukan pool isolir dan RADIUS.",
            ));
        }
        if let Ok(addr) = get("ISOLIR_LISTEN").parse::<std::net::SocketAddr>() {
            if get("BILLING_LISTEN")
                .parse::<std::net::SocketAddr>()
                .map_or(3001, |a| a.port())
                == addr.port()
            {
                return Err(Error::Input("Pisahkan port isolir dari port admin."));
            }
        }
        t.commit()?;
        Ok(())
    })
    .await?;
    Ok(crate::web::page("Integrasi tersimpan","<p>Aktifkan dengan <code>sudo systemctl restart billing-rtrw-rust</code> setelah memeriksa konfigurasi.</p>".into()))
}
