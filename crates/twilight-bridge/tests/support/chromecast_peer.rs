//! Local Cast v2 receiver. Only loopback sockets; production TLS framing and protobuf encoding on both sides.
#![allow(dead_code)]
use serde_json::{Value, json};
use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    task::JoinHandle,
};
use tokio_rustls::TlsAcceptor;
use twilight_bridge::{
    CAST_DEFAULT_RECEIVER_APP_ID, CastMessage, RemoteTlsIdentity, decode_cast_message,
    encode_cast_message,
};
#[derive(Clone)]
pub enum Response {
    Error(&'static str),
    Empty,
    Previous,
    OtherSession,
    Accepted,
}
#[derive(Default)]
struct State {
    plans: HashMap<String, VecDeque<Response>>,
    sent: Vec<(String, Value)>,
    id: u64,
    uri: String,
    app: bool,
    state: String,
    pos: f64,
}
pub struct Peer {
    pub port: u16,
    st: Arc<Mutex<State>>,
    _listener: JoinHandle<()>,
}
impl Drop for Peer {
    fn drop(&mut self) {
        self._listener.abort();
    }
}
impl Peer {
    pub async fn start() -> Self {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        let acc = TlsAcceptor::from(
            RemoteTlsIdentity::generate("Loopback Cast")
                .unwrap()
                .server_config()
                .unwrap(),
        );
        let st = Arc::new(Mutex::new(State {
            state: "IDLE".into(),
            ..Default::default()
        }));
        let s = st.clone();
        let task = tokio::spawn(async move {
            while let Ok((socket, _)) = l.accept().await {
                let a = acc.clone();
                let s = s.clone();
                tokio::spawn(async move {
                    let Ok(mut tls) = a.accept(socket).await else {
                        return;
                    };
                    while let Ok(size) = tls.read_u32().await {
                        if size > 1024 * 1024 {
                            return;
                        }
                        let mut buf = vec![0; size as usize];
                        if tls.read_exact(&mut buf).await.is_err() {
                            return;
                        }
                        let m = decode_cast_message(&buf).unwrap();
                        let v: Value = serde_json::from_str(&m.payload_utf8).unwrap();
                        let cmd = v["type"].as_str().unwrap_or_default();
                        let r = {
                            let mut state = s.lock().unwrap();
                            state.sent.push((cmd.to_owned(), v.clone()));
                            response(&mut state, cmd, &v)
                        };
                        if let Some(mut r) = r {
                            if !v["requestId"].is_null() {
                                r["requestId"] = v["requestId"].clone();
                            }
                            let reply = encode_cast_message(&CastMessage {
                                source_id: m.destination_id,
                                destination_id: m.source_id,
                                namespace: m.namespace,
                                payload_utf8: r.to_string(),
                            });
                            if tls.write_u32(reply.len() as u32).await.is_err()
                                || tls.write_all(&reply).await.is_err()
                            {
                                return;
                            }
                            let _ = tls.flush().await;
                        }
                    }
                });
            }
        });
        Self {
            port,
            st,
            _listener: task,
        }
    }
    pub fn reply(&self, cmd: &str, r: Response) {
        self.st
            .lock()
            .unwrap()
            .plans
            .entry(cmd.to_owned())
            .or_default()
            .push_back(r);
    }
    pub fn last(&self, cmd: &str) -> Value {
        self.st
            .lock()
            .unwrap()
            .sent
            .iter()
            .rev()
            .find(|(k, _)| k == cmd)
            .unwrap()
            .1
            .clone()
    }
    pub fn uri(&self) -> String {
        self.st.lock().unwrap().uri.clone()
    }
}
fn media(s: &State) -> Value {
    json!({"type":"MEDIA_STATUS","status":[{"mediaSessionId":s.id,"playerState":s.state,"currentTime":s.pos,"media":{"contentId":s.uri,"duration":60}}]})
}
fn response(s: &mut State, cmd: &str, v: &Value) -> Option<Value> {
    let plan = s
        .plans
        .get_mut(cmd)
        .and_then(|q| q.pop_front())
        .unwrap_or(Response::Accepted);
    match plan {
        Response::Error(code) => return Some(json!({"type":code})),
        Response::Empty => return Some(json!({"type":"MEDIA_STATUS","status":[]})),
        Response::Previous => return Some(media(s)),
        Response::OtherSession => {
            return Some(
                json!({"type":"MEDIA_STATUS","status":[{"mediaSessionId":s.id.saturating_sub(1),"playerState":"PLAYING"}]}),
            );
        }
        Response::Accepted => {}
    }
    Some(match cmd {
        "PING" => json!({"type":"PONG"}),
        "CONNECT" => return None,
        "LAUNCH" => {
            s.app = true;
            json!({"type":"RECEIVER_STATUS","status":{"applications":[{"appId":CAST_DEFAULT_RECEIVER_APP_ID,"transportId":"transport-test","sessionId":"receiver-test"}]}})
        }
        "LOAD" => {
            s.id += 1;
            s.uri = v["media"]["contentId"].as_str().unwrap().into();
            s.pos = v["currentTime"].as_f64().unwrap_or(0.);
            s.state = if v["autoplay"] == false {
                "PAUSED"
            } else {
                "PLAYING"
            }
            .into();
            media(s)
        }
        "PAUSE" | "PLAY" | "SEEK" => {
            if v["mediaSessionId"] != s.id {
                return Some(json!({"type":"INVALID_REQUEST"}));
            }
            match cmd {
                "PAUSE" => s.state = "PAUSED".into(),
                "PLAY" => s.state = "PLAYING".into(),
                _ => s.pos = v["currentTime"].as_f64().unwrap(),
            };
            media(s)
        }
        "GET_STATUS" => media(s),
        "STOP" => {
            if v["sessionId"] != "receiver-test" {
                return Some(json!({"type":"INVALID_REQUEST"}));
            }
            s.app = false;
            s.state = "IDLE".into();
            json!({"type":"RECEIVER_STATUS","status":{"applications":[]}})
        }
        _ => return None,
    })
}
