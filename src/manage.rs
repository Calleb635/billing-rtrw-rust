use crate::{
    App,
    db::{Error, Result},
    web::{Edit, esc, form, options, page},
};
use axum::{extract::State, response::Html};
use rusqlite::{Connection, params};
use std::fmt::Write;

pub fn summary(c: &Connection) -> Result<String> {
    let (company, theme): (String, String) =
        c.query_row("SELECT company,theme FROM preferences", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
    let (customers,bills,unpaid,received):(i64,i64,i64,i64)=c.query_row("SELECT (SELECT count(*) FROM subscribers),count(*),coalesce(sum(paid_at IS NULL),0),coalesce(sum(CASE WHEN paid_at IS NOT NULL THEN (SELECT sum(amount) FROM lines WHERE bill=b.id)-discount ELSE 0 END),0) FROM bills b",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)))?;
    let mut s = format!(
        "<nav data-theme='{}'><strong>{}</strong><a href='/admin/setup'>Penyiapan</a><a href='/admin/manage'>Pengaturan & pelanggan</a><a href='#tagihan'>Tagihan</a><a href='/admin/team'>Tim</a><a href='/admin/network'>Jaringan</a></nav><div class=metrics>",
        esc(&theme),
        esc(&company)
    );
    for (name, value) in [
        ("Pelanggan", customers),
        ("Invoice", bills),
        ("Belum lunas", unpaid),
        ("Diterima (Rp)", received),
    ] {
        write!(s, "<article>{name}<strong>{value}</strong></article>").unwrap();
    }
    s += "</div>";
    if customers == 0 {
        s += "<section><h2>Mulai penagihan</h2><ol><li><a href='/admin/manage'>Atur nama ISP dan jadwal</a></li><li>Tambahkan paket dan pelanggan</li><li>Masukkan biaya tambahan jika ada</li><li>Terbitkan tagihan pertama</li></ol></section>";
    }
    Ok(s)
}
fn check(b: bool) -> &'static str {
    if b { "checked" } else { "" }
}
pub async fn manage(State(app): State<App>) -> Result<Html<String>> {
    let token = app.token.clone();
    app.query(move|c|{
        let (company,theme,auto,days):(String,String,bool,String)=c.query_row("SELECT company,theme,automatic,reminders FROM preferences",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)))?;
        let mut s=form("company",&token,&format!("<label>Nama ISP<input name=name value='{}' required></label><label>Tema<select name=kind><option>{}</option><option>forest</option><option>terracotta</option><option>amber</option><option>gelap</option></select></label><label>Hari pengingat sebelum jatuh tempo<input name=extra value='{}'></label><label><input type=checkbox name=flag value=1 {}>Terbitkan tagihan otomatis setiap bulan</label>",esc(&company),esc(&theme),esc(&days),check(auto)),"Simpan");
        s+="<p><a href='/admin/customers.csv'>Unduh CSV pelanggan</a></p><h2>Paket</h2>";
        let mut plans=c.prepare("SELECT id,name,price,kind FROM plans ORDER BY name")?;
        let mut rows=plans.query([])?;
        while let Some(r)=rows.next()?{
            let id=r.get::<_,i64>(0)?;
            let hidden=format!("<input type=hidden name=id value='{id}'>");
            let kind:String=r.get(3)?;
            s+=&form("edit_plan",&token,&format!("{hidden}<label>Nama<input name=name required value='{}'></label><label>Harga<input name=amount type=number min=0 value='{}'></label><label>Jenis<select name=kind><option>{}</option><option>prabayar</option><option>pascabayar</option></select></label>",esc(&r.get::<_,String>(1)?),r.get::<_,i64>(2)?,esc(&kind)),"Simpan paket");
            s+=&form("delete_plan",&token,&hidden,"Hapus paket kosong");
        }
        let choices=options(c,"SELECT id,name FROM plans ORDER BY name")?;
        s+="<h2>Pelanggan</h2>";
        let mut people=c.prepare("SELECT s.id,s.name,s.due_day,p.id,p.name,coalesce(s.active_until,'—'),coalesce(a.username,''),coalesce(a.phone,''),coalesce(a.profile,''),coalesce(a.pool,''),coalesce(a.device,''),coalesce(a.vip,0),coalesce(a.suspended,0) FROM subscribers s JOIN plans p ON p.id=s.plan_id LEFT JOIN access a ON a.subscriber=s.id ORDER BY s.name")?;
        let mut rows=people.query([])?;
        while let Some(r)=rows.next()?{
            let id:i64=r.get(0)?;
            let field=|n:usize|r.get::<_,String>(n).map(|s|esc(&s));
            let hidden=format!("<input type=hidden name=id value='{id}'>");
            write!(s,"<details><summary>#{id} · {} · {} · Aktif sampai {}</summary>",field(1)?,field(4)?,field(5)?).unwrap();
            s+=&form("edit_sub",&token,&format!("{hidden}<label>Nama<input name=name required value='{}'></label><label>Paket<select name=item><option value='{}'>{}</option>{choices}</select></label><label>Siklus<input name=day type=number min=0 max=31 value='{}'></label>",field(1)?,r.get::<_,i64>(3)?,field(4)?,r.get::<_,i64>(2)?),"Simpan pelanggan");
            let mut fields=hidden.clone();
            for (i,(name,label)) in [("name","PPPoE"),("phone","WhatsApp (62…)"),("profile","Profil PPP"),("pool","Pool dinamis"),("device","ID GenieACS")].iter().enumerate(){
                write!(fields,"<label>{label}<input name={name} value='{}'></label>",field(i+6)?).unwrap();
            }
            write!(fields,"<label><input name=vip type=checkbox value=1 {}>VIP</label><label><input name=flag type=checkbox value=1 {}>Isolir manual</label>",check(r.get(11)?),check(r.get(12)?)).unwrap();
            s+=&form("access",&token,&fields,"Simpan akses");
            let mut charges=c.prepare("SELECT id,name,amount,frequency FROM charges WHERE subscriber=? AND consumed=0")?;
            let mut charges=charges.query([id])?;
            while let Some(row)=charges.next()?{
                s+=&form("remove_charge",&token,&format!("{hidden}<input type=hidden name=item value='{}'>{} · Rp {} · {}",row.get::<_,i64>(0)?,esc(&row.get::<_,String>(1)?),row.get::<_,i64>(2)?,esc(&row.get::<_,String>(3)?)),"Hentikan biaya");
            }
            s+=&form("delete_sub",&token,&hidden,"Hapus pelanggan tanpa riwayat");
            s+="</details>";
        }
        Ok(page("Pengaturan dan pelanggan",s))
    }).await
}
pub fn save(c: &mut Connection, action: &str, v: &Edit) -> Result<()> {
    let id = v.id.unwrap_or_default();
    let name = v.name.trim();
    if name.chars().count() > 100
        || (matches!(
            action,
            "company" | "edit_sub" | "edit_plan" | "job" | "voucher"
        ) && name.is_empty())
    {
        return Err(Error::Input("Periksa nama."));
    }
    let n=match action {
        "company"=>{
            if !["forest","terracotta","amber","gelap"].contains(&v.kind.as_str()) || (!v.extra.trim().is_empty() && v.extra.split(',').any(|s|s.trim().parse::<u16>().map_or(true,|d|d>365))){return Err(Error::Input("Gunakan daftar hari seperti 5,7,14."));}
            c.execute("UPDATE preferences SET company=?,theme=?,automatic=?,reminders=?",params![name,v.kind,v.flag.is_some(),v.extra])?
        }
        "edit_plan"=>c.execute("UPDATE plans SET name=?,price=?,kind=? WHERE id=?",params![name,v.amount,v.kind,id])?,
        "edit_sub"=>c.execute("UPDATE subscribers SET name=?,plan_id=?,due_day=? WHERE id=?",params![name,v.item,v.day,id])?,
        "delete_plan"=>c.execute("DELETE FROM plans WHERE id=?",[id])?,
        "delete_sub"=>c.execute("DELETE FROM subscribers WHERE id=?",[id])?,
        "remove_charge"=>c.execute("DELETE FROM charges WHERE subscriber=? AND id=? AND consumed=0",params![id,v.item])?,
        "access"=>{
            if !v.phone.bytes().all(|b|b.is_ascii_digit()) || v.phone.len()>16 || [&v.profile,&v.pool,&v.device].iter().any(|s|s.len()>200){return Err(Error::Input("Periksa nomor dan profil."));}
            c.execute("INSERT INTO access(subscriber,username,phone,profile,pool,device,vip,suspended) VALUES(?,nullif(?,''),?,?,?,?,?,?) ON CONFLICT(subscriber) DO UPDATE SET username=excluded.username,phone=excluded.phone,profile=excluded.profile,pool=excluded.pool,device=excluded.device,vip=excluded.vip,suspended=excluded.suspended",params![id,name,v.phone,v.profile,v.pool,v.device,v.vip.is_some(),v.flag.is_some()])?
        }
        "job"=>c.execute("INSERT INTO jobs(subscriber,technician,details) SELECT ?,id,? FROM staff WHERE role='teknisi' AND id=?",params![id,name,v.item])?,
        "voucher"=>c.execute("INSERT INTO vouchers(code,price) VALUES(?,?)",params![name,v.amount])?,
        "credit"=>c.execute("UPDATE staff SET balance=balance+?1 WHERE id=?2 AND role='agen' AND ?1 BETWEEN 1 AND 999999999 AND balance<1000000000000",params![v.amount,id])?,
        _=>0
    };
    if n != 1 {
        return Err(Error::Input("Data tidak ditemukan atau masih dipakai."));
    }
    Ok(())
}
