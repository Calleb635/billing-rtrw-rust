use crate::{
    App,
    db::{self, Error, Result},
    portal,
    web::page,
};
use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use subtle::ConstantTimeEq;

fn crc(data: &[u8]) -> u16 {
    let mut crc = 0xffffu16;
    for &byte in data {
        crc ^= (byte as u16) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            };
        }
    }
    crc
}
fn dynamic(payload: &str, amount: i64) -> Result<String> {
    let invalid = || Error::Input("Payload QRIS statis tidak valid.");
    let split = payload.len().checked_sub(4).ok_or_else(invalid)?;
    let data = payload.get(..split).ok_or_else(invalid)?;
    if !data.starts_with("000201")
        || !data.ends_with("6304")
        || format!("{:04X}", crc(data.as_bytes())) != payload[split..].to_uppercase()
    {
        return Err(invalid());
    }
    let mut rest = &data[..data.len() - 4];
    let mut out = String::new();
    let mut currency = false;
    let mut mode = false;
    while !rest.is_empty() {
        let tag = rest.get(..2).ok_or_else(invalid)?;
        let len = rest
            .get(2..4)
            .and_then(|v| v.parse::<usize>().ok())
            .ok_or_else(invalid)?;
        let part = rest.get(..4 + len).ok_or_else(invalid)?;
        match tag {
            "01" if part == "010211" && !mode => {
                out.push_str("010212");
                mode = true;
            }
            "53" if part == "5303360" && !currency => {
                currency = true;
                out.push_str(part);
                out.push_str(&format!("54{:02}{amount}", amount.to_string().len()));
            }
            "54" | "01" | "53" | "63" => return Err(invalid()),
            _ => out.push_str(part),
        }
        rest = &rest[4 + len..];
    }
    if !currency || !mode || !(1..=9999999999999).contains(&amount) {
        return Err(invalid());
    }
    out.push_str("6304");
    Ok(format!("{}{:04X}", out, crc(out.as_bytes())))
}
async fn qr(app: App, bill: i64, owner: Option<i64>) -> Result<Response> {
    let payload = crate::config::var("QRIS_PAYLOAD")
        .map_err(|_| Error::Input("QRIS belum dikonfigurasi."))?;
    secret()?;
    app.query(move|c|{
        let tx=c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let total:i64=tx.query_row("SELECT (SELECT sum(amount) FROM lines WHERE bill=b.id)-discount FROM bills b WHERE id=?1 AND paid_at IS NULL AND (?2 IS NULL OR subscriber=?2)",params![bill,owner],|r|r.get(0)).optional()?.ok_or(Error::Missing)?;
        if total<=0{return Err(Error::Input("Tidak ada saldo tagihan."));}
        tx.execute("DELETE FROM qris WHERE expires<=unixepoch()",[])?;
        let mut amount=tx.query_row("SELECT amount FROM qris WHERE bill=?",[bill],|r|r.get::<_,i64>(0)).optional()?;
        if amount.is_none(){
            for code in 1..=999{
                if tx.execute("INSERT OR IGNORE INTO qris VALUES(?,?,unixepoch()+900)",params![bill,total+code])?==1{amount=Some(total+code);break;}
            }
        }
        let amount=amount.ok_or(Error::Input("Kode unik habis."))?;
        let text=dynamic(payload.trim(),amount)?;
        let svg=qrcode::QrCode::new(text.as_bytes()).map_err(|_|Error::Input("QR terlalu besar."))?.render::<qrcode::render::svg::Color>().build();
        let minutes:i64=tx.query_row("SELECT (expires-unixepoch()+59)/60 FROM qris WHERE bill=?",[bill],|r|r.get(0))?;
        tx.commit()?;
        Ok(page(&format!("QRIS invoice #{bill}"),format!("<section><p>Tagihan Rp {total} + kode unik Rp {}. Bayar persis Rp {amount}. Sisa waktu sekitar {minutes} menit.</p>{svg}</section>",amount-total)).into_response())
    }).await
}
pub async fn admin(State(app): State<App>, Path(id): Path<i64>) -> Result<Response> {
    qr(app, id, None).await
}
pub async fn customer(
    State(app): State<App>,
    Path(id): Path<i64>,
    headers: HeaderMap,
) -> Result<Response> {
    let sub = portal::owner(&app, portal::cookie(&headers))
        .await?
        .ok_or(Error::Missing)?;
    qr(app, id, Some(sub)).await
}
fn secret() -> Result<String> {
    crate::config::var("QRIS_SECRET")
        .ok()
        .filter(|v| v.len() >= 32)
        .ok_or(Error::Input("Webhook QRIS belum aktif."))
}
#[derive(Deserialize)]
pub struct Payment {
    reference: String,
    invoice: i64,
    amount: i64,
}
fn receive(c: &mut rusqlite::Connection, p: Payment) -> Result<()> {
    let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    if p.reference.trim().is_empty() || p.reference.len() > 128 {
        return Err(Error::Input("Referensi transaksi tidak valid."));
    }
    if let Some(prev) = tx
        .query_row(
            "SELECT bill,amount FROM receipts WHERE reference=?",
            [&p.reference],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)),
        )
        .optional()?
    {
        return if prev == (p.invoice, p.amount) {
            Ok(())
        } else {
            Err(Error::Input("Referensi berbeda."))
        };
    }
    if tx.execute("INSERT INTO receipts(reference,bill,amount) SELECT ?1,q.bill,q.amount FROM qris q JOIN bills b ON b.id=q.bill WHERE q.bill=?2 AND q.amount=?3 AND q.expires>unixepoch() AND b.paid_at IS NULL",params![p.reference,p.invoice,p.amount])?!=1{return Err(Error::Input("Transaksi tidak cocok atau kedaluwarsa."));}
    db::settle(&tx, p.invoice)?;
    tx.commit()?;
    Ok(())
}
pub async fn webhook(
    State(app): State<App>,
    headers: HeaderMap,
    Json(p): Json<Payment>,
) -> Result<StatusCode> {
    let expected = secret()?;
    let provided = headers
        .get("x-webhook-secret")
        .map(|v| v.as_bytes())
        .unwrap_or_default();
    if !bool::from(expected.as_bytes().ct_eq(provided)) {
        return Ok(StatusCode::UNAUTHORIZED);
    }
    app.query(move |c| receive(c, p)).await?;
    Ok(StatusCode::OK)
}
#[test]
fn qris_and_replay() -> Result<()> {
    assert_eq!(crc(b"123456789"), 0x29b1);
    let sample = "00020101021153033605802ID6304";
    let qr = dynamic(&format!("{}{:04X}", sample, crc(sample.as_bytes())), 10001)?;
    assert!(qr.contains("0102125303360540510001"));
    let mut c = rusqlite::Connection::open_in_memory()?;
    db::init(&mut c)?;
    c.execute_batch("INSERT INTO plans VALUES(1,'A',10000,'prabayar');INSERT INTO subscribers VALUES(1,'B',1,15,NULL);")?;
    let id = db::generate(&mut c, 1, "2027-01")?;
    c.execute("INSERT INTO qris VALUES(?,10001,unixepoch()+600)", [id])?;
    let pay = |amount| Payment {
        reference: "abc".into(),
        invoice: id,
        amount,
    };
    assert!(receive(&mut c, pay(10002)).is_err());
    receive(&mut c, pay(10001))?;
    receive(&mut c, pay(10001))?;
    assert_eq!(
        c.query_row("SELECT active_until FROM subscribers", [], |r| r
            .get::<_, String>(0))?,
        "2027-02-15"
    );
    Ok(())
}
