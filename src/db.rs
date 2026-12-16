use chrono::{Datelike, Months, NaiveDate};
use rusqlite::{Connection, OptionalExtension, params};
use std::path::Path;

pub type Result<T> = std::result::Result<T, Error>;
#[derive(Debug)]
pub enum Error {
    Missing,
    Input(&'static str),
    Db(rusqlite::Error),
}
impl From<rusqlite::Error> for Error {
    fn from(value: rusqlite::Error) -> Self {
        Self::Db(value)
    }
}
pub fn open(path: &Path) -> Result<Connection> {
    let c = Connection::open(path)?;
    c.busy_timeout(std::time::Duration::from_secs(5))?;
    c.pragma_update(None, "foreign_keys", true)?;
    Ok(c)
}
pub fn init(c: &mut Connection) -> Result<()> {
    let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let app: i64 = tx.query_row("PRAGMA application_id", [], |r| r.get(0))?;
    let tables: i64 = tx.query_row(
        "SELECT count(*) FROM sqlite_master WHERE type='table'",
        [],
        |r| r.get(0),
    )?;
    if app != 1381257815 && (app != 0 || tables != 0) {
        return Err(Error::Input("Gunakan database khusus billing Rust."));
    }
    let version: i64 = tx.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if version > 2 {
        return Err(Error::Input("Versi database lebih baru dari aplikasi."));
    }
    tx.execute_batch(include_str!("schema.sql"))?;
    tx.pragma_update(None, "application_id", 1381257815)?;
    tx.pragma_update(None, "user_version", 2)?;
    tx.commit()?;
    Ok(())
}
fn month(period: &str) -> Result<NaiveDate> {
    let e = || Error::Input("Periode harus YYYY-MM.");
    let date = NaiveDate::parse_from_str(&format!("{period}-01"), "%Y-%m-%d").map_err(|_| e())?;
    if !(1900..=9998).contains(&date.year()) || date.format("%Y-%m").to_string() != period {
        return Err(e());
    }
    Ok(date)
}
fn anchor(month: NaiveDate, day: u32) -> NaiveDate {
    let last = (month + Months::new(1)).pred_opt().unwrap();
    month.with_day(day.min(last.day())).unwrap()
}
pub fn generate(c: &mut Connection, id: i64, period: &str) -> Result<i64> {
    let base = month(period)?;
    let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    if let Some(existing) = tx
        .query_row(
            "SELECT id FROM bills WHERE subscriber=?1 AND period=?2 AND request_key IS NULL",
            params![id, period],
            |r| r.get(0),
        )
        .optional()?
    {
        return Ok(existing);
    }
    let (name,price,kind,day):(String,i64,String,u32)=tx.query_row(
        "SELECT p.name,p.price,p.kind,s.due_day FROM subscribers s JOIN plans p ON p.id=s.plan_id WHERE s.id=?",
        [id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).optional()?.ok_or(Error::Input("Pelanggan tidak ditemukan."))?;
    let start_month = if kind == "prabayar" {
        base
    } else {
        base - Months::new(1)
    };
    let (start, end) = if day == 0 {
        (base, (base + Months::new(1)).pred_opt().unwrap())
    } else {
        (
            anchor(start_month, day),
            anchor(start_month + Months::new(1), day),
        )
    };
    tx.execute(
        "INSERT INTO bills(subscriber,period,kind,start,end) VALUES(?,?,?,?,?)",
        params![id, period, kind, start.to_string(), end.to_string()],
    )?;
    let bill = tx.last_insert_rowid();
    tx.execute(
        "INSERT INTO lines(bill,name,amount) VALUES(?,?,?)",
        params![bill, name, price],
    )?;
    tx.execute("INSERT INTO lines(bill,name,amount) SELECT ?,name,amount FROM charges WHERE subscriber=? AND (frequency='bulanan' OR consumed=0) ORDER BY id",params![bill,id])?;
    tx.execute(
        "UPDATE charges SET consumed=1 WHERE subscriber=? AND frequency='sekali' AND consumed=0",
        [id],
    )?;
    tx.commit()?;
    Ok(bill)
}
pub fn discount(c: &Connection, id: i64, amount: i64) -> Result<()> {
    if amount<0 || c.execute("UPDATE bills SET discount=?1 WHERE id=?2 AND NOT EXISTS (SELECT 1 FROM qris WHERE bill=?2 AND expires>unixepoch()) AND paid_at IS NULL AND ?1<=(SELECT sum(amount) FROM lines WHERE bill=?2)",params![amount,id])?!=1 {return Err(Error::Input("Periksa nominal diskon dan status tagihan."));}
    Ok(())
}
pub fn pay(c: &mut Connection, id: i64) -> Result<()> {
    let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    settle(&tx, id)?;
    tx.commit()?;
    Ok(())
}
pub fn settle(tx: &Connection, id: i64) -> Result<()> {
    let (sub, end, kind, paid, monthly): (i64, String, String, Option<String>, bool) = tx
        .query_row(
            "SELECT subscriber,end,kind,paid_at,request_key IS NULL FROM bills WHERE id=?",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()?
        .ok_or(Error::Input("Tagihan tidak ditemukan."))?;
    if paid.is_none() {
        tx.execute(
            "UPDATE bills SET paid_at=CURRENT_TIMESTAMP WHERE id=?",
            [id],
        )?;
        if monthly && kind == "prabayar" {
            tx.execute("UPDATE subscribers SET active_until=?1 WHERE id=?2 AND (active_until IS NULL OR active_until<?1)",params![end,sub])?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn monthly_cycle_discount_and_payment_retry() -> Result<()> {
        let mut db = Connection::open_in_memory()?;
        db.pragma_update(None, "foreign_keys", true)?;
        init(&mut db)?;
        db.execute_batch("INSERT INTO plans VALUES(1,'Fiber',100000,'prabayar');
            INSERT INTO subscribers VALUES(1,'Pelanggan',1,15,NULL);
            INSERT INTO charges VALUES(1,1,'Pasang',30000,'sekali',0),(2,1,'Modem',10000,'bulanan',0);")?;
        let jan = generate(&mut db, 1, "2027-01")?;
        assert_eq!(jan, generate(&mut db, 1, "2027-01")?);
        assert_eq!(
            db.query_row("SELECT sum(amount) FROM lines WHERE bill=?", [jan], |r| r
                .get::<_, i64>(
                0
            ))?,
            140000
        );
        assert!(discount(&db, jan, 140001).is_err());
        discount(&db, jan, 15000)?;
        pay(&mut db, jan)?;
        pay(&mut db, jan)?;
        assert!(discount(&db, jan, 0).is_err());
        assert_eq!(
            db.query_row("SELECT active_until FROM subscribers", [], |r| r
                .get::<_, String>(0))?,
            "2027-02-15"
        );
        let feb = generate(&mut db, 1, "2027-02")?;
        assert_eq!(
            db.query_row("SELECT sum(amount) FROM lines WHERE bill=?", [feb], |r| r
                .get::<_, i64>(
                0
            ))?,
            110000
        );
        pay(&mut db, feb)?;
        pay(&mut db, jan)?;
        assert_eq!(
            db.query_row("SELECT active_until FROM subscribers", [], |r| r
                .get::<_, String>(0))?,
            "2027-03-15"
        );
        init(&mut db)?;
        Ok(())
    }
    #[test]
    fn postpaid_leap_year_and_unknown_database() -> Result<()> {
        let mut db = Connection::open_in_memory()?;
        init(&mut db)?;
        db.execute_batch("INSERT INTO plans VALUES(1,'Fiber',100000,'pascabayar'); INSERT INTO subscribers VALUES(1,'A',1,31,NULL);")?;
        let id = generate(&mut db, 1, "2028-03")?;
        assert_eq!(
            db.query_row(
                "SELECT start || '/' || end FROM bills WHERE id=?",
                [id],
                |r| r.get::<_, String>(0)
            )?,
            "2028-02-29/2028-03-31"
        );
        assert!(generate(&mut db, 1, "2028-13").is_err());
        let mut other = Connection::open_in_memory()?;
        other.execute("CREATE TABLE customers (id INTEGER)", [])?;
        assert!(init(&mut other).is_err());
        Ok(())
    }
}

pub fn issue_once(
    c: &mut Connection,
    subscriber: i64,
    item: i64,
    quantity: i64,
    period: &str,
    key: &str,
) -> Result<i64> {
    let first = month(period)?;
    if uuid::Uuid::parse_str(key).is_err() || !(1..=9999).contains(&quantity) {
        return Err(Error::Input("Jumlah atau kode formulir tidak valid."));
    }
    let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    if let Some((id, owner)) = tx
        .query_row(
            "SELECT id,subscriber FROM bills WHERE request_key=?",
            [key],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)),
        )
        .optional()?
    {
        if owner != subscriber {
            return Err(Error::Input("Formulir sudah digunakan."));
        }
        return Ok(id);
    }
    let (name, price): (String, i64) = tx
        .query_row("SELECT name,price FROM catalog WHERE id=?", [item], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .optional()?
        .ok_or(Error::Input("Item tidak ditemukan."))?;
    let kind: String = tx
        .query_row(
            "SELECT p.kind FROM subscribers s JOIN plans p ON p.id=s.plan_id WHERE s.id=?",
            [subscriber],
            |r| r.get(0),
        )
        .optional()?
        .ok_or(Error::Input("Pelanggan tidak ditemukan."))?;
    tx.execute(
        "INSERT INTO bills(subscriber,period,kind,start,end,request_key) VALUES(?,?,?,?,?,?)",
        params![
            subscriber,
            period,
            kind,
            first.to_string(),
            first.to_string(),
            key
        ],
    )?;
    let id = tx.last_insert_rowid();
    tx.execute(
        "INSERT INTO lines(bill,name,amount) VALUES(?,?,?)",
        params![
            id,
            format!("{name} × {quantity}"),
            price
                .checked_mul(quantity)
                .ok_or(Error::Input("Nominal terlalu besar."))?
        ],
    )?;
    tx.commit()?;
    Ok(id)
}

#[cfg(test)]
mod one_time_tests {
    use super::*;
    #[test]
    fn separate_invoice_is_idempotent_and_keeps_expiry() -> Result<()> {
        let mut db = Connection::open_in_memory()?;
        init(&mut db)?;
        db.execute_batch(
            "INSERT INTO plans VALUES(1,'Fiber',100000,'prabayar');
            INSERT INTO subscribers VALUES(1,'A',1,15,NULL);
            INSERT INTO catalog VALUES(1,'Kabel','addon',2000);",
        )?;
        let key = uuid::Uuid::new_v4().to_string();
        let id = issue_once(&mut db, 1, 1, 4, "2027-01", &key)?;
        assert_eq!(id, issue_once(&mut db, 1, 1, 4, "2027-01", &key)?);
        pay(&mut db, id)?;
        assert_eq!(
            db.query_row("SELECT active_until FROM subscribers", [], |r| r
                .get::<_, Option<String>>(0))?,
            None
        );
        assert_eq!(
            db.query_row("SELECT amount FROM lines WHERE bill=?", [id], |r| r
                .get::<_, i64>(0))?,
            8000
        );
        assert_ne!(id, generate(&mut db, 1, "2027-01")?);
        Ok(())
    }
}

#[cfg(test)]
mod calendar_tests {
    use super::*;
    #[test]
    fn calendar_february_payment_ends_in_february() -> Result<()> {
        let mut c = Connection::open_in_memory()?;
        init(&mut c)?;
        c.execute_batch("INSERT INTO plans VALUES(1,'Kalender',1000,'prabayar');INSERT INTO subscribers VALUES(1,'A',1,0,NULL);")?;
        for (period, end) in [("2027-02", "2027-02-28"), ("2028-02", "2028-02-29")] {
            let id = generate(&mut c, 1, period)?;
            pay(&mut c, id)?;
            assert_eq!(
                c.query_row("SELECT active_until FROM subscribers", [], |r| r
                    .get::<_, String>(0))?,
                end
            );
        }
        Ok(())
    }
}
