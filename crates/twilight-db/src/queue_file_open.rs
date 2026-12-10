//! Accept the exact occurrences already acknowledged by the decoder, without replacing previous queue rows.
use super::*;
pub fn commit_file_open(db:&TwilightDb,expected:Option<&LibraryQueueSnapshot>,queue_id:&str,items:&[QueueInsertItem],ids:&[String],mode:QueuePlayMode)->DbResult<LibraryQueueSnapshot>{
 if items.is_empty()||ids.len()!=items.len(){return Err(DbError::invalid_arg("没有可打开的文件"))}
 db.write(|tx|{let Some(before)=expected else{return create_queue_from_rows(tx,Some(queue_id),items.len(),QueueOrder::Original,Some(mode),Some(0),"manual",None,Some(ids),|i|Ok(items[i].clone()))};
 let live=get_queue_snapshot_conn(tx,queue_id)?;if live.revision!=before.revision||live.selected_entry_id!=before.selected_entry_id||live.total!=before.total{return Err(DbError::StaleRevision{expected:before.revision,actual:live.revision})}
 let n=items.len();let originals:i64=tx.query_row("SELECT coalesce(max(original_position)+1,0) FROM queue_entries WHERE queue_id=?",[queue_id],|r|r.get(0))?;
 let mut insert=tx.prepare_cached("INSERT INTO queue_entries(queue_id,position,original_position,entry_id,track_id) VALUES(?1,?2,?3,?4,?5)")?;
 let mut snap=tx.prepare_cached("INSERT INTO queue_snapshots(queue_id,entry_id,payload_json) VALUES(?1,?2,?3)")?;
 for(i,item)in items.iter().enumerate(){insert.execute(params![queue_id,(live.total+i) as i64,originals+i as i64,ids[i],item.track_id])?;if let Some(v)=&item.snapshot_json{snap.execute(params![queue_id,ids[i],v])?;}}
 drop(insert);drop(snap);let revision=live.revision+1;let now=crate::library::now_epoch_ms();let previous_history=latest_history_id(tx,queue_id,live.revision)?;
 let history=serde_json::json!({"previousHistoryId":previous_history,"total":live.total,"order":live.ordering.as_str(),"playMode":live.play_mode.map(QueuePlayMode::as_str),"selectedEntryId":live.selected_entry_id,"entryIds":ids});
 tx.execute("UPDATE queues SET total_count=?1,selected_entry=?2,revision=?3,updated_at=?4 WHERE id=?5",params![(live.total+n) as i64,ids[0],revision,now,queue_id])?;
 record_history_tx(tx,queue_id,revision,"insert",&history.to_string(),None,now)?;get_queue_snapshot_conn(tx,queue_id)
 })
}
