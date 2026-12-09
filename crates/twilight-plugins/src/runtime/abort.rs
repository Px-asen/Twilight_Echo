//! Register synchronously before exposing an async operation to JS: an immediate abort
//! must not race the first poll of its Rust future. Dropping a ticket removes its entry.
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};
use tokio::sync::oneshot;
#[derive(Clone, Default)]
pub(crate) struct AbortRegistry(Arc<Mutex<HashMap<u32, oneshot::Sender<()>>>>);
pub(crate) struct Ticket {
    registry: AbortRegistry,
    id: u32,
}
impl Drop for Ticket {
    fn drop(&mut self) {
        self.registry.0.lock().unwrap().remove(&self.id);
    }
}
impl AbortRegistry {
    pub fn register(&self, id: u32) -> (Ticket, oneshot::Receiver<()>) {
        let (tx, rx) = oneshot::channel();
        self.0.lock().unwrap().insert(id, tx);
        (
            Ticket {
                registry: self.clone(),
                id,
            },
            rx,
        )
    }
    pub fn cancel(&self, id: u32) {
        if let Some(tx) = self.0.lock().unwrap().remove(&id) {
            let _ = tx.send(());
        }
    }
    pub fn clear(&self) {
        self.0.lock().unwrap().clear();
    }
}
