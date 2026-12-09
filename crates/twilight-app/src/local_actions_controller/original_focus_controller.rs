use super::*;
impl TwilightDesktopApp {
    pub(super) fn read_original_focus_page(&mut self,offset:usize,cx:&mut Context<Self>){
        let Some(rt)=self.runtime.clone()else{return};let Some(query)=self.local_pages.read(cx).model.curation.original_focus_query.clone()else{return};
        self.local_domain.curation.original_focus_generation=self.local_domain.curation.original_focus_generation.wrapping_add(1);let generation=self.local_domain.curation.original_focus_generation;
        self.local_pages.update(cx,|p,cx|{p.model.curation.original_focus_loading=true;p.model.curation.focus_error=None;cx.notify();});
        let source=query.clone();let job=gpui_tokio::Tokio::spawn(cx,async move{rt.original_focus_query(source,offset).await.map_err(|e|e.to_string())});
        cx.spawn(async move|this,cx|{let result=job.await.map_err(|e|e.to_string()).and_then(|r|r);let _=this.update(cx,|app,cx|{if generation!=app.local_domain.curation.original_focus_generation{return}app.local_pages.update(cx,|p,cx|{
            if p.model.curation.original_focus_query.as_ref()!=Some(&query){return}p.model.curation.original_focus_loading=false;
            match result{Ok(page)=>{p.model.curation.focus_total=page["total"].as_u64().unwrap_or(0) as usize;p.model.curation.original_focus_page=page},Err(e)=>p.model.curation.focus_error=Some(e)}cx.notify();
        });});}).detach();
    }
    pub(super) fn play_original_focus(&mut self,source:Option<String>,cx:&mut Context<Self>){
        let Some(rt)=self.runtime.clone()else{return};let c=&self.local_pages.read(cx).model.curation;
        let Some(query)=c.original_focus_query.clone()else{return};let token=c.original_focus_page["token"].clone();if token.is_null()||c.original_focus_loading{return}
        let worker=rt.clone();let job=gpui_tokio::Tokio::spawn(cx,async move{worker.original_focus_play(query,token,source).await.map_err(|e|e.to_string())});
        cx.spawn(async move|this,cx|{let result=job.await.map_err(|e|e.to_string()).and_then(|r|r);let _=this.update(cx,|app,cx|match result{Ok(state)=>app.project_playback(&rt,&state,cx),Err(e)=>app.local_pages.update(cx,|p,cx|{p.model.curation.focus_error=Some(e);cx.notify();})});}).detach();
    }
}
