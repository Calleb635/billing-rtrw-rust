use crate::{
    App,
    db::{self, Error},
};
use axum::{
    Form,
    extract::{Path, State},
    http::StatusCode,
    response::{Html, IntoResponse, Redirect, Response},
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use std::fmt::Write;

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        match self {
            Error::Missing => (StatusCode::NOT_FOUND, "Tagihan tidak ditemukan.").into_response(),
            Error::Input(msg) => (StatusCode::BAD_REQUEST, msg).into_response(),
            Error::Db(ref err)
                if err.sqlite_error_code() == Some(rusqlite::ErrorCode::ConstraintViolation) =>
            {
                (
                    StatusCode::CONFLICT,
                    "Data duplikat atau referensi tidak valid.",
                )
                    .into_response()
            }
            Error::Db(err) => {
                eprintln!("Database: {err}");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Gagal membaca atau menyimpan data.",
                )
                    .into_response()
            }
        }
    }
}
pub(crate) fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}
pub(crate) fn page(title: &str, body: String) -> Html<String> {
    Html(format!(
        r#"<!doctype html><html lang="id"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>{title}</title><style>{}</style><main><header><a href="/admin">Billing RT/RW</a></header><h1>{title}</h1>{body}</main></html>"#,
        include_str!("style.css")
    ))
}
pub(crate) fn form(action: &str, token: &str, fields: &str, label: &str) -> String {
    format!(
        r#"<form method="post" action="/admin/action/{action}"><input type="hidden" name="token" value="{token}">{fields}<button>{label}</button></form>"#
    )
}
pub(crate) fn options(c: &Connection, sql: &str) -> db::Result<String> {
    let mut stmt = c.prepare(sql)?;
    let mut out = String::new();
    for row in stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))? {
        let (id, name) = row?;
        write!(out, "<option value='{id}'>#{id} · {}</option>", esc(&name)).unwrap();
    }
    Ok(out)
}
pub async fn home(State(app): State<App>) -> db::Result<Html<String>> {
    let token = app.token.clone();
    app.query(move|c|{
        let plans=options(c,"SELECT id,name FROM plans ORDER BY name")?;
        let subs=options(c,"SELECT id,name FROM subscribers ORDER BY name")?;
        let items=options(c,"SELECT id,name FROM catalog ORDER BY name")?;
        let customer=format!("<label>Pelanggan<select name=id required>{subs}</select></label>");
        let mut body=crate::manage::summary(c)?;
        body+=&format!("<form method=post action='/admin/logout'><a href='/admin/setup'>Integrasi dan sandi</a><input type=hidden name=token value='{token}'><button>Keluar</button></form>");
        body+="<section id=paket><h2>Paket internet</h2>";
        body+=&form("plan",&token,"<label>Nama paket<input name=name required maxlength=100></label><label>Harga (Rp)<input type=number name=amount required min=0></label><label>Penagihan<select name=kind><option>prabayar</option><option>pascabayar</option></select></label>","Tambah paket");
        body+="</section><section><h2>Pelanggan baru</h2>";
        body+=&form("customer",&token,&format!("<label>Nama pelanggan<input name=name required maxlength=100></label><label>Paket<select name=id required>{plans}</select></label><label>Tanggal siklus (0 = bulan kalender)<input name=day type=number min=0 max=31 value=0 required></label>"),"Daftarkan pelanggan");
        body+="</section><section><h2>Akses portal pelanggan</h2>";
        write!(body,"<form method='post' action='/admin/portal-key'><input type=hidden name=token value='{}'>{customer}<button>Terbitkan kode akses baru</button></form>",token).unwrap();
        body+="</section><section><h2>Biaya tambahan pelanggan</h2>";
        body+=&form("charge",&token,&format!("{customer}<label>Nama biaya<input name=name required maxlength=100></label><label>Nominal (Rp)<input type=number name=amount min=1 required></label><label>Frekuensi<select name=kind><option>sekali</option><option>bulanan</option></select></label>"),"Tambah biaya");
        body+="</section><section><h2>Katalog add-on dan layanan</h2>";
        body+=&form("catalog",&token,"<label>Nama item<input name=name required maxlength=100></label><label>Jenis<select name=kind><option>addon</option><option>layanan</option></select></label><label>Harga satuan (Rp)<input type=number name=amount min=1 required></label>","Simpan item");
        let selection=format!("{customer}<label>Item katalog<select name=item required>{items}</select></label><label>Jumlah<input type=number name=quantity min=1 max=9999 value=1 required></label>");
        body+=&form("assign",&token,&format!("{selection}<label>Frekuensi<select name=kind><option>bulanan</option><option>sekali</option></select></label>"),"Tambahkan ke tagihan pelanggan");
        body+=&form("once",&token,&format!("{selection}<label>Bulan tagihan<input type=month name=period required></label><input type=hidden name=request_key value='{}'>",uuid::Uuid::new_v4()),"Terbitkan invoice sekali bayar");
        body+="</section><section><h2>Terbitkan tagihan</h2>";
        body+=&form("generate",&token,&format!("{customer}<label>Periode<input type=month name=period required></label>"),"Terbitkan");
        body+="</section><section id=tagihan><h2>Daftar tagihan</h2><table><tr><th>Invoice</th><th>Pelanggan</th><th>Periode</th><th>Total (Rp)</th><th>Status</th></tr>";
        let mut stmt=c.prepare("SELECT b.id,s.name,b.period,(SELECT sum(amount) FROM lines WHERE bill=b.id)-b.discount,b.paid_at IS NOT NULL FROM bills b JOIN subscribers s ON s.id=b.subscriber ORDER BY b.period DESC,b.id DESC")?;
        let mut rows=stmt.query([])?;
        while let Some(r)=rows.next()?{
            let id:i64=r.get(0)?;
            write!(body,"<tr><td><a href='/admin/invoice/{id}'>#{id}</a></td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",esc(&r.get::<_,String>(1)?),esc(&r.get::<_,String>(2)?),r.get::<_,i64>(3)?,if r.get::<_,bool>(4)?{"Lunas"}else{"Belum lunas"}).unwrap();
        }
        body+="</table></section>";Ok(page("Administrasi billing",body))
    }).await
}
#[derive(Deserialize)]
pub struct Edit {
    pub(crate) token: String,
    #[serde(default)]
    pub(crate) extra: String,
    #[serde(default)]
    pub(crate) phone: String,
    #[serde(default)]
    pub(crate) profile: String,
    #[serde(default)]
    pub(crate) pool: String,
    #[serde(default)]
    pub(crate) device: String,
    pub(crate) flag: Option<u8>,
    pub(crate) vip: Option<u8>,
    #[serde(default)]
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) kind: String,
    #[serde(default)]
    period: String,
    pub(crate) id: Option<i64>,
    pub(crate) amount: Option<i64>,
    pub(crate) day: Option<u32>,
    pub(crate) item: Option<i64>,
    quantity: Option<i64>,
    #[serde(default)]
    request_key: String,
}
pub async fn change(
    State(app): State<App>,
    Path(action): Path<String>,
    Form(v): Form<Edit>,
) -> db::Result<Redirect> {
    if &v.token != app.token.as_ref() {
        return Err(Error::Input("Muat ulang formulir."));
    }
    let url=app.query(move|c|{
        let name=v.name.trim();
        if matches!(action.as_str(),"customer"|"plan"|"charge"|"catalog") && (name.is_empty() || name.chars().count()>100){return Err(Error::Input("Periksa nama."));}
        let id=v.id.unwrap_or(0);
        let amount=v.amount.unwrap_or(-1);
        if matches!(action.as_str(),"plan"|"charge"|"catalog") && !(0..=999999999).contains(&amount){return Err(Error::Input("Nominal di luar rentang."));}
        match action.as_str(){
            "company"|"edit_plan"|"edit_sub"|"delete_sub"|"delete_plan"|"access"|"remove_charge"|"job"|"voucher"|"credit"=>{
                crate::manage::save(c,&action,&v)?;
                return Ok("/admin/manage".into());
            }
            "plan"=>{c.execute("INSERT INTO plans(name,price,kind) VALUES(?,?,?)",params![name,amount,v.kind])?;}
            "customer"=>{c.execute("INSERT INTO subscribers(name,plan_id,due_day) VALUES(?,?,?)",params![name,id,v.day])?;}
            "charge"=>{c.execute("INSERT INTO charges(subscriber,name,amount,frequency) VALUES(?,?,?,?)",params![id,name,amount,v.kind])?;}
            "catalog"=>{c.execute("INSERT INTO catalog(name,kind,price) VALUES(?,?,?)",params![name,v.kind,amount])?;}
            "assign"=>{
                let n=v.quantity.unwrap_or(0);
                if !(1..=9999).contains(&n){return Err(Error::Input("Jumlah di luar rentang."));}
                if c.execute("INSERT INTO charges(subscriber,name,amount,frequency) SELECT ?1,name || ' × ' || ?2,price*?2,?3 FROM catalog WHERE id=?4",params![id,n,v.kind,v.item])?!=1{return Err(Error::Input("Item tidak ditemukan."));}
            }
            "once"=>return Ok(format!("/admin/invoice/{}",db::issue_once(c,id,v.item.unwrap_or(0),v.quantity.unwrap_or(0),&v.period,&v.request_key)?)),
            "generate"=>return Ok(format!("/admin/invoice/{}",db::generate(c,id,&v.period)?)),
            "discount"=>{db::discount(c,id,amount)?;return Ok(format!("/admin/invoice/{id}"));}
            "pay"=>{db::pay(c,id)?;return Ok(format!("/admin/invoice/{id}"));}
            _=>return Err(Error::Input("Aksi tidak dikenal.")),
        }
        Ok("/admin".into())
    }).await?;
    Ok(Redirect::to(&url))
}
pub async fn invoice(State(app): State<App>, Path(id): Path<i64>) -> db::Result<Html<String>> {
    let token = app.token.clone();
    app.query(move |c| render_invoice(c, id, None, Some(&token)))
        .await
}
pub(crate) fn render_invoice(
    c: &Connection,
    id: i64,
    owner: Option<i64>,
    admin_token: Option<&str>,
) -> db::Result<Html<String>> {
    let (name,kind,start,end,discount,paid,monthly):(String,String,String,String,i64,bool,bool)=c.query_row("SELECT s.name,b.kind,b.start,b.end,b.discount,b.paid_at IS NOT NULL,b.request_key IS NULL FROM bills b JOIN subscribers s ON s.id=b.subscriber WHERE b.id=?1 AND (?2 IS NULL OR b.subscriber=?2)",params![id,owner],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?))).optional()?.ok_or(Error::Missing)?;
    let period = if monthly {
        let usage:Option<String>=c.query_row("SELECT nullif(json_extract(snapshot,'$.usage_period'),'') FROM legacy_invoices WHERE id=?",[id],|r|r.get(0)).optional()?.flatten();
        usage
            .map(|u| esc(&u))
            .unwrap_or_else(|| format!("{} sampai {}", esc(&start), esc(&end)))
    } else {
        "Tagihan sekali bayar".to_owned()
    };
    let mut body = format!(
        "<section><strong>{}</strong><p>{} · {period}</p><p>{}</p><table><tr><th>Rincian</th><th>Rupiah</th></tr>",
        esc(&name),
        esc(&kind),
        if paid { "Lunas" } else { "Belum lunas" }
    );
    let mut stmt = c.prepare("SELECT name,amount FROM lines WHERE bill=? ORDER BY id")?;
    let mut rows = stmt.query([id])?;
    let mut total = 0_i64;
    while let Some(r) = rows.next()? {
        let n: i64 = r.get(1)?;
        total += n;
        write!(
            body,
            "<tr><td>{}</td><td>{n}</td></tr>",
            esc(&r.get::<_, String>(0)?)
        )
        .unwrap();
    }
    write!(body,"<tr><td>Diskon</td><td>{discount}</td></tr><tr><th>Total</th><th>{}</th></tr></table></section>",total-discount).unwrap();
    if let Some(token) = admin_token.filter(|_| !paid) {
        let hidden = format!("<input type=hidden name=id value='{id}'>");
        body += &form(
            "discount",
            token,
            &format!(
                "{hidden}<label>Diskon (Rp)<input type=number name=amount min=0 max={total} required></label>"
            ),
            "Simpan diskon",
        );
        body += &form("pay", token, &hidden, "Catat pembayaran lunas");
    }
    if !paid && crate::config::var_os("QRIS_PAYLOAD").is_some() {
        let url = if admin_token.is_some() {
            "/admin/qr"
        } else {
            "/customer/qr"
        };
        write!(
            body,
            "<form method=post action='{url}/{id}'><button>Bayar dengan QRIS</button></form>"
        )
        .unwrap();
    }
    Ok(page(&format!("Invoice #{id}"), body))
}
