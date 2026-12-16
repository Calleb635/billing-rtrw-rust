use crate::{
    App,
    db::{Error, Result},
};
use axum::{extract::State, http::header, response::IntoResponse};
use rusqlite::{Connection, OpenFlags, params};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Serialize, Deserialize)]
struct Customer {
    name: String,
    plan: String,
    day: u32,
    phone: String,
    username: String,
}
pub async fn export(State(app): State<App>) -> Result<impl IntoResponse> {
    let bytes=app.query(|c|{
        let mut w=csv::Writer::from_writer(Vec::new());
        let mut q=c.prepare("SELECT s.name,p.name,s.due_day,coalesce(a.phone,''),coalesce(a.username,'') FROM subscribers s JOIN plans p ON p.id=s.plan_id LEFT JOIN access a ON a.subscriber=s.id ORDER BY s.id")?;
        let mut rows=q.query([])?;
        while let Some(r)=rows.next()?{
            let safe=|i|->rusqlite::Result<String>{let s:String=r.get(i)?;Ok(if s.starts_with(['=','+','-','@','\t','\r']){format!("'{s}")}else{s})};
            w.serialize(Customer{name:safe(0)?,plan:safe(1)?,day:r.get(2)?,phone:safe(3)?,username:safe(4)?}).map_err(|_|Error::Input("CSV gagal dibuat."))?;
        }
        w.into_inner().map_err(|_|Error::Input("CSV gagal dibuat."))
    }).await?;
    Ok((
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=pelanggan.csv",
            ),
        ],
        bytes,
    ))
}
pub fn import(c: &mut Connection, mode: &str, path: &Path) -> Result<()> {
    let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    if mode == "import-csv" {
        let mut csv =
            csv::Reader::from_path(path).map_err(|_| Error::Input("Berkas CSV gagal dibuka."))?;
        for record in csv.deserialize::<Customer>() {
            let row = record.map_err(|_| Error::Input("CSV tidak valid."))?;
            if row.name.trim().is_empty() || !row.phone.bytes().all(|v| v.is_ascii_digit()) {
                return Err(Error::Input("Periksa nama dan nomor."));
            }
            tx.execute("INSERT INTO subscribers(name,plan_id,due_day) VALUES(?,(SELECT id FROM plans WHERE name=?),?)",params![row.name,row.plan,row.day])?;
            tx.execute(
                "INSERT INTO access(subscriber,phone,username) VALUES(?,?,nullif(?,''))",
                params![tx.last_insert_rowid(), row.phone, row.username],
            )?;
        }
    } else {
        if tx.query_row("SELECT EXISTS(SELECT 1 FROM plans UNION ALL SELECT 1 FROM subscribers UNION ALL SELECT 1 FROM catalog)",[],|r|r.get::<_,bool>(0))?{return Err(Error::Input("Impor lama perlu tujuan kosong."));}
        let old = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        old.execute_batch("BEGIN")?;
        let mut q = old.prepare("SELECT id,name,price,billing_type,duration_days FROM packages")?;
        let mut rows = q.query([])?;
        while let Some(r) = rows.next()? {
            let kind = match r.get::<_, String>(3)?.as_str() {
                "prepaid" | "prabayar" => "prabayar",
                "postpaid" | "pascabayar" => "pascabayar",
                _ => return Err(Error::Input("Jenis paket tidak dikenal.")),
            };
            if r.get::<_, Option<i64>>(4)?.unwrap_or(0) > 0 {
                return Err(Error::Input("Paket durasi harian perlu pemetaan manual."));
            }
            tx.execute(
                "INSERT INTO plans VALUES(?,?,?,?)",
                params![
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    kind
                ],
            )?;
        }
        let mut q=old.prepare("SELECT id,name,package_id,date(expired_at),coalesce(phone,''),nullif(pppoe_username,''),status,* FROM customers")?;
        let mut rows = q.query([])?;
        while let Some(r) = rows.next()? {
            let id: i64 = r.get(0)?;
            let expiry: Option<String> = r.get(3)?;
            let prepaid: bool = tx.query_row(
                "SELECT kind='prabayar' FROM plans WHERE id=?",
                [r.get::<_, i64>(2)?],
                |r| r.get(0),
            )?;
            let day = if prepaid {
                r.get::<_, Option<u32>>("prepaid_renewal_day")
                    .ok()
                    .flatten()
                    .filter(|d| *d > 0)
                    .or_else(|| {
                        use chrono::Datelike;
                        let date = expiry.as_ref()?.parse::<chrono::NaiveDate>().ok()?;
                        (date.succ_opt()?.month() == date.month()).then_some(date.day())
                    })
                    .unwrap_or(0)
            } else {
                r.get::<_, Option<u32>>("isolate_day")
                    .ok()
                    .flatten()
                    .filter(|d| *d > 0)
                    .unwrap_or(10)
            };
            tx.execute(
                "INSERT INTO subscribers VALUES(?,?,?,?,?)",
                params![id, r.get::<_, String>(1)?, r.get::<_, i64>(2)?, day, expiry],
            )?;
            tx.execute(
                "INSERT INTO access(subscriber,phone,username,suspended) VALUES(?,?,?,?)",
                params![
                    id,
                    r.get::<_, String>(4)?,
                    r.get::<_, Option<String>>(5)?,
                    r.get::<_, String>(6)? != "active"
                ],
            )?;
        }
        old.prepare("SELECT id,name,kind,price FROM billing_catalog")?
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)?,
                ))
            })?
            .try_for_each(|row| -> Result<()> {
                let (id, name, kind, price) = row?;
                tx.execute(
                    "INSERT INTO catalog VALUES(?,?,?,?)",
                    params![
                        id,
                        name,
                        if kind == "service" { "layanan" } else { &kind },
                        price
                    ],
                )?;
                Ok(())
            })?;
        let mut q=old.prepare("SELECT customer_id,name,quantity*price,frequency FROM customer_custom_charges UNION ALL SELECT c.customer_id,i.name,i.price,'monthly' FROM customer_billing_items c JOIN billing_catalog i ON c.item_id=i.id")?;
        let mut rows = q.query([])?;
        while let Some(r) = rows.next()? {
            tx.execute(
                "INSERT INTO charges(subscriber,name,amount,frequency) VALUES(?,?,?,?)",
                params![
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    if r.get::<_, String>(3)? == "monthly" {
                        "bulanan"
                    } else {
                        "sekali"
                    }
                ],
            )?;
        }
        let mut q = old.prepare("SELECT * FROM invoices")?;
        let mut rows = q.query([])?;
        while let Some(r) = rows.next()? {
            let id: i64 = r.get("id")?;
            let mut obj = serde_json::Map::new();
            for name in r.as_ref().column_names() {
                use rusqlite::types::Value;
                let value = match r.get::<_, Value>(name)? {
                    Value::Null => serde_json::Value::Null,
                    Value::Integer(n) => n.into(),
                    Value::Real(n) => n.into(),
                    Value::Text(s) => s.into(),
                    Value::Blob(v) => serde_json::json!(v),
                };
                obj.insert(name.into(), value);
            }
            let snapshot = serde_json::Value::Object(obj);
            tx.execute(
                "INSERT INTO legacy_invoices VALUES(?,?)",
                params![id, snapshot.to_string()],
            )?;
            let period = format!(
                "{:04}-{:02}",
                r.get::<_, i32>("period_year")?,
                r.get::<_, u32>("period_month")?
            );
            let first = chrono::NaiveDate::parse_from_str(&format!("{period}-01"), "%Y-%m-%d")
                .map_err(|_| Error::Input("Periode tidak valid."))?;
            let (first, end) = snapshot["usage_period"]
                .as_str()
                .and_then(legacy_period)
                .unwrap_or_else(|| (first, (first + chrono::Months::new(1)).pred_opt().unwrap()));
            let paid = match r.get::<_, String>("status")?.as_str() {
                "paid" => Some(
                    r.get::<_, Option<String>>("paid_at")?
                        .unwrap_or_else(|| "Lunas sebelum impor".into()),
                ),
                "unpaid" => None,
                "cancelled" | "canceled" | "void" => continue,
                _ => return Err(Error::Input("Status invoice lama perlu pemeriksaan.")),
            };
            let key = match snapshot["billing_kind"].as_str().unwrap_or("monthly") {
                "one_time" => Some(format!("legacy-{id}")),
                "monthly" => None,
                _ => return Err(Error::Input("Jenis tagihan tidak dikenal.")),
            };
            let kind = match snapshot["package_billing_type"].as_str() {
                Some("prepaid" | "prabayar") => Some("prabayar"),
                Some("postpaid" | "pascabayar") => Some("pascabayar"),
                _ => None,
            };
            tx.execute("INSERT INTO bills(id,subscriber,period,kind,start,end,paid_at,request_key) VALUES(?1,?2,?3,coalesce(?8,(SELECT p.kind FROM plans p JOIN subscribers s ON p.id=s.plan_id WHERE s.id=?2)),?4,?5,?6,?7)",params![id,r.get::<_,i64>("customer_id")?,period,first.to_string(),end.to_string(),paid,key,kind])?;
            let net: i64 = r.get("amount")?;
            let bad =
                || Error::Input("Rincian atau total tagihan lama tidak cocok. Impor dibatalkan.");
            let items: Vec<serde_json::Value> = match snapshot["line_items"].as_str().map(str::trim)
            {
                None | Some("") => vec![],
                Some(s) => serde_json::from_str(s).map_err(|_| bad())?,
            };
            let (mut gross, mut discount) = (0i64, 0i64);
            for item in items {
                let amount = item["amount"].as_i64().ok_or_else(bad)?;
                if item["kind"] == "admin_discount" && amount <= 0 {
                    discount = discount.checked_sub(amount).ok_or_else(bad)?;
                    continue;
                }
                if amount < 0 {
                    return Err(bad());
                }
                gross = gross.checked_add(amount).ok_or_else(bad)?;
                let name = item["name"]
                    .as_str()
                    .filter(|s| !s.trim().is_empty())
                    .ok_or_else(bad)?;
                tx.execute(
                    "INSERT INTO lines(bill,name,amount) VALUES(?,?,?)",
                    params![id, name, amount],
                )?;
            }
            if net < 0 {
                return Err(bad());
            }
            if gross == 0
                && discount == 0
                && !tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM lines WHERE bill=?)",
                    [id],
                    |r| r.get::<_, bool>(0),
                )?
            {
                tx.execute(
                    "INSERT INTO lines(bill,name,amount) VALUES(?,'Total dari billing lama',?)",
                    params![id, net],
                )?;
            } else if gross - discount != net {
                return Err(bad());
            }
            tx.execute(
                "UPDATE bills SET discount=? WHERE id=?",
                params![discount, id],
            )?;
        }
    }
    tx.commit()?;
    Ok(())
}

