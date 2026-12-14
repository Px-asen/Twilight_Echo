//! Isolated QQ scan service. The genuine plugin speaks MQTT v5 over an actual WebSocket
//! handshake to a new loopback peer. Only synthetic QA credentials can be exchanged here.
use super::*;
use crate::PluginError;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use futures::{SinkExt, StreamExt};
use std::sync::Arc;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream,
    tungstenite::{
        Message,
        client::IntoClientRequest,
        handshake::server::{Request, Response},
    },
};
const USER: &str = "41029";
const APP_ID: u64 = 1_152_921_504_606_846_977;
const APP_SESSION: &str = "offline-qq-app-completed";
const MOBILE: &str = "offline-mobile-approval";
const SESSION: &str = "offline-qq-completed";
fn invalid() -> PluginError {
    PluginError::InvalidInput("隔离 QQ 登录服务状态无效".into())
}
#[derive(Clone, Default)]
pub(crate) struct Service {
    state: Arc<Mutex<State>>,
}
#[derive(Default)]
struct State {
    id: String,
    phase: u8,
    phone: Option<mpsc::UnboundedSender<String>>,
    count: usize,
    trace: Vec<String>,
}
impl Service {
    pub(crate) fn record(&self, label: String) {
        let valid = label.len() < 180
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b" /._:-".contains(&b));
        if valid {
            let mut s = self.state.lock().unwrap();
            if s.trace.len() < 160 {
                s.trace.push(label);
            }
        }
    }
    #[cfg(feature = "provider-fixtures")]
    pub(crate) fn trace(&self) -> Vec<String> {
        self.state.lock().unwrap().trace.clone()
    }

    fn private_library() -> &'static Value {
        static LIB: std::sync::LazyLock<Value> = std::sync::LazyLock::new(|| {
            serde_json::from_str(include_str!(
                "../../tests/fixtures/qqmusic-0.3.2/private-library.json"
            ))
            .expect("private QA library")
        });
        &LIB
    }
    pub(super) fn api(&self, v: &Value, op: &Value) -> Option<Value> {
        let mut s = self.state.lock().unwrap();
        Some(match (op["module"].as_str()?, op["method"].as_str()?) {
            ("music.getSession.session", "GetSession") => {
                json!({"session":{"uid":"offline-registration","sid":"offline-session"}})
            }
            ("music.login.LoginServer", "CreateQRCode") => {
                s.count += 1;
                s.id = format!("offline-scan-{}-{}", s.count, uuid::Uuid::new_v4());
                s.phase = 0;
                s.phone = None;
                json!({"qrcodeID":s.id,"qrcode":STANDARD.encode(include_bytes!("../../tests/fixtures/qqmusic-0.3.2/scan-offline.png")),"expiresIn":150})
            }
            ("music.login.LoginServer", "Login") => {
                if s.phase != 3
                    || op["param"]["qrCodeID"] != s.id
                    || op["param"]["token"] != MOBILE
                    || v["comm"]["tmeLoginType"] != 6
                {
                    return Some(Value::Null);
                }
                s.phase = 4;
                match op["param"]["musicid"].as_u64()? {
                    41029 => json!({"musicid":USER,"musickey":SESSION,"loginType":6}),
                    APP_ID => json!({"musicid":APP_ID,"musickey":APP_SESSION}),
                    _ => Value::Null,
                }
            }
            // The server-side fixture account survives a client process restart; the
            // fixed synthetic credential is obtained only through Login above.
            ("music.srfDissInfo.DissInfo", "CgiGetDiss")
                if v["comm"]["authst"] == SESSION && op["param"]["dirid"] == 202 =>
            {
                json!({"songlist":[{"mid":"TESTQQMID","id":701,"songname":"海岸排练","interval":2,"singer":[{"name":"海岸练习室"}],"album":{"mid":"test","name":"录音间"}}]})
            }
            ("music.musicasset.PlaylistBaseRead", "GetPlaylistByUin")
                if v["comm"]["authst"] == SESSION && op["param"]["uin"] == USER =>
            {
                json!({"v_playlist":Self::private_library()["playlists"]})
            }
            ("music.srfDissInfo.DissInfo", "CgiGetDiss") if v["comm"]["authst"] == SESSION => {
                let list = if op["param"]["dirid"] == 201 {
                    "201".to_owned()
                } else {
                    op["param"]["disstid"].as_u64()?.to_string()
                };
                let lib = Self::private_library();
                let rows = lib["members"][&list]
                    .as_array()?
                    .iter()
                    .filter_map(|id| Some(lib["tracks"][id.as_str()?].clone()))
                    .collect::<Vec<_>>();
                json!({"songlist":rows})
            }
            ("music.vkey.GetVkey", "UrlGetVkey") if v["comm"]["authst"] == SESSION => {
                let mid = op["param"]["songmid"][0].as_str()?;
                if Self::private_library()["tracks"][mid].is_null() {
                    return None;
                }
                json!({"sip":["https://dl.stream.qqmusic.qq.com/"],"midurlinfo":[{"songmid":mid,"purl":format!("private/{mid}.wav")}]})
            }
            ("music.UserInfo.userInfoServer", "GetLoginUserInfo") => {
                let app = v["comm"]["authst"] == APP_SESSION
                    && v["comm"]["qq"] == APP_ID.to_string()
                    && v["comm"]["tmeLoginType"] == 1;
                if !app && v["comm"]["authst"] != SESSION {
                    return Some(Value::Null);
                }
                s.phase = 5;
                json!({"userInfo":{"nick":"海风收藏家","headurl":""}})
            }
            _ => return None,
        })
    }
    #[cfg(feature = "provider-fixtures")]
    pub(crate) fn phone(&self, kind: &str) -> Result<()> {
        let mut s = self.state.lock().unwrap();
        let next = match (kind, s.phase) {
            ("scanned", 1) => 2,
            ("approval-only", 2) => 2,
            ("authorized" | "app-ticket" | "incomplete", 2) => 3,
            ("cancel" | "disconnect", 1 | 2) => 6,
            _ => return Err(invalid()),
        };
        s.phone
            .as_ref()
            .ok_or_else(invalid)?
            .send(kind.into())
            .map_err(|_| invalid())?;
        s.phase = next;
        Ok(())
    }
    pub(crate) async fn connect(&self) -> Result<WebSocketStream<MaybeTlsStream<TcpStream>>> {
        let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).await?;
        let addr = listener.local_addr()?;
        let id = self.state.lock().unwrap().id.clone();
        if id.is_empty() {
            return Err(invalid());
        }
        let service = self.clone();
        tokio::spawn(async move {
            let work = async {
                let (socket, _) = listener.accept().await?;
                let mut ws = tokio_tungstenite::accept_hdr_async(
                    socket,
                    |req: &Request, mut res: Response| {
                        if req.uri().path() != "/ws/handshake"
                            || req
                                .headers()
                                .get("sec-websocket-protocol")
                                .and_then(|h| h.to_str().ok())
                                != Some("mqtt")
                        {
                            return Err(http::Response::builder()
                                .status(403)
                                .body(Some("fixture rejected handshake".into()))
                                .unwrap());
                        }
                        res.headers_mut().insert(
                            "sec-websocket-protocol",
                            http::HeaderValue::from_static("mqtt"),
                        );
                        Ok(res)
                    },
                )
                .await
                .map_err(|_| invalid())?;
                let first = ws
                    .next()
                    .await
                    .ok_or_else(invalid)?
                    .map_err(|_| invalid())?
                    .into_data();
                if first.first() != Some(&0x10)
                    || !contains(&first, b"MQTT")
                    || !contains(&first, b"hashTag")
                    || !contains(&first, id.as_bytes())
                {
                    return Err(invalid());
                }
                ws.send(Message::binary(vec![0x20, 3, 0, 0, 0]))
                    .await
                    .map_err(|_| invalid())?;
                let sub = ws
                    .next()
                    .await
                    .ok_or_else(invalid)?
                    .map_err(|_| invalid())?
                    .into_data();
                let topic = format!("management.qrcode_login/{id}");
                if sub.first() != Some(&0x82)
                    || !contains(&sub, topic.as_bytes())
                    || !contains(&sub, b"unicast")
                {
                    return Err(invalid());
                }
                let (tx, mut rx) = mpsc::unbounded_channel();
                {
                    let mut s = service.state.lock().unwrap();
                    if s.id != id {
                        return Err(invalid());
                    }
                    s.phase = 1;
                    s.phone = Some(tx);
                }
                ws.send(Message::binary(vec![0x90, 4, 0, 1, 0, 0]))
                    .await
                    .map_err(|_| invalid())?;
                loop {
                    tokio::select! {
                     m=rx.recv()=>{
                         let Some(event) = m else { break };
                         let payload = match event.as_str() {
                             "disconnect" => break,
                             "authorized" => json!({"type":"authorized","uin":USER,"qqmusic_key":MOBILE}),
                             "approval-only" => json!({"type":"authorized"}),
                             "incomplete" => json!({"type":"cookies","uin":USER}),
                             "app-ticket" => json!({"type":"cookies","cookies":{
                                 "qqmusic_uin":{"value":APP_ID},"qqmusic_key":{"value":MOBILE},"tmeLoginType":{"value":"1"}
                             }}),
                             _ => json!({"type":event}),
                         };
                         ws.send(Message::binary(publish(&topic,&payload))).await.map_err(|_|invalid())?;
                     }
                     msg=ws.next()=>{match msg{Some(Ok(Message::Binary(b)))if b.as_ref()==[0xc0,0]=>ws.send(Message::binary(vec![0xd0,0])).await.map_err(|_|invalid())?,Some(Ok(Message::Ping(p)))=>ws.send(Message::Pong(p)).await.map_err(|_|invalid())?,_=>break}}
                    }
                }
                let _ = ws.close(None).await;
                Ok::<_, PluginError>(())
            };
            let _ = tokio::time::timeout(std::time::Duration::from_secs(165), work).await;
        });
        // Use a loopback socket only in this test build; the application URI and MQTT header
        // stay identical to the request sent by the pinned package.
        let tcp = TcpStream::connect(addr).await?;
        let mut req = crate::runtime::official_qq::QR_WSS
            .into_client_request()
            .map_err(|_| invalid())?;
        req.headers_mut().insert(
            "sec-websocket-protocol",
            http::HeaderValue::from_static("mqtt"),
        );
        let (ws, _) = tokio_tungstenite::client_async(req, MaybeTlsStream::Plain(tcp))
            .await
            .map_err(|_| invalid())?;
        Ok(ws)
    }
}
fn contains(data: &[u8], key: &[u8]) -> bool {
    data.windows(key.len()).any(|v| v == key)
}
fn publish(topic: &str, p: &Value) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(&(topic.len() as u16).to_be_bytes());
    body.extend_from_slice(topic.as_bytes());
    body.push(0);
    body.extend_from_slice(p.to_string().as_bytes());
    let mut out = vec![0x30];
    let mut n = body.len();
    loop {
        let mut b = (n % 128) as u8;
        n /= 128;
        if n != 0 {
            b |= 128;
        }
        out.push(b);
        if n == 0 {
            break;
        }
    }
    out.extend(body);
    out
}
