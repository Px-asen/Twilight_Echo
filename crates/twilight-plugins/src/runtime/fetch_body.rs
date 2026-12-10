//! Per-worker body handles. A socket is polled only for an outstanding reader
//! demand. Each reply fits one IPC frame; the size limit covers the entire
//! decoded body, not each individual pull.
use bytes::Bytes;
use futures::{Stream, StreamExt};
use std::{
    collections::HashMap,
    pin::Pin,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::{mpsc, oneshot, watch};

type Body = Pin<Box<dyn Stream<Item = Result<Bytes, String>> + Send>>;
type Chunk = Result<Option<Bytes>, String>;
type Pull = oneshot::Sender<Chunk>;
const FRAME_BYTES: usize = 64 * 1024;
const OPEN_LIMIT: usize = 64;
const CLOSED: &str = "Response body is closed or its request expired";
#[derive(Clone)]
struct Handle {
    requests: mpsc::Sender<Pull>,
    cancel: watch::Sender<bool>,
}
#[derive(Clone, Default)]
pub struct BodyPool(Arc<Mutex<HashMap<u64, Handle>>>);
impl BodyPool {
    pub(crate) fn open(
        &self,
        id: u64,
        resp: reqwest::Response,
        limit: usize,
        lease: Duration,
    ) -> Result<(), String> {
        if resp.content_length().is_some_and(|n| n > limit as u64) {
            return Err(format!(
                "HTTP response Content-Length exceeds limit {limit}"
            ));
        }
        self.insert(
            id,
            Box::pin(
                resp.bytes_stream()
                    .map(|c| c.map_err(|e| format!("failed reading HTTP body stream: {e}"))),
            ),
            limit,
            lease,
        )
    }
    fn insert(&self, id: u64, body: Body, limit: usize, lease: Duration) -> Result<(), String> {
        let (tx, rx) = mpsc::channel(1);
        let (stop, stop_rx) = watch::channel(false);
        {
            let mut map = self.0.lock().unwrap();
            if map.contains_key(&id) {
                return Err("response body ID already open".into());
            }
            if map.len() >= OPEN_LIMIT {
                return Err(
                    "too many unread response bodies; consume or cancel an earlier response".into(),
                );
            }
            map.insert(
                id,
                Handle {
                    requests: tx.clone(),
                    cancel: stop,
                },
            );
        }
        let pool = Arc::downgrade(&self.0);
        tokio::spawn(async move {
            tokio::select! {biased;
                _=cancelled(stop_rx)=>{},
                _=service(rx,body,limit,lease)=>{},
            }
            if let Some(pool) = pool.upgrade() {
                let mut map = pool.lock().unwrap();
                if map.get(&id).is_some_and(|h| h.requests.same_channel(&tx)) {
                    map.remove(&id);
                }
            }
        });
        Ok(())
    }
    pub(crate) async fn pull_wire(&self, id: u64) -> String {
        use base64::Engine;
        use serde_json::json;
        match self.pull(id).await {
            Ok(Some(part)) => {
                json!({"done":false,"data":base64::engine::general_purpose::STANDARD.encode(part)})
            }
            Ok(None) => json!({"done":true}),
            Err(e) => json!({"__twilightError":true,"message":crate::redact_sensitive_text(&e)}),
        }
        .to_string()
    }
    pub(crate) async fn pull(&self, id: u64) -> Chunk {
        let handle = self
            .0
            .lock()
            .unwrap()
            .get(&id)
            .cloned()
            .ok_or_else(|| CLOSED.to_owned())?;
        let (tx, rx) = oneshot::channel();
        handle
            .requests
            .send(tx)
            .await
            .map_err(|_| CLOSED.to_owned())?;
        rx.await.map_err(|_| CLOSED.to_owned())?
    }
    pub(crate) fn cancel(&self, id: u64) {
        if let Some(h) = self.0.lock().unwrap().remove(&id) {
            h.cancel.send_replace(true);
        }
    }
    pub(crate) fn close(&self) {
        for (_, h) in self.0.lock().unwrap().drain() {
            h.cancel.send_replace(true);
        }
    }
}
async fn cancelled(mut stop: watch::Receiver<bool>) {
    if !*stop.borrow() {
        let _ = stop.changed().await;
    }
}
async fn service(mut rx: mpsc::Receiver<Pull>, mut body: Body, limit: usize, lease: Duration) {
    let mut seen = 0usize;
    let mut remaining = Bytes::new();
    while let Ok(Some(reply)) = tokio::time::timeout(lease, rx.recv()).await {
        while remaining.is_empty() {
            match body.next().await {
                None => {
                    let _ = reply.send(Ok(None));
                    return;
                }
                Some(Err(e)) => {
                    let _ = reply.send(Err(e));
                    return;
                }
                Some(Ok(chunk)) => {
                    if chunk.len() > limit.saturating_sub(seen) {
                        let _ = reply.send(Err(format!(
                            "HTTP response body exceeded max {limit} bytes"
                        )));
                        return;
                    }
                    seen += chunk.len();
                    remaining = chunk;
                }
            }
        }
        let part = remaining.split_to(remaining.len().min(FRAME_BYTES));
        if reply.send(Ok(Some(part))).is_err() {
            return;
        }
    }
}

#[cfg(test)]
#[path = "fetch_body_tests.rs"]
mod tests;