fn legacy_period(text: &str) -> Option<(chrono::NaiveDate, chrono::NaiveDate)> {
    fn parse(s: &str) -> Option<chrono::NaiveDate> {
        if let Ok(date) = s.trim().parse() {
            return Some(date);
        }
        let mut words = s.split_whitespace();
        let day = words.next()?.parse().ok()?;
        let name = words.next()?;
        let month = [
            "Januari",
            "Februari",
            "Maret",
            "April",
            "Mei",
            "Juni",
            "Juli",
            "Agustus",
            "September",
            "Oktober",
            "November",
            "Desember",
        ]
        .iter()
        .position(|m| m.eq_ignore_ascii_case(name))?
            + 1;
        let year = words.next()?.parse().ok()?;
        if words.next().is_some() {
            return None;
        }
        chrono::NaiveDate::from_ymd_opt(year, month as u32, day)
    }
    let (a, b) = text.split_once('–').or_else(|| text.split_once(" - "))?;
    let pair = (parse(a)?, parse(b)?);
    (pair.0 <= pair.1).then_some(pair)
}

#[test]
fn imported_renewal() -> Result<()> {
    let mut c = Connection::open_in_memory()?;
    crate::db::init(&mut c)?;
    let (start, end) = legacy_period("15 Januari 2027 – 15 Februari 2027").unwrap();
    c.execute_batch("INSERT INTO plans VALUES(1,'Fiber',100000,'prabayar');INSERT INTO subscribers VALUES(1,'Uji',1,15,'2027-01-15');")?;
    c.execute("INSERT INTO bills(id,subscriber,period,kind,start,end) VALUES(1,1,'2027-01','prabayar',?,?)",params![start.to_string(),end.to_string()])?;
    crate::db::pay(&mut c, 1)?;
    assert_eq!(
        c.query_row("SELECT active_until FROM subscribers", [], |r| r
            .get::<_, String>(0))?,
        "2027-02-15"
    );
    Ok(())
}
