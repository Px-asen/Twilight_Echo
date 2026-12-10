//! The production browse state machine, driven by native input and async replies. No DOM or WebView.
use rquickjs::{CatchResultExt, Context, Function, Runtime};
use serde_json::Value;
pub(crate) struct ViewSession {
    action: &'static str,
    frame: &'static str,
    ctx: Context,
    _vm: Runtime,
}
impl ViewSession {
    pub fn with(
        program: &'static str,
        action: &'static str,
        frame: &'static str,
    ) -> Result<Self, String> {
        let vm = Runtime::new().map_err(|e| e.to_string())?;
        vm.set_memory_limit(48 * 1024 * 1024);
        vm.set_max_stack_size(2 * 1024 * 1024);
        let ctx = Context::full(&vm).map_err(|e| e.to_string())?;
        ctx.with(|c| {
            c.eval::<(), _>(program)
                .catch(&c)
                .map_err(|e| e.to_string())
        })?;
        Ok(Self {
            ctx,
            _vm: vm,
            action,
            frame,
        })
    }
    pub fn call(&self, name: &str, args: Value) -> Result<Value, String> {
        self.ctx.with(|c| {
            let f: Function = c.globals().get(self.action).map_err(|e| e.to_string())?;
            f.call::<_, ()>((name, args.to_string()))
                .catch(&c)
                .map_err(|e| e.to_string())?;
            while c.execute_pending_job() {}
            let snapshot: Function = c.globals().get(self.frame).map_err(|e| e.to_string())?;
            let s: String = snapshot.call(()).catch(&c).map_err(|e| e.to_string())?;
            serde_json::from_str(&s).map_err(|e| e.to_string())
        })
    }
}
