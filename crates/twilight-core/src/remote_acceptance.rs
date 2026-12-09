//! Test client exercising the production TLS pairing and original Core envelope.
use crate::{CoreError, CoreResult, TwilightRuntime};
use base64::{
    Engine as _,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::VecDeque, io::Write, net::SocketAddr, sync::Arc, time::Duration};
pub struct Client {
    addr: SocketAddr,
    fingerprint: String,
    token: String,
    epoch: String,
    target: String,
    serial: u64,
    requests: VecDeque<tokio::time::Instant>,
}
impl Client {
    pub async fn connect(rt: &Arc<TwilightRuntime>) -> CoreResult<Self> {
        rt.set_desktop_remote_enabled(true).await?;
        let listener = rt
            .remote_listener_snapshot()
            .await
            .ok_or_else(|| CoreError::invalid_arg("listener unavailable"))?;
        if !listener.address.ip().is_loopback() {
            return Err(CoreError::invalid_arg(
                "acceptance requires isolated loopback listener",
            ));
        }
        let addr = listener.address;
        let fp = listener
            .tls_fingerprint
            .ok_or_else(|| CoreError::invalid_arg("TLS missing"))?;
        let nonce = twilight_bridge::random_base64url(32)?;
        let commitment = URL_SAFE_NO_PAD.encode(Sha256::digest(nonce.as_bytes()));
        let (status, ticket) = twilight_bridge::remote::tls_json_call(
            addr,
            &fp,
            "POST",
            "/api/pair/requests",
            None,
            Some(&json!({"deviceName":"Migration acceptance","commitment":commitment})),
        )
        .await?;
        if status != 202 {
            return Err(CoreError::invalid_arg(format!("pair request: {status}")));
        }
        let (status,_)=twilight_bridge::remote::tls_json_call(addr,&fp,"POST","/api/pair/reveal",None,Some(&json!({"requestId":ticket["requestId"],"claimSecret":ticket["claimSecret"],"nonce":nonce}))).await?;
        if status != 200 {
            return Err(CoreError::invalid_arg("pair reveal failed"));
        }
        let expected = twilight_bridge::remote_pairing_code(
            &fp,
            &nonce,
            ticket["serverNonce"].as_str().unwrap(),
        );
        let listener = rt.remote_listener_snapshot().await.unwrap();
        if !listener
            .pending
            .iter()
            .any(|p| p.verification_code.as_deref() == Some(&expected))
        {
            return Err(CoreError::invalid_arg("pair verification differs"));
        }
        if !rt
            .decide_remote_pairing(ticket["requestId"].as_str().unwrap(), true)
            .await
        {
            return Err(CoreError::invalid_arg("pair decision failed"));
        }
        let (status, claim) = twilight_bridge::remote::tls_json_call(
            addr,
            &fp,
            "POST",
            "/api/pair/claim",
            None,
            Some(&json!({"requestId":ticket["requestId"],"claimSecret":ticket["claimSecret"]})),
        )
        .await?;
        if status != 200 {
            return Err(CoreError::invalid_arg("pair claim failed"));
        }
        let mut client = Self {
            addr,
            fingerprint: fp,
            token: claim["token"]
                .as_str()
                .ok_or_else(|| CoreError::invalid_arg("missing token"))?
                .into(),
            epoch: "bootstrap".into(),
            target: listener.server_id,
            serial: 0,
            requests: VecDeque::new(),
        };
        let boot = client.query("state.snapshot", json!({})).await?;
        client.epoch = boot["epoch"].as_str().unwrap().into();
        Ok(client)
    }
    pub async fn raw(&mut self, kind: &str, name: &str, payload: Value) -> CoreResult<Value> {
        // A full migration batch spans more than one production request window.
        // Pace requests before submission; never replay a command after an uncertain reply.
        let window = Duration::from_millis(twilight_bridge::REMOTE_COMMAND_WINDOW_MS + 1);
        while self.requests.len() >= twilight_bridge::REMOTE_MAX_COMMANDS_PER_WINDOW {
            let deadline = *self.requests.front().unwrap() + window;
            tokio::time::sleep_until(deadline).await;
            self.requests.pop_front();
        }
        while self.requests.front().is_some_and(|sent| sent.elapsed() >= window) {
            self.requests.pop_front();
        }
        eprintln!("remote acceptance: {kind} {name}");
        self.serial += 1;
        let body = json!({"protocolVersion":1,"targetId":self.target,"zoneId":"local","epoch":self.epoch,"requestId":format!("acceptance-{}",self.serial),"kind":kind,"name":name,"payload":payload});
        let (status, value) = twilight_bridge::remote::tls_json_call(
            self.addr,
            &self.fingerprint,
            "POST",
            "/api/core/rpc",
            Some(&self.token),
            Some(&body),
        )
        .await?;
        self.requests.push_back(tokio::time::Instant::now());
        if status != 200 {
            return Err(CoreError::invalid_arg(format!("{name}: HTTP {status}")));
        }
        Ok(value)
    }
    pub async fn query(&mut self, name: &str, payload: Value) -> CoreResult<Value> {
        let reply = self.raw("query", name, payload).await?;
        checked(name, reply)
    }
    pub async fn command(&mut self, name: &str, payload: Value) -> CoreResult<Value> {
        let reply = self.raw("command", name, payload).await?;
        Ok(checked(name, reply)?["result"].clone())
    }
    pub async fn upload(
        &mut self,
        namespace: &str,
        zone: Option<&str>,
        kind: Option<&str>,
        file: &str,
        bytes: &[u8],
    ) -> CoreResult<Value> {
        let mut p = json!({"fileName":file,"byteSize":bytes.len()});
        if let Some(zone) = zone {
            p["zoneId"] = zone.into();
        }
        if let Some(kind) = kind {
            p["kind"] = kind.into();
        }
        let begin = self
            .command(&format!("{namespace}.upload.begin"), p)
            .await?;
        let id = begin["uploadId"].clone();
        let chunk = begin["chunkBytes"].as_u64().unwrap() as usize;
        for (offset, bytes) in bytes.chunks(chunk).enumerate() {
            let mut p = json!({"uploadId":id,"offset":offset*chunk,"data":STANDARD.encode(bytes)});
            if let Some(zone) = zone {
                p["zoneId"] = zone.into();
            }
            self.command(&format!("{namespace}.upload.chunk"), p)
                .await?;
        }
        Ok(id)
    }
    pub fn fixture_plugin() -> CoreResult<Vec<u8>> {
        Self::fixture_plugin_version("1.0.0")
    }
    pub fn fixture_plugin_version(version: &str) -> CoreResult<Vec<u8>> {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file("plugin.json", options)
            .map_err(|e| CoreError::invalid_arg(e.to_string()))?;
        write!(
            zip,
            "{}",
            json!({"id":"com.example.remote-acceptance","name":"远程安装验收","version":version,"description":"Isolated remote management fixture","author":"Tests","license":"MIT","type":["tool"],"main":"index.mjs","engines":{"twilightEcho":"*"},"apiVersion":4,"permissions":[]})
        )?;
        zip.start_file("index.mjs", options)
            .map_err(|e| CoreError::invalid_arg(e.to_string()))?;
        zip.write_all(b"export function activate() {}")?;
        Ok(zip
            .finish()
            .map_err(|e| CoreError::invalid_arg(e.to_string()))?
            .into_inner())
    }
    pub async fn download_profile(&mut self, zone: &str, download: &Value) -> CoreResult<Vec<u8>> {
        let size = download["byteSize"]
            .as_u64()
            .ok_or_else(|| CoreError::invalid_arg("download size missing"))?;
        let mut bytes = Vec::new();
        while (bytes.len() as u64) < size {
            let chunk = self
                .query(
                    "zones.dsp.profile.chunk",
                    json!({"zoneId":zone,"downloadId":download["downloadId"],"offset":bytes.len()}),
                )
                .await?;
            let data = STANDARD
                .decode(chunk["data"].as_str().unwrap_or(""))
                .map_err(|e| CoreError::invalid_arg(e.to_string()))?;
            if data.is_empty() || bytes.len() as u64 + data.len() as u64 > size {
                return Err(CoreError::invalid_arg("invalid download chunk"));
            }
            bytes.extend(data);
        }
        Ok(bytes)
    }
}
fn checked(name: &str, reply: Value) -> CoreResult<Value> {
    if reply["ok"] != true {
        return Err(CoreError::invalid_arg(format!(
            "{name}: {}",
            reply["error"]
        )));
    }
    Ok(reply["value"].clone())
}
