use serde_json::Value;
use std::future::Future;

pub(super) struct Reply {
    pub snapshot: Option<Value>,
    pub error: Option<String>,
}

impl Reply {
    pub fn failed(error: String) -> Self {
        Self {
            snapshot: None,
            error: Some(error),
        }
    }
}

/// A missing command reply does not prove the command failed. Read its result
/// from the owner without issuing the scan or repair a second time.
pub(super) async fn read<F, Fut>(action: &'static str, query: Value, mut invoke: F) -> Reply
where
    F: FnMut(&'static str, Value) -> Fut,
    Fut: Future<Output = Result<Value, String>>,
{
    match invoke(action, query).await {
        Ok(snapshot) => Reply {
            snapshot: Some(snapshot),
            error: None,
        },
        Err(error) if action != "status" => Reply {
            snapshot: invoke("status", serde_json::json!({})).await.ok(),
            error: Some(error),
        },
        Err(error) => Reply::failed(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::{
        pin::pin,
        sync::Arc,
        task::{Context, Poll, Wake, Waker},
    };

    // These fake RPC responses are immediately ready; no executor or timers are
    // involved in checking which operations were actually sent to the owner.
    fn resolve(future: impl Future<Output = Reply>) -> Reply {
        struct Noop;
        impl Wake for Noop {
            fn wake(self: Arc<Self>) {}
        }
        let waker = Waker::from(Arc::new(Noop));
        match pin!(future).poll(&mut Context::from_waker(&waker)) {
            Poll::Ready(reply) => reply,
            Poll::Pending => panic!("fixture RPC unexpectedly yielded"),
        }
    }

    #[test]
    fn lost_repair_reply_reads_committed_state_without_replaying_the_write() {
        let mut calls = Vec::new();
        let reply = resolve(read("repair", json!({"refresh": true}), |action, query| {
            calls.push((action, query));
            std::future::ready(if action == "repair" {
                Err("reply lost".into())
            } else {
                Ok(json!({"phase": "repairing", "inspected": 35}))
            })
        }));
        assert_eq!(
            calls,
            vec![("repair", json!({"refresh": true})), ("status", json!({}))]
        );
        assert_eq!(reply.snapshot.unwrap()["phase"], "repairing");
        assert_eq!(reply.error.as_deref(), Some("reply lost"));
    }

    #[test]
    fn failed_reconciliation_keeps_the_command_error_for_delayed_status_recovery() {
        let mut calls = Vec::new();
        let reply = resolve(read("start", json!({}), |action, _| {
            calls.push(action);
            std::future::ready(Err(format!("{action} unavailable")))
        }));
        assert_eq!(calls, ["start", "status"]);
        assert!(reply.snapshot.is_none());
        assert_eq!(reply.error.as_deref(), Some("start unavailable"));
    }

    #[test]
    fn failed_status_yields_to_the_retry_timer_instead_of_looping() {
        let mut calls = Vec::new();
        let reply = resolve(read("status", json!({}), |action, _| {
            calls.push(action);
            std::future::ready(Err("temporarily unavailable".into()))
        }));
        assert_eq!(calls, ["status"]);
        assert!(reply.snapshot.is_none());
    }

    #[test]
    fn acknowledged_command_does_not_add_a_status_round_trip() {
        let mut calls = Vec::new();
        let snapshot = json!({"phase": "ready", "report": {"id": "current"}});
        let reply = resolve(read("start", json!({}), |action, _| {
            calls.push(action);
            std::future::ready(Ok(snapshot.clone()))
        }));
        assert_eq!(calls, ["start"]);
        assert_eq!(reply.snapshot, Some(snapshot));
        assert!(reply.error.is_none());
    }
}
