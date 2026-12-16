use crate::{
    App,
    db::{Error, Result},
};
use hmac::{Hmac, Mac};
use md5::{Digest, Md5};
use rusqlite::OptionalExtension;
use std::net::IpAddr;
use subtle::ConstantTimeEq;
use tokio::net::UdpSocket;

fn attribute(bytes: &[u8], kind: u8) -> Option<&[u8]> {
    let mut data = bytes;
    let mut found = None;
    while !data.is_empty() {
        let n = *data.get(1)? as usize;
        if n < 2 || n > data.len() {
            return None;
        }
        if data[0] == kind {
            if found.is_some() {
                return None;
            }
            found = Some(&data[2..n]);
        }
        data = &data[n..];
    }
    found
}
fn pap_matches(encrypted: &[u8], secret: &[u8], auth: &[u8], password: &str) -> bool {
    if encrypted.is_empty()
        || encrypted.len() > 128
        || encrypted.len() % 16 != 0
        || password.is_empty()
    {
        return false;
    }
    let mut clear = Vec::new();
    let mut previous = auth;
    for chunk in encrypted.chunks_exact(16) {
        let mask = Md5::new()
            .chain_update(secret)
            .chain_update(previous)
            .finalize();
        clear.extend(chunk.iter().zip(mask).map(|(b, m)| b ^ m));
        previous = chunk;
    }
    while clear.last() == Some(&0) {
        clear.pop();
    }
    bool::from(clear.as_slice().ct_eq(password.as_bytes()))
}
fn verify_message(req: &[u8], secret: &[u8]) -> bool {
    let mut pos = 20;
    let mut offset = None;
    while pos < req.len() {
        let Some(&len) = req.get(pos + 1) else {
            return false;
        };
        if len < 2 || pos + len as usize > req.len() {
            return false;
        }
        if req[pos] == 80 {
            if len != 18 || offset.is_some() {
                return false;
            }
            offset = Some(pos + 2);
        }
        pos += len as usize;
    }
    let Some(start) = offset else {
        return crate::config::var("RADIUS_LEGACY").as_deref() == Ok("1");
    };
    let mut mac = Hmac::<Md5>::new_from_slice(secret).unwrap();
    mac.update(&req[..start]);
    mac.update(&[0; 16]);
    mac.update(&req[start + 16..]);
    mac.verify_slice(&req[start..start + 16]).is_ok()
}
fn response(code: u8, request: &[u8], attrs: &[u8], secret: &[u8]) -> Vec<u8> {
    let mut out = vec![code, request[1]];
    let signed = code == 2 || code == 3;
    let len = 20 + attrs.len() + if signed { 18 } else { 0 };
    out.extend_from_slice(&(len as u16).to_be_bytes());
    out.extend_from_slice(&request[4..20]);
    if signed {
        out.extend_from_slice(&[80, 18]);
        out.extend_from_slice(&[0; 16]);
    }
    out.extend_from_slice(attrs);
    if signed {
        let mut mac = Hmac::<Md5>::new_from_slice(secret).unwrap();
        mac.update(&out);
        out[22..38].copy_from_slice(&mac.finalize().into_bytes());
    }
    let digest = Md5::new()
        .chain_update(&out)
        .chain_update(secret)
        .finalize();
    out[4..20].copy_from_slice(&digest);
    out
}
pub fn isolated(c: &rusqlite::Connection, id: i64) -> Result<bool> {
    Ok(c.query_row(
        "SELECT isolated FROM access_state WHERE subscriber=?",
        [id],
        |r| r.get(0),
    )?)
}
fn accept_attrs(profile: &str, pool: &str) -> Result<Vec<u8>> {
    let mut attrs = Vec::new();
    if !profile.is_empty() {
        if profile.len() > 200 {
            return Err(Error::Input("Profil terlalu panjang."));
        }
        attrs.extend_from_slice(&[
            26,
            (8 + profile.len()) as u8,
            0,
            0,
            58,
            140,
            3,
            (profile.len() + 2) as u8,
        ]);
        attrs.extend_from_slice(profile.as_bytes());
    }
    if !pool.is_empty() {
        if pool.len() > 200 || pool == "0.0.0.0" {
            return Err(Error::Input("Pool tidak valid."));
        }
        attrs.extend_from_slice(&[88, (pool.len() + 2) as u8]);
        attrs.extend_from_slice(pool.as_bytes());
    }
    Ok(attrs)
}
async fn serve(
    app: App,
    socket: UdpSocket,
    accounting: bool,
    nas: IpAddr,
    secret: String,
    users: std::collections::HashMap<String, String>,
) {
    let mut buf = [0u8; 4097];
    while let Ok((size, peer)) = socket.recv_from(&mut buf).await {
        if peer.ip() != nas
            || !(20..=4096).contains(&size)
            || u16::from_be_bytes([buf[2], buf[3]]) as usize != size
        {
            continue;
        }
        let req = &buf[..size];
        let fields = &req[20..];
        let Some(username) = attribute(fields, 1)
            .and_then(|b| std::str::from_utf8(b).ok())
            .map(str::to_owned)
        else {
            continue;
        };
        let secret = secret.as_bytes();
        let out = if accounting {
            if req[0] != 4 {
                continue;
            }
            let digest = Md5::new()
                .chain_update(&req[..4])
                .chain_update([0u8; 16])
                .chain_update(fields)
                .chain_update(secret)
                .finalize();
            if !bool::from(req[4..20].ct_eq(digest.as_slice())) {
                continue;
            }
            let Some(status) = attribute(fields, 40)
                .and_then(|v| <[u8; 4]>::try_from(v).ok())
                .map(u32::from_be_bytes)
            else {
                continue;
            };
            let Some(session) = attribute(fields, 44).map(|b| b.to_vec()) else {
                continue;
            };
            let ip = attribute(fields, 8)
                .and_then(|v| <[u8; 4]>::try_from(v).ok())
                .map(std::net::Ipv4Addr::from)
                .filter(|v| !v.is_unspecified())
                .map(|v| v.to_string());
            if app.query(move|c|{
                if status==2{c.execute("DELETE FROM sessions WHERE username=? AND session=?",rusqlite::params![username,session])?;}
                else if matches!(status,1|3){c.execute("INSERT INTO sessions VALUES(?,?,?,unixepoch()) ON CONFLICT(username,session) DO UPDATE SET ip=coalesce(excluded.ip,ip),updated=unixepoch()",rusqlite::params![username,session,ip])?;}
                Ok(())
            }).await.is_err(){continue;}
            response(5, req, &[], secret)
        } else {
            if req[0] != 1 || attribute(fields, 79).is_some() || !verify_message(req, secret) {
                continue;
            }
            let valid = users.get(&username).is_some_and(|pass| {
                match (attribute(fields, 2), attribute(fields, 3)) {
                    (Some(value), None) => pap_matches(value, secret, &req[4..20], pass),
                    (None, Some(chap)) if chap.len() == 17 && !pass.is_empty() => {
                        let challenge = attribute(fields, 60).unwrap_or(&req[4..20]);
                        let expected = Md5::new()
                            .chain_update(&chap[..1])
                            .chain_update(pass.as_bytes())
                            .chain_update(challenge)
                            .finalize();
                        bool::from(chap[1..].ct_eq(expected.as_slice()))
                    }
                    _ => false,
                }
            });
            let attrs = if valid {
                app.query(move |c| {
                    let (id, profile, pool): (i64, String, String) = c
                        .query_row(
                            "SELECT subscriber,profile,pool FROM access WHERE username=?",
                            [username],
                            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                        )
                        .optional()?
                        .ok_or(Error::Missing)?;
                    if isolated(c, id)? {
                        let pool = crate::config::var("ISOLIR_POOL")
                            .ok()
                            .filter(|s| !s.is_empty())
                            .ok_or(Error::Missing)?;
                        accept_attrs(
                            &crate::config::var("ISOLIR_PROFILE").unwrap_or_default(),
                            &pool,
                        )
                    } else {
                        accept_attrs(&profile, &pool)
                    }
                })
                .await
                .ok()
            } else {
                None
            };
            match attrs {
                Some(a) => response(2, req, &a, secret),
                None => response(3, req, &[], secret),
            }
        };
        let _ = socket.send_to(&out, peer).await;
    }
}
pub async fn start(app: App) -> std::result::Result<(), Box<dyn std::error::Error>> {
    let Ok(bind) = crate::config::var("RADIUS_BIND") else {
        return Ok(());
    };
    let ip: IpAddr = bind.parse()?;
    let nas: IpAddr = crate::config::var("RADIUS_NAS")?.parse()?;
    let secret = crate::config::var("RADIUS_SECRET")?;
    if secret.len() < 16 {
        return Err("RADIUS_SECRET minimal 16 byte".into());
    }
    let users: std::collections::HashMap<String, String> =
        serde_json::from_slice(&std::fs::read(crate::config::var("RADIUS_USERS_FILE")?)?)?;
    for (port, acct) in [(1812, false), (1813, true)] {
        let socket = UdpSocket::bind((ip, port)).await?;
        tokio::spawn(serve(
            app.clone(),
            socket,
            acct,
            nas,
            secret.clone(),
            users.clone(),
        ));
    }
    Ok(())
}
#[test]
fn dynamic_pool() -> Result<()> {
    let data = accept_attrs("Fiber", "pool-utama")?;
    assert_eq!(attribute(&data, 88), Some(&b"pool-utama"[..]));
    assert_eq!(attribute(&data, 8), None);
    assert!(accept_attrs("", "0.0.0.0").is_err());
    Ok(())
}
