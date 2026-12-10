//! Build queue snapshots from the selected physical files, not their suffixes.
//! CUE references belong to the sheet's containing directory, not the process cwd.
use twilight_core::twilight_db::queue::QueueInsertItem;
use twilight_core::twilight_media::{cue::{self,CueBaseTrackMetadata}, tags::{self,AudioMetadata}};
use twilight_win32::window_ops::{AssociatedFileEntry,AssociatedFileKind};
use serde_json::{json,Value};
use std::{io::Read,path::Path};
type Items=Result<Vec<QueueInsertItem>,String>;
fn inspect(path:&Path)->Result<(AudioMetadata,u64),String>{
 let info=path.metadata().map_err(|e|e.to_string())?;if !info.is_file(){return Err("不是本地音频文件".into())}
 let m=tags::read_audio_metadata(path,false).map_err(|e|format!("不能读取音频：{e}"))?;
 if !m.duration_seconds.is_finite()||m.duration_seconds<=0.{return Err("音频没有可播放的时长".into())}
 Ok((m,info.len()))
}
fn physical(path:&Path,m:&AudioMetadata,size:u64)->Result<Value,String>{
 let mut v=serde_json::to_value(m).map_err(|e|e.to_string())?;
 let map=v.as_object_mut().unwrap();map.remove("cover");map.remove("coverBytes");map.remove("durationSeconds");
 let gains=serde_json::to_value(m.replay_gain).map_err(|e|e.to_string())?;if let Some(g)=gains.as_object(){map.extend(g.clone())}
 map.insert("source".into(),json!("local"));map.insert("filePath".into(),json!(path));map.insert("duration".into(),json!(m.duration_seconds));map.insert("size".into(),json!(size));
 if m.title.trim().is_empty(){map.insert("title".into(),json!(path.file_stem().and_then(|s|s.to_str()).unwrap_or("未知歌曲")));}Ok(v)
}
fn snapshot(mut v:Value,id:String)->QueueInsertItem{v["id"]=json!(id);QueueInsertItem{track_id:id,snapshot_json:Some(v.to_string())}}
fn cue_items(path:&Path)->Items{
 let f=std::fs::File::open(path).map_err(|e|e.to_string())?;let mut b=Vec::new();f.take(cue::MAX_CUE_BYTES as u64+1).read_to_end(&mut b).map_err(|e|e.to_string())?;
 let sheet=cue::decode_and_parse_cue(&b).map_err(|e|e.to_string())?;let parent=path.parent().ok_or("CUE 没有父目录")?;let root=parent.canonicalize().map_err(|e|e.to_string())?;
 let mut groups:Vec<(String,Vec<(usize,cue::CueTrackDefinition)>)>=vec![];
 for(i,t)in sheet.tracks.iter().enumerate(){let f=t.file_ref.as_ref().or_else(||(sheet.file_refs.len()==1).then(||&sheet.file_refs[0])).ok_or("音轨缺少 FILE")?;if let Some(g)=groups.iter_mut().find(|(key,_)|key==f){g.1.push((i,t.clone()))}else{groups.push((f.clone(),vec![(i,t.clone())]))}}
 let mut out=vec![];let mut ids=std::collections::HashSet::new();
 for(f,rows)in groups{let audio=cue::resolve_cue_audio_path(parent,&f,&twilight_core::SUPPORTED_AUDIO_EXTENSIONS).map_err(|e|e.to_string())?;
 let canonical=audio.canonicalize().map_err(|e|format!("找不到 CUE 引用的音频文件 {f}：{e}"))?;if !canonical.starts_with(&root){return Err("CUE 引用的音频不在所选目录内".into())}
 let (m,size)=inspect(&audio)?;let base=CueBaseTrackMetadata{title:Some(m.title.clone()),artist:Some(m.artist.clone()),album:Some(m.album.clone()),album_artist:m.album_artist.clone(),disc_subtitle:m.disc_subtitle.clone(),date:m.release_date.clone(),genre:m.genre.clone(),replay_gain:m.replay_gain};
 let mut part=sheet.clone();part.tracks=rows.iter().map(|p|p.1.clone()).collect();part.file_refs=vec![f.clone()];
 let values=cue::resolve_cue_tracks(&part,path,&audio,m.duration_seconds,&base);if values.len()!=rows.len(){return Err("CUE 音轨与文件未能一一对应".into())}
 for((order,_),seg)in rows.into_iter().zip(values){if seg.cue_range.start_seconds<0.||seg.cue_range.start_seconds>=m.duration_seconds||seg.duration_seconds<=0.{return Err(format!("{f} 的第 {} 轨边界无效",seg.track_number))}
 if !ids.insert(seg.id.clone()){return Err("CUE 重复音轨标识".into())}
 let mut value=physical(&audio,&m,size)?;let map=value.as_object_mut().unwrap();let info=serde_json::to_value(&seg).map_err(|e|e.to_string())?;map.extend(info.as_object().unwrap().clone());for k in ["durationSeconds","sourceDurationSeconds","isrc","trackTotal"]{map.remove(k);}
 map.insert("duration".into(),json!(seg.duration_seconds));map.insert("sourceDuration".into(),json!(seg.source_duration_seconds));if let Some(g)=serde_json::to_value(seg.replay_gain).map_err(|e|e.to_string())?.as_object(){map.extend(g.clone());}
 out.push((order,snapshot(value,seg.id)));}
 }out.sort_by_key(|v|v.0);if out.is_empty(){return Err("CUE 不含任何可播放的音轨".into())}Ok(out.into_iter().map(|(_,i)|i).collect())
}
pub fn build_associated_queue_items_with_errors(entries:&[AssociatedFileEntry])->(Vec<QueueInsertItem>,Vec<String>){
 let(mut items,mut errors)=(vec![],vec![]);for e in entries{let r:Items=match e.kind{AssociatedFileKind::Audio=>inspect(&e.path).and_then(|(m,n)|Ok(vec![snapshot(physical(&e.path,&m,n)?,format!("assoc:{}",e.path.display()))])),AssociatedFileKind::Cue=>cue_items(&e.path),_=>continue};match r{Ok(v)=>items.extend(v),Err(err)=>errors.push(format!("{}：{err}",e.path.display()))}}(items,errors)
}
pub fn build_associated_queue_items(entries:&[AssociatedFileEntry])->Items{let (v,e)=build_associated_queue_items_with_errors(entries);if v.is_empty()&&!e.is_empty(){Err(e.join("；"))}else{Ok(v)}}
