//! First-party Portable Core metadata service. Its compiled program is immutable, has no
//! module loader, and shares neither globals nor database capabilities with installed plugins.
use crate::runtime::abort::AbortRegistry;
use crate::{
    PluginError, Result,
    proxy::ProxyAwareHttpClient,
    runtime::polyfills::{SandboxHostShared, install_builtin_polyfills},
};
use rquickjs::{AsyncContext, AsyncRuntime, CatchResultExt, Function, Promise, promise::Promised};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    future::Future,
    path::PathBuf,
    pin::Pin,
    sync::{Arc, atomic::AtomicU64},
};
use tokio::{sync::Mutex, task::JoinHandle};
pub type MetadataFuture = Pin<Box<dyn Future<Output = std::result::Result<Value, String>> + Send>>;
pub type MetadataPort = Arc<dyn Fn(String, Value) -> MetadataFuture + Send + Sync>;
pub type MetadataRealm = PortableRealm;
#[derive(Clone,Copy)]
pub(crate) enum Program { Metadata, Movie, Browse, PlaylistImport }
impl Program {
    fn names(self)->(&'static str,&'static str,&'static str,&'static str,&'static str) {
        match self {
            Self::Metadata=>("builtin-metadata","__metadataCall","__metadataAbort","__metadataAct",include_str!("../assets/metadata-adapters.js")),
            Self::PlaylistImport=>("builtin-playlist-import","__importCall","__importAbort","__importAct",include_str!("../assets/playlist-import.js")),
            Self::Browse=>("builtin-provider-browse","__browseCall","__browseAbort","__browseAct",include_str!("../assets/provider-browse.js")),
            Self::Movie=>("builtin-playing-movie","__movieCall","__movieAbort","__movieAct",include_str!("../assets/movie-resolver.js")),
        }
    }
}
pub struct PortableRealm {
    action:&'static str,
    ctx: AsyncContext,
    rt: AsyncRuntime,
    shared: SandboxHostShared,
    drive: JoinHandle<()>,
    aborts: AbortRegistry,
}
fn js(e: rquickjs::Error) -> PluginError {
    PluginError::Runtime(e.to_string())
}
impl PortableRealm {
    pub async fn start(http: ProxyAwareHttpClient, port: MetadataPort) -> Result<Self> {
        Self::start_program(Program::Metadata,http,port).await
    }
    pub async fn start_import(http:ProxyAwareHttpClient,port:MetadataPort)->Result<Self>{Self::start_program(Program::PlaylistImport,http,port).await}
    pub async fn start_browse(http:ProxyAwareHttpClient,port:MetadataPort)->Result<Self>{
        Self::start_program(Program::Browse,http,port).await
    }
    pub(crate) async fn start_program(program:Program,http:ProxyAwareHttpClient,port:MetadataPort)->Result<Self>{
        let (name,call,abort,action,script)=program.names();
        let rt = AsyncRuntime::new().map_err(js)?;
        rt.set_memory_limit(if matches!(program,Program::PlaylistImport){384 * 1024 * 1024}else{96 * 1024 * 1024}).await;
        rt.set_max_stack_size(2 * 1024 * 1024).await;
        let ctx = AsyncContext::full(&rt).await.map_err(js)?;
        let shared = SandboxHostShared {
            plugin_id: name.into(),
            plugin_root: PathBuf::new(),
            log_path: None,
            log_write_lock: Arc::new(std::sync::Mutex::new(())),
            permissions: Arc::new(HashSet::new()),
            http,
            allow_loopback_http: false,
            next_id: Arc::new(AtomicU64::new(1)),
            timer_tasks: Default::default(),
            fetch_bodies: Default::default(),
            fetch_aborts: Default::default(),
            ws_senders: Default::default(),
            pending_rpcs: Default::default(),
            logs: Default::default(),
            ctx_holder: Arc::new(Mutex::new(Some(ctx.clone()))),
        };
        let aborts = AbortRegistry::default();
        let pending = aborts.clone();
        let cancel = aborts.clone();
        let init=ctx.with(|c|->Result<()>{
 install_builtin_polyfills(&c,shared.clone())?;let g=c.globals();
 if matches!(program,Program::PlaylistImport){g.set("__importNewId",Function::new(c.clone(),||uuid::Uuid::new_v4().to_string()).map_err(js)?).map_err(js)?;}
 if matches!(program,Program::Metadata){g.set("__metadataUuid",Function::new(c.clone(),||uuid::Uuid::new_v4().to_string()).map_err(js)?).map_err(js)?;}
 g.set(call,Function::new(c.clone(),move|id:u32,op:String,arg:String|{
   let port=port.clone();let cancellation=(op=="http"||op=="provider"||(matches!(program,Program::PlaylistImport)&&matches!(op.as_str(),"file"|"local"|"paths"|"authorize"))).then(||pending.register(id));
   Promised(async move{
    let r=async{let data=serde_json::from_str(&arg).map_err(|_|"Invalid metadata port argument".to_string())?;
       match cancellation{
         Some((_ticket,rx))=>tokio::select!{biased; _=rx=>Err("Metadata request cancelled".into()),result=port(op,data)=>result},
         None=>port(op,data).await,
       }
    }.await;
    match r{Ok(v)=>json!({"result":v}),Err(e)=>json!({"error":e})}.to_string()
   })
 }).map_err(js)?).map_err(js)?;
 g.set(abort,Function::new(c.clone(),move|id:u32|{cancel.cancel(id);}).map_err(js)?).map_err(js)?;
 c.eval::<(),_>(script).catch(&c).map_err(|e|PluginError::Runtime(format!("{name} initialization: {e}")))?;Ok(())
 }).await;
        if let Err(e) = init {
            *shared.ctx_holder.lock().await = None;
            return Err(e);
        }
        let drive = tokio::spawn(rt.drive());
        Ok(Self {
            action,ctx,
            rt,
            shared,
            drive,
            aborts,
        })
    }
    pub async fn act(&self, op: &str, input: Value) -> Result<Value> {
        let op = op.to_owned();
        let input = input.to_string();
        let result = self
            .ctx
            .async_with(async |ctx| {
                let f: Function = ctx.globals().get(self.action)?;
                let p: Promise = f.call((op, input))?;
                p.into_future::<String>().await
            })
            .await
            .map_err(js)?;
        let mut out: Value = serde_json::from_str(&result)?;
        if let Some(e) = out["error"].as_str() {
            return Err(PluginError::Runtime(e.into()));
        }
        Ok(out["result"].take())
    }
    pub async fn shutdown(&self) {
        let _ = self.act("stop", Value::Null).await;
        self.aborts.clear();
        self.shared.shutdown_background_tasks().await;
        *self.shared.ctx_holder.lock().await = None;
        self.drive.abort();
        self.rt.run_gc().await;
    }
}

/// A bounded transport for the immutable first-party adapters. Never surface URLs,
/// credentials or private response bodies in persisted task errors.
pub async fn public_request(
    http: &ProxyAwareHttpClient,
    q: &Value,
) -> std::result::Result<Value, String> {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let raw = q["url"].as_str().ok_or("Missing metadata URL")?;
    let method = match q["method"].as_str() {
        Some("GET") => reqwest::Method::GET,
        Some("POST") => reqwest::Method::POST,
        _ => return Err("Unsupported metadata HTTP method".into()),
    };
    let headers: Vec<(String, String)> =
        serde_json::from_value(q["headers"].clone()).map_err(|_| "Invalid metadata headers")?;
    let response = http
        .metadata_request(
            raw,
            method,
            &headers,
            q["body"].as_str().map(str::as_bytes),
            q["redirect"] == "manual",
        )
        .await
        .map_err(|_| "Metadata network request failed".to_string())?;
    Ok(
        json!({"status":response.status,"headers":response.headers,"body":STANDARD.encode(response.body)}),
    )
}
