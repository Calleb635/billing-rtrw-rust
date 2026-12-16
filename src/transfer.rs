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
        let mut q=old.prepare("SELECT id,name,package_id,date(expired_at),coalesce(phone,''),nullif(pppoe_username,''),status FROM customers")?;
        let mut rows = q.query([])?;
        while let Some(r) = rows.next()? {
            let id: i64 = r.get(0)?;
            let expiry: Option<String> = r.get(3)?;
            let day = expiry
                .as_ref()
                .and_then(|d| d.get(8..))
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or(0);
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
        let mut q=old.prepare("SELECT id,customer_id,period_year,period_month,amount,status,paid_at,billing_kind FROM invoices")?;
        let mut rows = q.query([])?;
        while let Some(r) = rows.next()? {
            let id: i64 = r.get(0)?;
            let period = format!("{:04}-{:02}", r.get::<_, i32>(2)?, r.get::<_, u32>(3)?);
            let first = chrono::NaiveDate::parse_from_str(&format!("{period}-01"), "%Y-%m-%d")
                .map_err(|_| Error::Input("Periode lama tidak valid."))?;
            let end = (first + chrono::Months::new(1)).pred_opt().unwrap();
            let paid = match r.get::<_, String>(5)?.as_str() {
                "paid" => Some(
                    r.get::<_, Option<String>>(6)?
                        .unwrap_or_else(|| "Lunas sebelum impor".into()),
                ),
                "unpaid" => None,
                _ => return Err(Error::Input("Status invoice lama perlu pemeriksaan.")),
            };
            let key = (r.get::<_, String>(7)? == "one_time").then(|| format!("legacy-{id}"));
            tx.execute("INSERT INTO bills(id,subscriber,period,kind,start,end,paid_at,request_key) VALUES(?1,?2,?3,(SELECT p.kind FROM plans p JOIN subscribers s ON p.id=s.plan_id WHERE s.id=?2),?4,?5,?6,?7)",params![id,r.get::<_,i64>(1)?,period,first.to_string(),end.to_string(),paid,key])?;
            tx.execute(
                "INSERT INTO lines(bill,name,amount) VALUES(?,'Total dari billing lama',?)",
                params![id, r.get::<_, i64>(4)?],
            )?;
        }
    }
    tx.commit()?;
    Ok(())
}
