use crate::{
    App,
    db::{Error, Result},
    web::esc,
};
use axum::{
    Router,
    extract::{DefaultBodyLimit, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::post,
};
use tower_http::validate_request::ValidateRequestHeaderLayer;
pub fn routes() -> std::result::Result<Router<App>, Box<dyn std::error::Error>> {
    let Ok(user) = crate::config::var("ACS_USER") else {
        return Ok(Router::new());
    };
    let pass = crate::config::var("ACS_PASSWORD")?;
    if user.is_empty() || pass.len() < 16 {
        return Err("Periksa akses ACS".into());
    }
    Ok(Router::new()
        .route("/acs", post(inform))
        .layer(DefaultBodyLimit::max(512 * 1024))
        .layer(ValidateRequestHeaderLayer::basic(&user, &pass)))
}
fn parse(xml: &str) -> Result<(String, String, String, String, String, String)> {
    let invalid = || Error::Input("Inform CWMP tidak valid.");
    let doc = roxmltree::Document::parse(xml).map_err(|_| invalid())?;
    let root = doc
        .descendants()
        .find(|n| n.tag_name().name() == "Inform")
        .ok_or_else(invalid)?;
    let ns = root.tag_name().namespace().ok_or_else(invalid)?;
    if !matches!(
        ns,
        "urn:dslforum-org:cwmp-1-0"
            | "urn:dslforum-org:cwmp-1-1"
            | "urn:dslforum-org:cwmp-1-2"
            | "urn:dslforum-org:cwmp-1-3"
            | "urn:dslforum-org:cwmp-1-4"
    ) {
        return Err(invalid());
    }
    let field = |name: &str| {
        doc.descendants()
            .find(|n| n.tag_name().name() == name)
            .and_then(|n| n.text())
            .unwrap_or("")
            .trim()
            .chars()
            .take(128)
            .collect::<String>()
    };
    let serial = field("SerialNumber");
    if serial.is_empty() {
        return Err(invalid());
    }
    let mut data = std::collections::BTreeMap::new();
    for p in root
        .descendants()
        .filter(|n| n.tag_name().name() == "ParameterValueStruct")
    {
        let value = |key: &str| {
            p.children()
                .find(|n| n.tag_name().name() == key)
                .and_then(|n| n.text())
                .unwrap_or("")
        };
        let name = value("Name");
        let tail = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
        if matches!(
            tail.as_str(),
            "rxpower"
                | "txpower"
                | "opticalsignallevel"
                | "rxpowerdbm"
                | "rxopticalpower"
                | "softwareversion"
                | "uptime"
                | "modelname"
        ) {
            data.insert(name, value("Value"));
        }
    }
    Ok((
        serial,
        field("Manufacturer"),
        field("ProductClass"),
        serde_json::to_string(&data).unwrap_or_default(),
        field("ID"),
        ns.into(),
    ))
}
async fn inform(State(app): State<App>, xml: String) -> Result<Response> {
    if xml.trim().is_empty() {
        return Ok(StatusCode::NO_CONTENT.into_response());
    }
    let (serial, vendor, model, measurements, id, ns) = parse(&xml)?;
    app.query(move|c|{
        c.execute("INSERT INTO onu VALUES(?,?,?,CURRENT_TIMESTAMP,?) ON CONFLICT(serial) DO UPDATE SET vendor=excluded.vendor,model=excluded.model,last_seen=excluded.last_seen,measurements=excluded.measurements",rusqlite::params![serial,vendor,model,measurements])?;
        Ok(())
    }).await?;
    let reply = format!(
        r#"<s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/" xmlns:cwmp="{ns}"><s:Header><cwmp:ID s:mustUnderstand="1">{}</cwmp:ID></s:Header><s:Body><cwmp:InformResponse><MaxEnvelopes>1</MaxEnvelopes></cwmp:InformResponse></s:Body></s:Envelope>"#,
        esc(&id)
    );
    Ok(([(header::CONTENT_TYPE, "text/xml; charset=utf-8")], reply).into_response())
}
#[test]
fn only_telemetry_is_stored() {
    let doc = r#"<Inform xmlns="urn:dslforum-org:cwmp-1-2"><SerialNumber>UJI01</SerialNumber><ParameterValueStruct><Name>Device.Optical.RXPower</Name><Value>-21</Value></ParameterValueStruct><ParameterValueStruct><Name>Device.Password</Name><Value>private</Value></ParameterValueStruct></Inform>"#;
    let data = parse(doc).unwrap().3;
    assert!(data.contains("-21") && !data.contains("private"));
}
