use crate::{App,db::{self,Error},web::{esc,page}};
use axum::{Form,extract::{State,Path},http::{HeaderMap,StatusCode,header},response::{Html,IntoResponse,Redirect,Response}};
use rusqlite::{params,OptionalExtension};
use serde::Deserialize;
use sha2::{Digest,Sha256};
use std::fmt::Write;

#[derive(Deserialize)]
pub struct Issue {id:i64,token:String}
#[derive(Deserialize)]
pub struct Login {code:String}
fn digest(code:&str)->Vec<u8>{Sha256::digest(code.as_bytes()).to_vec()}
pub async fn issue(State(app):State<App>,Form(v):Form<Issue>)->db::Result<Response>{
    if &v.token!=app.token.as_ref(){return Err(Error::Input("Muat ulang formulir."));}
    let code=uuid::Uuid::new_v4().simple().to_string();
    let hash=digest(&code);
    app.query(move|c|{
        c.execute("INSERT INTO portal_keys(subscriber,digest) VALUES(?,?) ON CONFLICT(subscriber) DO UPDATE SET digest=excluded.digest",params![v.id,hash])?;
        Ok(())
    }).await?;
    Ok(([(header::CACHE_CONTROL,"no-store")],page("Kode akses pelanggan",format!("<section><p>Kode baru untuk pelanggan #{}. Berikan melalui saluran pribadi. Kode lama telah dinonaktifkan.</p><code>{}</code><p>Masukkan kode di /customer/login.</p></section>",v.id,code))).into_response())
}
pub async fn login_form()->Html<String>{
    page("Masuk portal pelanggan","<form method=post action='/customer/login'><label>Kode akses<input name=code type=password required autocomplete=current-password></label><button>Masuk</button></form>".into())
}
async fn owner(app:&App,code:&str)->db::Result<Option<i64>>{
    if code.len()!=32 || !code.bytes().all(|b|b.is_ascii_hexdigit()) {return Ok(None);}
    let hash=digest(code);
    app.query(move|c|Ok(c.query_row("SELECT subscriber FROM portal_keys WHERE digest=?",[hash],|r|r.get(0)).optional()?)).await
}
fn cookie(headers:&HeaderMap)->&str{
    headers.get(header::COOKIE).and_then(|s|s.to_str().ok()).unwrap_or("").split(';').find_map(|kv|kv.trim().strip_prefix("billing_customer=")).unwrap_or("")
}
pub async fn login(State(app):State<App>,Form(v):Form<Login>)->db::Result<Response>{
    if owner(&app,&v.code).await?.is_none(){return Ok((StatusCode::UNAUTHORIZED,"Kode akses tidak valid.").into_response());}
    let value=format!("billing_customer={}; HttpOnly; SameSite=Strict; Path=/customer",v.code);
    Ok(([(header::SET_COOKIE,value)],Redirect::to("/customer")).into_response())
}
pub async fn logout()->Response{
    ([(header::SET_COOKIE,"billing_customer=; HttpOnly; SameSite=Strict; Path=/customer; Max-Age=0")],Redirect::to("/customer/login")).into_response()
}
pub async fn dashboard(State(app):State<App>,headers:HeaderMap)->db::Result<Response>{
    let Some(id)=owner(&app,cookie(&headers)).await? else{return Ok(Redirect::to("/customer/login").into_response());};
    app.query(move|c|{
        let (name,expiry):(String,Option<String>)=c.query_row("SELECT name,active_until FROM subscribers WHERE id=?",[id],|r|Ok((r.get(0)?,r.get(1)?)))?;
        let mut html=format!("<section><h2>{}</h2><p>Masa aktif sampai {}</p><table><tr><th>Invoice</th><th>Periode</th><th>Total (Rp)</th><th>Status</th></tr>",esc(&name),esc(expiry.as_deref().unwrap_or("—")));
        let mut q=c.prepare("SELECT b.id,b.period,(SELECT sum(amount) FROM lines WHERE bill=b.id)-discount,paid_at IS NOT NULL FROM bills b WHERE subscriber=? ORDER BY period DESC,id DESC")?;
        let mut rows=q.query([id])?;
        while let Some(r)=rows.next()?{
            let bill:i64=r.get(0)?;
            write!(html,"<tr><td><a href='/customer/invoice/{bill}'>#{bill}</a></td><td>{}</td><td>{}</td><td>{}</td></tr>",esc(&r.get::<_,String>(1)?),r.get::<_,i64>(2)?,if r.get::<_,bool>(3)?{"Lunas"}else{"Belum lunas"}).unwrap();
        }
        html+="</table></section><form method=post action='/customer/logout'><button>Keluar</button></form>";
        Ok(([(header::CACHE_CONTROL,"no-store")],page("Tagihan saya",html)).into_response())
    }).await
}
pub async fn invoice(State(app):State<App>,headers:HeaderMap,Path(bill):Path<i64>)->db::Result<Response>{
    let Some(id)=owner(&app,cookie(&headers)).await? else{return Ok(Redirect::to("/customer/login").into_response());};
    app.query(move|c|{
        let data=c.query_row("SELECT s.name,b.kind,b.start,b.end,b.discount,b.paid_at IS NOT NULL,b.request_key IS NULL FROM bills b JOIN subscribers s ON s.id=b.subscriber WHERE b.id=? AND b.subscriber=?",params![bill,id],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?,r.get::<_,i64>(4)?,r.get::<_,bool>(5)?,r.get::<_,bool>(6)?))).optional()?;
        let Some((name,kind,start,end,discount,paid,monthly))=data else{return Ok(StatusCode::NOT_FOUND.into_response());};
        let period=if monthly{format!("{} sampai {}",esc(&start),esc(&end))}else{"Sekali bayar".into()};
        let mut html=format!("<section><strong>{}</strong><p>{} · {period}</p><p>{}</p><table><tr><th>Rincian</th><th>Rupiah</th></tr>",esc(&name),esc(&kind),if paid{"Lunas"}else{"Belum lunas"});
        let mut q=c.prepare("SELECT name,amount FROM lines WHERE bill=? ORDER BY id")?;
        let mut rows=q.query([bill])?;
        let mut sum=0_i64;
        while let Some(r)=rows.next()?{let n:i64=r.get(1)?;sum+=n;write!(html,"<tr><td>{}</td><td>{n}</td></tr>",esc(&r.get::<_,String>(0)?)).unwrap();}
        write!(html,"<tr><td>Diskon</td><td>{discount}</td></tr><tr><th>Total</th><th>{}</th></tr></table></section>",sum-discount).unwrap();
        Ok(([(header::CACHE_CONTROL,"no-store")],page(&format!("Invoice #{bill}"),html)).into_response())
    }).await
}
