use crate::{
    App,
    db::{self, Result},
};
use chrono::{Datelike, Months, NaiveDate, Timelike};
use std::{time::Duration};

fn prepare(
    c: &mut rusqlite::Connection,
    today: NaiveDate,
) -> Result<Vec<(i64, String, String, i64)>> {
    let (auto, days): (bool, String) =
        c.query_row("SELECT automatic,reminders FROM preferences", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
    let period = today.format("%Y-%m").to_string();
    if auto {
        let ids=c.prepare("SELECT id FROM subscribers WHERE NOT EXISTS(SELECT 1 FROM bills WHERE subscriber=subscribers.id AND period=? AND request_key IS NULL)")?.query_map([&period],|r|r.get::<_,i64>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
        for id in ids {
            db::generate(c, id, &period)?;
        }
    }
    let mut list = Vec::new();
    for d in days.split(',').filter_map(|s| s.trim().parse::<i64>().ok()) {
        let due = today + chrono::Duration::days(d);
        let month = due.format("%Y-%m").to_string();
        let last = (due.with_day(1).unwrap() + Months::new(1))
            .pred_opt()
            .unwrap()
            .day();
        let mut stmt=c.prepare("SELECT s.id,a.phone FROM subscribers s JOIN access a ON a.subscriber=s.id JOIN bills b ON b.subscriber=s.id WHERE b.request_key IS NULL AND b.paid_at IS NULL AND b.period=?1 AND a.phone<>'' AND min(CASE WHEN due_day=0 THEN ?2 ELSE due_day END,?2)=?3 AND NOT EXISTS(SELECT 1 FROM notices WHERE subscriber=s.id AND due=?4 AND days=?5)")?;
        let mut rows = stmt.query(rusqlite::params![
            month,
            last,
            due.day(),
            due.to_string(),
            d
        ])?;
        while let Some(r) = rows.next()? {
            list.push((r.get(0)?, r.get(1)?, due.to_string(), d));
        }
    }
    Ok(list)
}
async fn tick(app: &App) -> Result<()> {
    let now = chrono::Utc::now() + chrono::Duration::hours(7);
    if now.hour() < 1 {
        return Ok(());
    }
    let list = app.query(move |c| prepare(c, now.date_naive())).await?;
    if let (Ok(url), Ok(key), Ok(sender)) = (
        crate::config::var("MPWA_URL"),
        crate::config::var("MPWA_KEY"),
        crate::config::var("MPWA_SENDER"),
    ) {
        let client = reqwest::Client::new();
        for (id, number, due, days) in list {
            let payload = serde_json::json!({"sender":sender,"number":number,"message":format!("Pengingat tagihan internet jatuh tempo {due}. Silakan periksa portal pelanggan.")});
            let sent = client
                .post(format!("{}/api/send-message", url.trim_end_matches('/')))
                .timeout(Duration::from_secs(8))
                .header("x-api-key", &key)
                .json(&payload)
                .send()
                .await;
            if sent.is_ok_and(|r| r.status().is_success()) {
                app.query(move |c| {
                    c.execute(
                        "INSERT OR IGNORE INTO notices VALUES(?,?,?)",
                        rusqlite::params![id, due, days],
                    )?;
                    Ok(())
                })
                .await?;
            }
        }
    }
    Ok(())
}
pub async fn run(app: App) {
    loop {
        if let Err(e) = tick(&app).await {
            eprintln!("Jadwal billing: {e:?}");
        }
        tokio::time::sleep(Duration::from_secs(900)).await;
    }
}
