//! File Explorer accepts physical files only. Stage the new current/next in the decoder before
//! appending selected occurrences to the user's queue. A failed decoder or CAS restores the last transport.
use super::*;
impl PlaybackCoordinator{
 pub fn play_opened_files(&self,expected:&PlaybackCoordinatorState,items:&[QueueInsertItem])->CoreResult<PlaybackCoordinatorState>{
 let locale = self.resolved_locale();
 let _serial=self.transport_serial.lock();self.ensure_audio_recovered()?;let previous=self.check_search_transport(expected,&std::sync::atomic::AtomicBool::new(false))?;let stack=self.native().ok_or_else(||CoreError::NotFound(crate::i18n::pick(locale, "音频引擎不可用", "Audio engine is unavailable").into()))?;
 if items.is_empty(){return Err(CoreError::invalid_arg(crate::i18n::pick(locale, "没有可播放的音频文件", "No playable audio files")))}let prev_info=stack.engine.playback_info()?;let old=previous.window.as_ref().map(|w|&w.queue);let mode=previous.play_mode;let id=old.map(|q|q.id.clone()).unwrap_or_else(||Uuid::new_v4().to_string());let ids:Vec<_>=items.iter().map(|_|Uuid::new_v4().to_string()).collect();
 let total=old.map_or(0,|q|q.total);let pending=twilight_db::queue::LibraryQueueSnapshot{id:id.clone(),state:"ready".into(),ordering:old.map_or(QueueOrder::Original,|q|q.ordering),play_mode:Some(to_queue_play_mode(mode)),selected_entry_id:Some(ids[0].clone()),index:total as i64,total:total+items.len(),revision:old.map_or(1,|q|q.revision+1),can_undo:false,undo_label:None,source_kind:old.map_or_else(||"manual".into(),|q|q.source_kind.clone())};
 let row=|i:usize|QueueEntryView{entry_id:ids[i].clone(),position:total+i,original_position:total+i,track_id:items[i].track_id.clone(),snapshot_json:items[i].snapshot_json.clone(),track:None};
 let selected=row(0);let duration=entry_duration_seconds(&selected);let window=QueuePlaybackWindow{queue:pending,current:Some(selected.clone()),next:(items.len()>1).then(||row(1))};
 self.stop_output_test();self.interrupt_desktop_stop()?;
 let result=(||->CoreResult<_>{self.sync_native_window_inner(&window,mode,true,0.,false)?;twilight_db::queue::commit_file_open(&self.db,old,&id,items,&ids,to_queue_play_mode(mode))?;Ok(LibraryNativeQueueMaintainer::bind(&self.db,&id)?)})();
 let staged=match result{Ok(v)=>v,Err(err)=>{let rollback=(||->CoreResult<()>{
 if let Some(ref w)=previous.window&&w.current.is_some(){let playing=matches!(previous.clock.state,PlaybackTransportState::Playing|PlaybackTransportState::Loading);let pos=if prev_info.position.is_finite(){prev_info.position.max(0.)}else{previous.clock.position};self.sync_native_window_inner(w,mode,playing,pos,false)?;self.clock.lock().seek(pos,Some(previous.clock.state),now_epoch_ms());stack.dsp.request_playback_rate(prev_info.playback_rate)?;}else{stack.engine.stop()?;}Ok(())})();
 return match rollback{Ok(())=>Err(err),Err(recovery)=>Err(CoreError::Conflict(match locale{crate::i18n::AppLocale::ZhCn=>format!("打开文件失败：{err}；恢复原播放失败：{recovery}"),crate::i18n::AppLocale::EnUs=>format!("Failed to open file: {err}; failed to restore previous playback: {recovery}")}))}}};
 let now=now_epoch_ms();let accepted=staged.current_window().cloned();self.finish_listening_session(now,false);*self.maintainer.lock()=Some(staged);self.reset_ab_loop_for_entry(Some(&selected),Some(duration));self.clock.lock().begin(PlaybackClockTransition{track_id:selected.track_id.clone(),position:0.,duration:Some(duration),rate:Some(prev_info.playback_rate),state:Some(PlaybackTransportState::Playing)},now);*self.last_played_entry.lock()=None;self.record_played_entry(&selected,mode,now);self.start_listening_session(&selected,now,true);Ok(self.state_with_window(accepted))
 }
}
