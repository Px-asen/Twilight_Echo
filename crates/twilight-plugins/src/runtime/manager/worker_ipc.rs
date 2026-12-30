use super::*;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use rquickjs::promise::Promised;

const SYNC_TIMEOUT: Duration = Duration::from_secs(15);

pub(super) fn install_worker_ipc_overrides(
    ctx: &Ctx<'_>,
    bridge: &Arc<WorkerReverseBridge>,
    has_tickets: bool,
    has_wallpaper: bool,
    has_playlist_bridge: bool,
    has_kugou: bool,
) -> Result<()> {
    if has_playlist_bridge {
        install_playlist_bridge(ctx, bridge)?;
    }
    if has_kugou {
        install_kugou_fetch(ctx, bridge)?;
    }
    install_settings(ctx, bridge)?;
    install_files(ctx, bridge)?;
    install_ncm(ctx, bridge)?;
    install_auth(ctx, bridge)?;
    if has_tickets {
        install_audio_tickets(ctx, bridge)?;
    }
    if has_wallpaper {
        install_wallpaper(ctx, bridge)?;
    }
    install_network(ctx, bridge)?;
    Ok(())
}

fn install_files(ctx: &Ctx<'_>, bridge: &Arc<WorkerReverseBridge>) -> Result<()> {
    let globals = ctx.globals();
    let br = Arc::clone(bridge);
    globals
        .set(
            "__twilight_host_files_call",
            Function::new(ctx.clone(), move |op: String, path: String, offset: Option<u64>, length: Option<usize>| {
                let br = Arc::clone(&br);
                Promised(async move {
                    match br
                        .call_async(ReverseHostOp::FilesystemRead { op, path, offset, length })
                        .await
                    {
                        Ok(value) => json!({ "ok": value }).to_string(),
                        Err(error) => json!({ "error": redact_sensitive_text(&error.message) }).to_string(),
                    }
                })
            })
            .map_err(|e| PluginError::Runtime(e.to_string()))?,
        )
        .map_err(|e| PluginError::Runtime(e.to_string()))?;
    Ok(())
}

