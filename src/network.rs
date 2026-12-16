use crate::{
    App,
    db::{Error, Result},
    web::{esc, options, page},
};
use axum::{
    Form,
    extract::{Path, State},
    response::Html,
};
use serde::Deserialize;
use std::fmt::Write;
use std::time::Duration;
use std::{collections::HashMap, io};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
};
type Record = HashMap<String, String>;
fn unavailable() -> Error {
    Error::Input("Perangkat belum dikonfigurasi atau tidak merespons.")
}
async fn sentence(stream: &mut TcpStream, words: &[&str]) -> io::Result<Vec<Record>> {
    let mut request = Vec::new();
    for word in words {
        let n = word.len();
        if n == 0 || n > 16383 {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        if n < 128 {
            request.push(n as u8);
        } else {
            request.extend_from_slice(&((n as u16) | 0x8000).to_be_bytes());
        }
        request.extend_from_slice(word.as_bytes());
    }
    request.push(0);
    stream.write_all(&request).await?;
    let mut rows = Vec::new();
    let mut budget = 2_000_000usize;
    loop {
        let mut row = Record::new();
        let mut done = false;
        loop {
            let b = stream.read_u8().await?;
            let n = match b {
                0 => break,
                1..=127 => b as usize,
                128..=191 => (((b & 63) as usize) << 8) + stream.read_u8().await? as usize,
                192..=223 => (((b & 31) as usize) << 16) + stream.read_u16().await? as usize,
                _ => return Err(io::ErrorKind::InvalidData.into()),
            };
            budget = budget.checked_sub(n).ok_or(io::ErrorKind::InvalidData)?;
            let mut data = vec![0; n];
            stream.read_exact(&mut data).await?;
            let s = String::from_utf8_lossy(&data);
            match s.as_ref() {
                "!done" => done = true,
                "!trap" | "!fatal" => return Err(io::ErrorKind::PermissionDenied.into()),
                _ => {
                    if let Some((k, v)) = s.strip_prefix('=').and_then(|s| s.split_once('=')) {
                        row.insert(k.to_owned(), v.to_owned());
                    }
                }
            }
        }
        if done {
            return Ok(rows);
        }
        if !row.is_empty() {
            rows.push(row);
        }
    }
}
async fn router(action: &str, username: &str) -> Result<String> {
    let addr = crate::config::var("ROS_ADDR").map_err(|_| unavailable())?;
    let user = crate::config::var("ROS_USER").map_err(|_| unavailable())?;
    let pass = crate::config::var("ROS_PASSWORD").map_err(|_| unavailable())?;
    let mut s = TcpStream::connect(addr).await.map_err(|_| unavailable())?;
    sentence(
        &mut s,
        &[
            "/login",
            &format!("=name={user}"),
            &format!("=password={pass}"),
        ],
    )
    .await
    .map_err(|_| unavailable())?;
    let api = match action {
        "status" => vec![
            "/system/resource/print",
            "=.proplist=version,uptime,cpu-load,free-memory,board-name",
        ],
        "profiles" => vec!["/ppp/profile/print", "=.proplist=name,remote-address"],
        "pools" => vec!["/ip/pool/print", "=.proplist=name,ranges"],
        "hotspot" => vec![
            "/ip/hotspot/user/profile/print",
            "=.proplist=name,rate-limit",
        ],
        "online" | "disconnect" => vec!["/ppp/active/print", "=.proplist=.id,name,address,uptime"],
        _ => return Err(Error::Missing),
    };
    let rows = sentence(&mut s, &api).await.map_err(|_| unavailable())?;
    if action == "disconnect" {
        if username.is_empty() {
            return Err(Error::Input("Username PPPoE belum diatur."));
        }
        let mut count = 0;
        for r in rows
            .iter()
            .filter(|r| r.get("name").is_some_and(|v| v == username))
        {
            let id = r.get(".id").ok_or_else(unavailable)?;
            sentence(&mut s, &["/ppp/active/remove", &format!("=.id={id}")])
                .await
                .map_err(|_| unavailable())?;
            count += 1;
        }
        return Ok(format!("{count} sesi diputus."));
    }
    Ok(serde_json::to_string_pretty(&rows).unwrap_or_default())
}
pub async fn panel(State(app): State<App>) -> Result<Html<String>> {
    let token = app.token.clone();
    app.query(move|c|{
        let mut body=String::new();
        let subs=options(c,"SELECT s.id,s.name FROM subscribers s JOIN access a ON a.subscriber=s.id")?;
        for (action,label) in [("status","Status RouterOS"),("profiles","Profil PPP"),("pools","IP pool"),("hotspot","Profil Hotspot"),("online","Sesi aktif"),("genie","Detail ONU GenieACS"),("olt","Baca OID OLT"),("hsgq","Daftar ONU HSGQ GPON"),("disconnect","Putus sesi PPPoE pelanggan")]{
            write!(body,"<form method=post action='/admin/network/{action}'><input type=hidden name=token value='{token}'>").unwrap();
            if matches!(action,"disconnect"|"genie"){write!(body,"<label>Pelanggan<select name=id required>{subs}</select></label>").unwrap();}
            write!(body,"<button>{label}</button></form>").unwrap();
        }
        if crate::config::var_os("OLT_GATEWAY").is_some(){
            let request=uuid::Uuid::new_v4();
            write!(body,"<section><h2>Provision ONU</h2><form method=post action='/admin/provision'><input type=hidden name=token value='{token}'><input type=hidden name=request value='{request}'><label>Pelanggan<select name=id required>{subs}</select></label><label>Serial<input name=serial required></label><label>PON<input name=pon required></label><label>Profil<input name=profile required></label><button>Kirim ke gateway OLT</button></form></section>").unwrap();
        }
        body+="<section><h2>Inform ONU</h2><table><tr><th>SN</th><th>Vendor</th><th>Model</th><th>Terakhir (UTC)</th><th>Parameter</th></tr>";
        let mut q=c.prepare("SELECT serial,vendor,model,last_seen,measurements FROM onu ORDER BY last_seen DESC")?;
        let mut rows=q.query([])?;
        while let Some(row)=rows.next()?{
            body+="<tr>";
            for col in 0..5{write!(body,"<td>{}</td>",esc(&row.get::<_,String>(col)?)).unwrap();}
            body+="</tr>";
        }
        body+="</table></section>";
        Ok(page("Jaringan",body))
    }).await
}
#[derive(Deserialize)]
pub struct Command {
    token: String,
    id: Option<i64>,
}
pub async fn command(
    State(app): State<App>,
    Path(action): Path<String>,
    Form(v): Form<Command>,
) -> Result<Html<String>> {
    if &v.token != app.token.as_ref() {
        return Err(Error::Input("Muat ulang formulir."));
    }
    let (username, device): (String, String) = if let Some(id) = v.id {
        app.query(move |c| {
            Ok(c.query_row(
                "SELECT coalesce(username,''),device FROM access WHERE subscriber=?",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?)
        })
        .await?
    } else {
        Default::default()
    };
    let data = match action.as_str() {
        "genie" => {
            if device.is_empty() {
                return Err(Error::Input("Atur ID GenieACS."));
            }
            let url = crate::config::var("GENIEACS_URL").map_err(|_| unavailable())?;
            let query = serde_json::json!({"_id":device}).to_string();
            let response = reqwest::Client::new()
                .get(format!("{}/devices", url.trim_end_matches('/')))
                .query(&[
                    ("query", query.as_str()),
                    (
                        "projection",
                        "_id,_lastInform,InternetGatewayDevice.DeviceInfo,Device.DeviceInfo",
                    ),
                ])
                .timeout(Duration::from_secs(8))
                .send()
                .await
                .and_then(|r| r.error_for_status())
                .map_err(|_| unavailable())?;
            response.text().await.map_err(|_| unavailable())?
        }
        "hsgq" => tokio::task::spawn_blocking(hsgq)
            .await
            .map_err(|_| unavailable())??,
        "olt" => tokio::task::spawn_blocking(|| {
            let addr = crate::config::var("OLT_ADDR")
                .map_err(|_| unavailable())?
                .parse::<std::net::IpAddr>()
                .map_err(|_| unavailable())?;
            let oid = crate::config::var("OLT_OID").unwrap_or_else(|_| ".1.3.6.1.2.1.1.1.0".into());
            if !oid.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
                return Err(unavailable());
            }
            let result = std::process::Command::new("snmpget")
                .args(["-v2c", "-t", "2", "-r", "1", &addr.to_string(), &oid])
                .output()
                .map_err(|_| unavailable())?;
            if !result.status.success() {
                return Err(unavailable());
            }
            Ok(String::from_utf8_lossy(&result.stdout).to_string())
        })
        .await
        .map_err(|_| unavailable())??,
        _ => tokio::time::timeout(Duration::from_secs(8), router(&action, &username))
            .await
            .map_err(|_| unavailable())??,
    };
    Ok(page(
        "Hasil pemeriksaan",
        format!(
            "<section><pre>{}</pre><a href='/admin/network'>Kembali</a></section>",
            esc(&data)
        ),
    ))
}

async fn reconcile(app: &App) -> Result<()> {
    let changes=app.query(|c|{
        c.execute("INSERT OR IGNORE INTO access_snapshot(subscriber,username,isolated) SELECT subscriber,username,0 FROM access_state WHERE username IS NOT NULL",[])?;
        let mut q=c.prepare("SELECT v.subscriber,v.username,v.isolated FROM access_state v JOIN access_snapshot s ON s.subscriber=v.subscriber WHERE v.username IS NOT NULL AND (v.isolated!=s.isolated OR s.username!=v.username) AND s.retry<=unixepoch() LIMIT 30")?;
        Ok(q.query_map([],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?,r.get::<_,bool>(2)?)))?.collect::<rusqlite::Result<Vec<_>>>()?)
    }).await?;
    for (id, name, isolated) in changes {
        let ok = matches!(
            tokio::time::timeout(Duration::from_secs(8), router("disconnect", &name)).await,
            Ok(Ok(_))
        );
        app.query(move |c| {
            if ok {
                c.execute(
                    "UPDATE access_snapshot SET username=?, isolated=?,retry=0 WHERE subscriber=?",
                    rusqlite::params![name, isolated, id],
                )?;
            } else {
                c.execute(
                    "UPDATE access_snapshot SET retry=unixepoch()+300 WHERE subscriber=?",
                    [id],
                )?;
            }
            Ok(())
        })
        .await?;
        if !ok {
            return Err(unavailable());
        }
    }
    Ok(())
}
pub async fn monitor(app: App) {
    loop {
        let delay = if let Err(e) = reconcile(&app).await {
            eprintln!("Sinkronisasi sesi ditunda: {e:?}");
            300
        } else {
            5
        };
        tokio::time::sleep(Duration::from_secs(delay)).await;
    }
}

