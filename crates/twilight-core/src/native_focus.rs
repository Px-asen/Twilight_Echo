//! In-process Focus API. Uses the same readers, mutations and playback receipts as remote Core.
use super::*;
impl TwilightRuntime {
    pub async fn native_focus_request(
        &self,
        op: &str,
        args: Value,
        request_id: Option<String>,
        cancel: Arc<AtomicBool>,
    ) -> std::result::Result<Value, (String, String)> {
        let result:Result<Value>=async {
            if op!="play" && cancel.load(std::sync::atomic::Ordering::Acquire){return Err(Failure("CANCELLED"))}
            if op=="observe" {
                let state=self.remote_library_read("focus.state",json!({})).await?;
                let epoch=self.remote_rpc.lock().epoch.clone();
                let contexts=self.effective_album_contexts().await?;
                let legacy=twilight_db::focus_store::list_presets(self.app.db()).map_err(|_|Failure("FAILED"))?.into_iter().filter(|p|serde_json::from_str::<twilight_db::focus_store::FocusNode>(&p.ast_json).is_ok()).map(|p|json!({"id":p.id,"name":p.name})).collect::<Vec<_>>();
                return Ok(json!({"epoch":epoch,"state":state,"contexts":contexts,"separators":self.app.settings().snapshot().genre_separators,"pluginsRevision":self.plugin_manager().runtime_revision(),"legacyPresets":legacy}));
            }
            if op=="genres" {return self.remote_library_read("tree",args).await}
            let name=match op {"query"=>"focus.query","facets"=>"focus.facets","saved"=>"focus.saved.list","create"=>"focus.saved.create","rename"=>"focus.saved.rename","update"=>"focus.saved.update","delete"=>"focus.saved.delete","play"=>"focus.play","playStatus"=>"focus.play.status","tags"=>"tags.list",_=>return Err(Failure("INVALID_REQUEST"))};
            let env=Envelope{request:request_id.unwrap_or_else(||uuid::Uuid::new_v4().to_string()),command_id:None,epoch:self.remote_rpc.lock().epoch.clone(),command:COMMANDS.contains(&name),name:name.into(),payload:args,expected:None};
            if name=="focus.play" {
                if self.remote_library_read("remote.validate",json!({"name":name,"payload":env.payload})).await?!=true{return Err(Failure("INVALID_REQUEST"))}
                return Box::pin(self.remote_focus_play_cancellable(&env,"desktop-focus",cancel)).await;
            }
            self.remote_protocol_library(&env,"desktop-focus").await
        }.await;
        result.map_err(|e| (message(e.0).to_owned(), e.0.to_owned()))
    }
}
