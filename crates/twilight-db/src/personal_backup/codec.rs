//! The native client embeds the same checked-in validator, field redactor, merge rules and
//! path rewriter as Electron. The realm has no filesystem or SQL port.
use crate::{DbError, DbResult};
use rquickjs::{CatchResultExt, Context, Function, Runtime};
use serde_json::Value;

pub fn contract(op: &str, input: &Value) -> DbResult<Value> {
    let txt = serde_json::to_string(input)?;
    let vm = Runtime::new().map_err(DbError::invalid_arg)?;
    vm.set_memory_limit(128 * 1024 * 1024 + txt.len().saturating_mul(16));
    vm.set_max_stack_size(4 * 1024 * 1024);
    let context = Context::full(&vm).map_err(DbError::invalid_arg)?;
    context.with(|ctx| {
        ctx.eval::<(), _>(include_str!("../../assets/personal-backup.js"))
            .catch(&ctx)
            .map_err(|e| DbError::invalid_arg(e.to_string()))?;
        let call: Function = ctx
            .globals()
            .get("nativePersonalBackup")
            .map_err(DbError::invalid_arg)?;
        let result: String = call
            .call((op, txt))
            .catch(&ctx)
            .map_err(|e| DbError::invalid_arg(e.to_string()))?;
        serde_json::from_str(&result).map_err(Into::into)
    })
}