fn hsgq() -> Result<String> {
    let addr = crate::config::var("OLT_ADDR")
        .map_err(|_| unavailable())?
        .parse::<std::net::IpAddr>()
        .map_err(|_| unavailable())?;
    let mut rows = std::collections::BTreeMap::<String, [String; 6]>::new();
    for (i, col) in [15, 2, 3, 19, 13, 23].iter().enumerate() {
        let root = format!(".1.3.6.1.4.1.50224.3.12.2.1.{col}");
        let result = std::process::Command::new("timeout")
            .args([
                "10",
                "snmpbulkwalk",
                "-v2c",
                "-On",
                "-t",
                "2",
                "-r",
                "1",
                &addr.to_string(),
                &root,
            ])
            .output()
            .map_err(|_| Error::Input("Pasang paket snmp dan coreutils."))?;
        if result.status.success() {
            for line in String::from_utf8_lossy(&result.stdout).lines() {
                let Some((oid, val)) = line.split_once(" = ") else {
                    continue;
                };
                let Some(index) = oid.strip_prefix(&format!("{root}.")) else {
                    continue;
                };
                if index.is_empty()
                    || !index.bytes().all(|b| b.is_ascii_digit() || b == b'.')
                    || val.starts_with("No Such")
                    || val.starts_with("No more")
                {
                    continue;
                }
                if i == 0 || rows.contains_key(index) {
                    rows.entry(index.into()).or_default()[i] = val.to_string()
                }
            }
        }
        if rows.is_empty() {
            return Err(Error::Input(
                "SN ONU tidak ditemukan. Periksa snmpbulkwalk, kredensial dan dukungan OID 50224.",
            ));
        }
    }
    let mut out = "Indeks | Serial | Nama | Status | Jarak | Firmware | Uptime\n".to_string();
    for (k, v) in rows {
        out += &format!("{} | {}\n", k, v.join(" | "))
    }
    Ok(out)
}
