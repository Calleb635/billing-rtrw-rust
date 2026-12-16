use crate::{
    App,
    db::{Error, Result},
    web::{esc, form, options, page},
};
use axum::{Form, Json, extract::State, http::HeaderMap, response::Html};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fmt::Write;

#[derive(Deserialize)]
pub struct Create {
    name: String,
    role: String,
    token: String,
}
pub async fn create(State(app): State<App>, Form(v): Form<Create>) -> Result<Html<String>> {
    if &v.token != app.token.as_ref() || v.name.trim().is_empty() {
        return Err(Error::Input("Periksa formulir."));
    }
    let key = uuid::Uuid::new_v4().simple().to_string();
    let digest = Sha256::digest(key.as_bytes()).to_vec();
    app.query(move |c| {
        c.execute(
            "INSERT INTO staff(name,role,digest) VALUES(?,?,?)",
            params![v.name, v.role, digest],
        )?;
        Ok(())
    })
    .await?;
    Ok(page(
        "Kode staf",
        format!("<p>Simpan secara pribadi untuk masuk di /staff.</p><code>{key}</code>"),
    ))
}
pub async fn team(State(app): State<App>) -> Result<Html<String>> {
    let token = app.token.clone();
    app.query(move|c|{
        let mut s=format!("<form method=post action='/admin/team'><input type=hidden name=token value='{token}'><label>Nama<input name=name required></label><label>Peran<select name=role><option>teknisi</option><option>kasir</option><option>agen</option></select></label><button>Buat akun</button></form>");
        let subs=options(c,"SELECT id,name FROM subscribers")?;
        let tech=options(c,"SELECT id,name FROM staff WHERE role='teknisi'")?;
        let agents=options(c,"SELECT id,name FROM staff WHERE role='agen'")?;
        s+=&form("job",&token,&format!("<label>Pelanggan<select name=id>{subs}</select></label><label>Teknisi<select name=item>{tech}</select></label><label>Tugas<input name=name required></label>"),"Tugaskan");
        s+=&form("credit",&token,&format!("<label>Agen<select name=id>{agents}</select></label><label>Saldo tambahan<input name=amount type=number min=1 required></label>"),"Isi saldo");
        s+=&form("voucher",&token,"<label>Kode voucher siap pakai<input name=name required></label><label>Harga<input name=amount type=number min=1 required></label>","Tambah stok");
        Ok(page("Tim dan voucher",s))
    }).await
}
pub async fn login() -> Html<String> {
    page("Portal staf","<form method=post><label>Kode staf<input type=password name=code required></label><button>Masuk</button></form>".into())
}
#[derive(Deserialize)]
pub struct Action {
    code: String,
    id: Option<i64>,
    request: Option<String>,
}
pub(crate) fn identity(c: &Connection, code: &str) -> Result<(i64, String, String, i64)> {
    let hash = Sha256::digest(code.as_bytes()).to_vec();
    c.query_row(
        "SELECT id,name,role,balance FROM staff WHERE digest=?",
        [hash],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )
    .optional()?
    .ok_or(Error::Input("Kode staf tidak valid."))
}
pub async fn me(State(app): State<App>, headers: HeaderMap) -> Result<Json<Value>> {
    let key = headers
        .get("authorization")
        .and_then(|s| s.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .unwrap_or("")
        .to_owned();
    app.query(move |c| {
        let (id, name, role, balance) = identity(c, &key)?;
        Ok(Json(
            json!({"id":id,"name":name,"role":role,"balance":balance}),
        ))
    })
    .await
}
pub async fn dashboard(State(app): State<App>, Form(v): Form<Action>) -> Result<Html<String>> {
    app.query(move|c|{
        let tx=c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let (staff,name,role,_)=identity(&tx,&v.code)?;
        let mut s=String::new();
        if let Some(id)=v.id{
            match role.as_str(){
                "kasir"=>crate::db::settle(&tx,id)?,
                "teknisi"=>{tx.execute("UPDATE jobs SET completed=CURRENT_TIMESTAMP WHERE id=? AND technician=? AND completed IS NULL",params![id,staff])?;}
                "agen"=>{
                    let key=v.request.ok_or(Error::Input("Muat ulang portal."))?;
                    if uuid::Uuid::parse_str(&key).is_err(){return Err(Error::Input("Formulir tidak valid."));}
                    if tx.execute("UPDATE vouchers SET agent=?,sold=CURRENT_TIMESTAMP,request=? WHERE id=? AND agent IS NULL",params![staff,key,id])?==1 {
                        if tx.execute("UPDATE staff SET balance=balance-(SELECT price FROM vouchers WHERE id=?1) WHERE id=?2 AND balance>=(SELECT price FROM vouchers WHERE id=?1)",params![id,staff])?!=1{return Err(Error::Input("Saldo kurang."));}
                    }
                    let code:String=tx.query_row("SELECT code FROM vouchers WHERE id=? AND agent=? AND request=?",params![id,staff,key],|r|r.get(0)).optional()?.ok_or(Error::Input("Voucher telah terjual."))?;
                    write!(s,"<section>Kode voucher <strong>{}</strong></section>",esc(&code)).unwrap();
                }
                _=>return Err(Error::Input("Peran tidak valid."))
            }
        }
        let (sql,label)=match role.as_str(){
            "kasir"=>("SELECT b.id,s.name || ' · ' || b.period || ' · Rp ' || ((SELECT sum(amount) FROM lines WHERE bill=b.id)-discount) FROM bills b JOIN subscribers s ON s.id=b.subscriber WHERE paid_at IS NULL AND ?1>0","Catat lunas"),
            "teknisi"=>("SELECT j.id,s.name || ' · ' || j.details FROM jobs j JOIN subscribers s ON s.id=j.subscriber WHERE technician=?1 AND completed IS NULL","Selesai"),
            _=>{
                let current:i64=tx.query_row("SELECT balance FROM staff WHERE id=?",[staff],|r|r.get(0))?;
                write!(s,"<p>Saldo Rp {current}</p>").unwrap();
                ("SELECT id,'Voucher Rp ' || price FROM vouchers WHERE agent IS NULL AND ?1>0","Beli voucher")
            }
        };
        {
            let mut stmt=tx.prepare(sql)?;
            let mut rows=stmt.query([staff])?;
            while let Some(r)=rows.next()?{
                write!(s,"<form method=post><input type=hidden name=code value='{}'><input type=hidden name=request value='{}'><input type=hidden name=id value='{}'>{}<button>{label}</button></form>",esc(&v.code),uuid::Uuid::new_v4(),r.get::<_,i64>(0)?,esc(&r.get::<_,String>(1)?)).unwrap();
            }
        }
        tx.commit()?;
        Ok(page(&format!("{} · {}",esc(&name),esc(&role)),s))
    }).await
}
