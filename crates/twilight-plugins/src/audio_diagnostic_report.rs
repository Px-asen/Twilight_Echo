//! The same first-party verdict, reason registry, and timeline formatter as the Electron client.
use crate::{PluginError, Result};
use rquickjs::{CatchResultExt, Context, Function, Runtime};
use serde::Deserialize;
use serde_json::Value;

#[derive(Deserialize)]
pub struct Report {
    pub report: Value,
    pub markdown: String,
}

pub fn render(snapshot: &Value) -> Result<Report> {
    let rt = Runtime::new().map_err(|e| PluginError::Runtime(e.to_string()))?;
    rt.set_memory_limit(192 * 1024 * 1024);
    rt.set_max_stack_size(4 * 1024 * 1024);
    let cx = Context::full(&rt).map_err(|e| PluginError::Runtime(e.to_string()))?;
    cx.with(|ctx| {
        ctx.eval::<(), _>(include_str!("../assets/audio-diagnostics.js"))
            .catch(&ctx)
            .map_err(|e| PluginError::Runtime(e.to_string()))?;
        let call: Function = ctx
            .globals()
            .get("nativeAudioReport")
            .map_err(|e| PluginError::Runtime(e.to_string()))?;
        let result: String = call
            .call((serde_json::to_string(snapshot)?,))
            .catch(&ctx)
            .map_err(|e| PluginError::Runtime(e.to_string()))?;
        Ok(serde_json::from_str(&result)?)
    })
}
