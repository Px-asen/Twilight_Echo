-- Read-only compatibility relations. All persistent personal state is still owned by main.
CREATE TEMP VIEW metadata_entities AS SELECT * FROM main.identity_targets;
CREATE TEMP VIEW personal_focus_state AS SELECT 'default' profile_id,revision FROM main.browse_revisions WHERE scope='focus';
CREATE TEMP VIEW personal_focus_queries AS SELECT 'default' profile_id,id,name,normalized_name,ast_json query,name_revision,query_revision,updated_at FROM main.personal_focus_presets
 WHERE json_extract(ast_json,'$.version')=1 AND json_extract(ast_json,'$.entity') IN ('recording','release');
CREATE TEMP VIEW personal_ratings_state AS SELECT 'default' profile_id,revision FROM main.browse_revisions WHERE scope='ratings';
CREATE TEMP VIEW personal_preferences_state AS SELECT 'default' profile_id,revision FROM main.browse_revisions WHERE scope='preferences';
CREATE TEMP VIEW personal_tags_state AS SELECT 'default' profile_id,
 coalesce((SELECT revision FROM main.browse_revisions WHERE scope='tags'),0) revision,
 coalesce((SELECT revision FROM main.browse_revisions WHERE scope='tagLinks'),0) link_revision;
CREATE TEMP VIEW personal_rating_values AS SELECT 'default' profile_id,target_key,json_extract(target_key,'$[1]') kind,steps,revision,updated_at FROM main.personal_rating_values;
CREATE TEMP VIEW personal_preference_values AS SELECT 'default' profile_id,target_key,json_extract(target_key,'$[1]') kind,state,revision,updated_at FROM main.personal_preference_values;
CREATE TEMP VIEW personal_tags AS SELECT 'default' profile_id,id,display_name name,normalized_name,name_revision,members_revision,updated_at FROM main.personal_tags;
CREATE TEMP VIEW personal_tag_members AS SELECT 'default' profile_id,tag_id,json_extract(target_key,'$[2]') entity_id FROM main.personal_tag_assignments WHERE json_extract(target_key,'$[0]')='entity';
CREATE TEMP VIEW meta AS SELECT 'history_revision' key,CAST(revision AS TEXT) value FROM main.browse_revisions WHERE scope='albumHistory';
CREATE TEMP VIEW library_history AS
 SELECT json_array('focus-source-v1',s.provider,CASE WHEN s.provider<>'local' AND substr(s.track_id,1,length(s.provider)+1)=s.provider||':' THEN substr(s.track_id,length(s.provider)+2) ELSE s.track_id END) id,
 max(h.played_at) last_played FROM main.album_native_last_played h JOIN main.catalog_sources s ON s.provider='local' AND s.track_id=h.track_id GROUP BY s.id
 UNION ALL SELECT json_array('focus-source-v1',coalesce(json_extract(h.track_snapshot_json,'$.source'),'local'),
 CASE WHEN coalesce(json_extract(h.track_snapshot_json,'$.source'),'local')<>'local' AND substr(json_extract(h.track_snapshot_json,'$.id'),1,length(json_extract(h.track_snapshot_json,'$.source'))+1)=json_extract(h.track_snapshot_json,'$.source')||':' THEN substr(json_extract(h.track_snapshot_json,'$.id'),length(json_extract(h.track_snapshot_json,'$.source'))+2) ELSE json_extract(h.track_snapshot_json,'$.id') END),h.last_played_at
 FROM main.listening_track_stats h WHERE h.last_played_at>0 AND json_valid(h.track_snapshot_json) AND json_extract(h.track_snapshot_json,'$.id') IS NOT NULL;
