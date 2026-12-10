WITH ranked AS(SELECT p.rowid playlist_order,p.id,i.track_id,i.snapshot_json,i.external_entry_json,i.position,
      row_number() OVER(PARTITION BY p.id,i.track_id ORDER BY i.position) occurrence FROM playlists p JOIN playlist_items i ON i.playlist_id=p.id),
      entries AS(SELECT p.rowid playlist_order,0 phase,s.position,s.track_id,COALESCE(s.retained_json,r.snapshot_json) payload FROM version_playlist_sources s JOIN playlists p ON p.id=s.playlist_id LEFT JOIN ranked r ON r.id=p.id AND r.track_id=s.track_id AND r.occurrence=1
      UNION ALL SELECT r.playlist_order,1,r.position,r.track_id,r.snapshot_json FROM ranked r WHERE r.external_entry_json IS NULL AND NOT EXISTS(SELECT 1 FROM version_playlist_sources s WHERE s.playlist_id=r.id AND s.track_id=r.track_id)
      UNION ALL SELECT playlist_order,2,position*2,track_id,json_extract(external_entry_json,'$.manualBinding') FROM ranked
      UNION ALL SELECT playlist_order,2,position*2+1,track_id,json_extract(external_entry_json,'$.resolution.track') FROM ranked)
      SELECT payload FROM entries WHERE payload IS NOT NULL ORDER BY playlist_order,phase,position;