fn install_playlist_bridge(ctx: &Ctx<'_>, bridge: &Arc<WorkerReverseBridge>) -> Result<()> {
    let globals = ctx.globals();
    let br = Arc::clone(bridge);
    globals
        .set(
            "__playlist_bridge_expand",
            Function::new(
                ctx.clone(),
                move |path: String| -> rquickjs::Result<String> {
                    br.call_sync(
                        ReverseHostOp::PlaylistBridge {
                            op: "expand".into(),
                            path,
                        },
                        SYNC_TIMEOUT,
                    )
                    .map(|value| value.as_str().unwrap_or_default().to_owned())
                    .map_err(|_| rquickjs::Error::Unknown)
                },
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?,
        )
        .map_err(|e| PluginError::Runtime(e.to_string()))?;
    let br = Arc::clone(bridge);
    globals
        .set(
            "__playlist_bridge_call",
            Function::new(ctx.clone(), move |op: String, path: String| {
                let br = Arc::clone(&br);
                Promised(async move {
                    match br
                        .call_async(ReverseHostOp::PlaylistBridge { op, path })
                        .await
                    {
                        Ok(value) => value.as_str().unwrap_or_default().to_owned(),
                        Err(error) => json!({"ok":false,"error":error.message}).to_string(),
                    }
                })
            })
            .map_err(|e| PluginError::Runtime(e.to_string()))?,
        )
        .map_err(|e| PluginError::Runtime(e.to_string()))?;
    Ok(())
}

fn install_kugou_fetch(ctx: &Ctx<'_>, bridge: &Arc<WorkerReverseBridge>) -> Result<()> {
    let globals = ctx.globals();
    let br = Arc::clone(bridge);
    globals.set("__twilight_kugou_external_fetch",Function::new(ctx.clone(),move |fetch_id:u64,url:String,method:String,headers_json:String,body:Option<String>| {
        let br=Arc::clone(&br);
        Promised(async move {
            match br.call_async(ReverseHostOp::KugouExternalFetch{fetch_id,url,method,headers_json,body}).await {
                Ok(v)=>v.as_str().unwrap_or("{}").to_string(),
                Err(e)=>json!({"__twilightError":true,"message":redact_sensitive_text(&e.message)}).to_string()
            }
        })
    }).map_err(|e|PluginError::Runtime(e.to_string()))?).map_err(|e|PluginError::Runtime(e.to_string()))?;
    Ok(())
}

fn install_settings(ctx: &Ctx<'_>, bridge: &Arc<WorkerReverseBridge>) -> Result<()> {
    let globals = ctx.globals();
    let br = Arc::clone(bridge);
    globals
        .set(
            "__twilight_host_settings_call",
            Function::new(
                ctx.clone(),
                move |op: String, key: Option<String>, val_json: Option<String>| -> String {
                    match br.call_sync(
                        ReverseHostOp::SettingsCall { op, key, val_json },
                        SYNC_TIMEOUT,
                    ) {
                        Ok(val) => val.to_string(),
                        Err(msg) => json!({ "error": msg }).to_string(),
                    }
                },
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?,
        )
        .map_err(|e| PluginError::Runtime(e.to_string()))?;
    Ok(())
}

fn install_ncm(ctx: &Ctx<'_>, bridge: &Arc<WorkerReverseBridge>) -> Result<()> {
    let globals = ctx.globals();
    let br = Arc::clone(bridge);
    globals
        .set(
            "__twilight_host_ncm_invoke",
            Function::new(ctx.clone(), move |route: String, params_json: String| {
                let br = Arc::clone(&br);
                Promised(async move {
                    match br
                        .call_async(ReverseHostOp::NcmInvoke { route, params_json })
                        .await
                    {
                        Ok(val) => val.to_string(),
                        Err(e) => json!({ "error": redact_sensitive_text(&e.message) }).to_string(),
                    }
                })
            })
            .map_err(|e| PluginError::Runtime(e.to_string()))?,
        )
        .map_err(|e| PluginError::Runtime(e.to_string()))?;

    let br_login = Arc::clone(bridge);
    globals
        .set(
            "__twilight_host_ncm_official_login",
            Function::new(ctx.clone(), move |id: u32| {
                let br = Arc::clone(&br_login);
                Promised(async move {
                    match br
                        .call_async(ReverseHostOp::NcmOfficialLogin { req_id: id })
                        .await
                    {
                        Ok(val) => val.to_string(),
                        Err(e) => json!({ "error": redact_sensitive_text(&e.message) }).to_string(),
                    }
                })
            })
            .map_err(|e| PluginError::Runtime(e.to_string()))?,
        )
        .map_err(|e| PluginError::Runtime(e.to_string()))?;

    let br_cancel = Arc::clone(bridge);
    globals
        .set(
            "__twilight_cancel_ncm_request",
            Function::new(ctx.clone(), move |id: u32| {
                br_cancel.send_cancel_request(CancelRequestScope::Ncm, id);
            })
            .map_err(|e| PluginError::Runtime(e.to_string()))?,
        )
        .map_err(|e| PluginError::Runtime(e.to_string()))?;

    let br_req = Arc::clone(bridge);
    globals
        .set(
            "__twilight_host_ncm_request",
            Function::new(
                ctx.clone(),
                move |path_with_query: String, cookie: Option<String>, id: u32| {
                    let br = Arc::clone(&br_req);
                    Promised(async move {
                        match br
                            .call_async(ReverseHostOp::NcmRequest {
                                req_id: id,
                                path_with_query,
                                cookie,
                            })
                            .await
                        {
                            Ok(val) => val.to_string(),
                            Err(e) => {
                                json!({ "error": redact_sensitive_text(&e.message) }).to_string()
                            }
                        }
                    })
                },
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?,
        )
        .map_err(|e| PluginError::Runtime(e.to_string()))?;

    let br_cache = Arc::clone(bridge);
    globals
        .set(
            "__twilight_host_ncm_cache",
            Function::new(
                ctx.clone(),
                move |op: String, track_id: String, quality: String, url_str: String| {
                    let br = Arc::clone(&br_cache);
                    Promised(async move {
                        match br
                            .call_async(ReverseHostOp::NcmCache {
                                op,
                                track_id,
                                quality,
                                url_str,
                            })
                            .await
                        {
                            Ok(val) => val.to_string(),
                            Err(e) => {
                                json!({ "error": redact_sensitive_text(&e.message) }).to_string()
                            }
                        }
                    })
                },
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?,
        )
        .map_err(|e| PluginError::Runtime(e.to_string()))?;
    Ok(())
}

fn install_auth(ctx: &Ctx<'_>, bridge: &Arc<WorkerReverseBridge>) -> Result<()> {
    let globals = ctx.globals();
    let br_qs = Arc::clone(bridge);
    globals
        .set(
            "__twilight_host_qishui_auth",
            Function::new(ctx.clone(), move |op: String, args_json: String| {
                let br = Arc::clone(&br_qs);
                Promised(async move {
                    match br
                        .call_async(ReverseHostOp::QishuiAuth { op, args_json })
                        .await
                    {
                        Ok(val) => val.to_string(),
                        Err(e) => json!({ "error": redact_sensitive_text(&e.message) }).to_string(),
                    }
                })
            })
            .map_err(|e| PluginError::Runtime(e.to_string()))?,
        )
        .map_err(|e| PluginError::Runtime(e.to_string()))?;

    let br_qq = Arc::clone(bridge);
    globals
        .set(
            "__twilight_host_qqmusic_official_login",
            Function::new(ctx.clone(), move |id: u32| {
                let br = Arc::clone(&br_qq);
                Promised(async move {
                    match br
                        .call_async(ReverseHostOp::QqMusicOfficialLogin { req_id: id })
                        .await
                    {
                        Ok(val) => val.to_string(),
                        Err(e) => json!({ "error": redact_sensitive_text(&e.message) }).to_string(),
                    }
                })
            })
            .map_err(|e| PluginError::Runtime(e.to_string()))?,
        )
        .map_err(|e| PluginError::Runtime(e.to_string()))?;

    let br_qq_cancel = Arc::clone(bridge);
    globals
        .set(
            "__twilight_cancel_qqmusic_login",
            Function::new(ctx.clone(), move |id: u32| {
                br_qq_cancel.send_cancel_request(CancelRequestScope::QqLogin, id);
            })
            .map_err(|e| PluginError::Runtime(e.to_string()))?,
        )
        .map_err(|e| PluginError::Runtime(e.to_string()))?;
    Ok(())
}

fn install_audio_tickets(ctx: &Ctx<'_>, bridge: &Arc<WorkerReverseBridge>) -> Result<()> {
    let globals = ctx.globals();
    let br = Arc::clone(bridge);
    globals
        .set(
            "__twilight_issue_provider_audio",
            Function::new(
                ctx.clone(),
                move |raw: String, cookie: String, ua: String| -> rquickjs::Result<String> {
                    match br.call_sync(
                        ReverseHostOp::IssueOfficialAudio { raw, cookie, ua },
                        SYNC_TIMEOUT,
                    ) {
                        Ok(val) => Ok(val.as_str().unwrap_or_default().to_string()),
                        Err(msg) => Err(rquickjs::Error::new_from_js_message(
                            "JS",
                            "OfficialProvider",
                            msg,
                        )),
                    }
                },
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?,
        )
        .map_err(|e| PluginError::Runtime(e.to_string()))?;
    Ok(())
}

fn install_wallpaper(ctx: &Ctx<'_>, bridge: &Arc<WorkerReverseBridge>) -> Result<()> {
    let globals = ctx.globals();
    for (name, op) in [
        ("__we_project", "project"),
        ("__we_properties", "properties"),
    ] {
        let br = Arc::clone(bridge);
        globals
            .set(
                name,
                Function::new(ctx.clone(), move |raw: String| -> String {
                    br.call_sync(
                        ReverseHostOp::WallpaperOp {
                            op: op.into(),
                            arg: Some(raw),
                        },
                        SYNC_TIMEOUT,
                    )
                    .ok()
                    .and_then(|v| v.as_str().map(str::to_owned))
                    .unwrap_or_else(|| "null".into())
                })
                .map_err(|e| PluginError::Runtime(e.to_string()))?,
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?;
    }
    let br_scan = Arc::clone(bridge);
    globals
        .set(
            "__we_scan",
            Function::new(ctx.clone(), move || -> String {
                match br_scan.call_sync(
                    ReverseHostOp::WallpaperOp {
                        op: "scan".into(),
                        arg: None,
                    },
                    SYNC_TIMEOUT,
                ) {
                    Ok(val) => val.as_str().unwrap_or("{}").to_string(),
                    Err(_) => r#"{"install":null,"items":[]}"#.to_string(),
                }
            })
            .map_err(|e| PluginError::Runtime(e.to_string()))?,
        )
        .map_err(|e| PluginError::Runtime(e.to_string()))?;

    let br_apply = Arc::clone(bridge);
    globals
        .set(
            "__we_apply",
            Function::new(ctx.clone(), move |id: String| -> String {
                match br_apply.call_sync(
                    ReverseHostOp::WallpaperOp {
                        op: "apply".into(),
                        arg: Some(id),
                    },
                    SYNC_TIMEOUT,
                ) {
                    Ok(val) => val.as_str().unwrap_or_default().to_string(),
                    Err(msg) => msg,
                }
            })
            .map_err(|e| PluginError::Runtime(e.to_string()))?,
        )
        .map_err(|e| PluginError::Runtime(e.to_string()))?;

    let br_ctrl = Arc::clone(bridge);
    globals
        .set(
            "__we_control",
            Function::new(ctx.clone(), move |op: String| {
                let _ = br_ctrl.call_sync(
                    ReverseHostOp::WallpaperOp {
                        op: "control".into(),
                        arg: Some(op),
                    },
                    SYNC_TIMEOUT,
                );
            })
            .map_err(|e| PluginError::Runtime(e.to_string()))?,
        )
        .map_err(|e| PluginError::Runtime(e.to_string()))?;

    let br_layout = Arc::clone(bridge);
    globals
        .set(
            "__we_layout",
            Function::new(ctx.clone(), move |raw: String| {
                let _ = br_layout.call_sync(
                    ReverseHostOp::WallpaperOp {
                        op: "layout".into(),
                        arg: Some(raw),
                    },
                    SYNC_TIMEOUT,
                );
            })
            .map_err(|e| PluginError::Runtime(e.to_string()))?,
        )
        .map_err(|e| PluginError::Runtime(e.to_string()))?;
    Ok(())
}

fn install_network(ctx: &Ctx<'_>, bridge: &Arc<WorkerReverseBridge>) -> Result<()> {
    let globals = ctx.globals();
    let br_fetch = Arc::clone(bridge);
    globals
        .set(
            "__twilight_native_fetch",
            Function::new(
                ctx.clone(),
                move |fetch_id: u64,
                      url: String,
                      method: String,
                      headers_json: String,
                      body_val: JsValue<'_>| {
                    let br = Arc::clone(&br_fetch);
                    let body_res: std::result::Result<Option<Vec<u8>>, String> =
                        if body_val.is_null() || body_val.is_undefined() {
                            Ok(None)
                        } else {
                            extract_js_bytes(&body_val)
                                .map(Some)
                                .map_err(|e| e.to_string())
                        };
                    Promised(async move {
                        let body_b64 = match body_res {
                            Ok(Some(bytes)) => Some(B64.encode(bytes)),
                            Ok(None) => None,
                            Err(err_msg) => {
                                return json!({
                                    "__twilightError": true,
                                    "message": redact_sensitive_text(&err_msg),
                                })
                                .to_string();
                            }
                        };
                        match br
                            .call_async(ReverseHostOp::HttpFetch {
                                fetch_id,
                                stream_response: true,
                                url,
                                method,
                                headers_json,
                                body_b64,
                            })
                            .await
                        {
                            Ok(val) => val.as_str().unwrap_or("{}").to_string(),
                            Err(err) => json!({
                                "__twilightError": true,
                                "message": redact_sensitive_text(&err.message),
                            })
                            .to_string(),
                        }
                    })
                },
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?,
        )
        .map_err(|e| PluginError::Runtime(e.to_string()))?;

    let br_read = Arc::clone(bridge);
    globals.set("__twilight_native_fetch_read",Function::new(ctx.clone(),move|id:u64|{let br=br_read.clone();Promised(async move{match br.call_async(ReverseHostOp::HttpBodyRead{fetch_id:id}).await{Ok(val)=>val.as_str().unwrap_or("{}").to_owned(),Err(e)=>json!({"__twilightError":true,"message":redact_sensitive_text(&e.message)}).to_string()}})})).map_err(|e|PluginError::Runtime(e.to_string()))?;
    let br_abort = Arc::clone(bridge);
    globals
        .set(
            "__twilight_native_fetch_abort",
            Function::new(ctx.clone(), move |fetch_id: u64| {
                br_abort.send_cancel_fetch(fetch_id);
            })
            .map_err(|e| PluginError::Runtime(e.to_string()))?,
        )
        .map_err(|e| PluginError::Runtime(e.to_string()))?;

    let br_ws_conn = Arc::clone(bridge);
    globals
        .set(
            "__twilight_native_ws_connect",
            Function::new(
                ctx.clone(),
                move |ws_id: u64, ws_url: String, headers_json: String| -> rquickjs::Result<bool> {
                    match br_ws_conn.call_sync(
                        ReverseHostOp::WsConnect {
                            ws_id,
                            url: ws_url,
                            headers_json,
                        },
                        SYNC_TIMEOUT,
                    ) {
                        Ok(val) => Ok(val.as_bool().unwrap_or(false)),
                        Err(_) => Ok(false),
                    }
                },
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?,
        )
        .map_err(|e| PluginError::Runtime(e.to_string()))?;

    let br_ws_send = Arc::clone(bridge);
    globals
        .set(
            "__twilight_native_ws_send",
            Function::new(
                ctx.clone(),
                move |ws_id: u64, is_binary: bool, val: JsValue<'_>| -> rquickjs::Result<bool> {
                    let bytes = if is_binary {
                        extract_js_bytes(&val)?
                    } else {
                        val.as_string()
                            .and_then(|st| st.to_string().ok())
                            .unwrap_or_default()
                            .into_bytes()
                    };
                    let br = Arc::clone(&br_ws_send);
                    let data_b64 = B64.encode(bytes);
                    tokio::spawn(async move {
                        let _ = br
                            .call_async(ReverseHostOp::WsSend {
                                ws_id,
                                is_binary,
                                data_b64,
                            })
                            .await;
                    });
                    Ok(true)
                },
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?,
        )
        .map_err(|e| PluginError::Runtime(e.to_string()))?;

    let br_ws_close = Arc::clone(bridge);
    globals
        .set(
            "__twilight_native_ws_close",
            Function::new(
                ctx.clone(),
                move |ws_id: u64, code: Option<u16>, reason: Option<String>| {
                    let br = Arc::clone(&br_ws_close);
                    tokio::spawn(async move {
                        let _ = br
                            .call_async(ReverseHostOp::WsClose {
                                ws_id,
                                code,
                                reason,
                            })
                            .await;
                    });
                },
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?,
        )
        .map_err(|e| PluginError::Runtime(e.to_string()))?;
    Ok(())
}

#[allow(unsafe_code)]
fn extract_js_bytes(val: &JsValue<'_>) -> rquickjs::Result<Vec<u8>> {
    if let Some(s) = val.as_string() {
        return Ok(s.to_string()?.into_bytes());
    }
    if let Ok(ta) = TypedArray::<u8>::from_value(val.clone())
        && let Some(slice) = unsafe { ta.as_bytes() }
    {
        return Ok(slice.to_vec());
    }
    if let Some(ab) = ArrayBuffer::from_value(val.clone())
        && let Some(slice) = unsafe { ab.as_bytes() }
    {
        return Ok(slice.to_vec());
    }
    if let Some(obj) = val.as_object() {
        if let Ok(ab) = obj.get::<_, ArrayBuffer>("buffer")
            && let Some(slice) = unsafe { ab.as_bytes() }
        {
            let offset: usize = obj.get("byteOffset").unwrap_or(0);
            let len: usize = obj.get("byteLength").unwrap_or(slice.len());
            if offset.saturating_add(len) <= slice.len() {
                return Ok(slice[offset..offset + len].to_vec());
            }
        }
        let len: usize = obj.get("length").unwrap_or(0);
        if len > 0 {
            let mut out = Vec::with_capacity(len.min(32 * 1024 * 1024));
            for i in 0..len {
                let b: u32 = obj.get(i as u32).unwrap_or(0);
                out.push((b & 0xff) as u8);
            }
            return Ok(out);
        }
    }
    Ok(Vec::new())
}
