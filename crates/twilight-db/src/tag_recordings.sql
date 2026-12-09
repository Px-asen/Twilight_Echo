WITH candidates AS (
 SELECT DISTINCT s.id,s.recording,s.provider,s.track_id,s.preferred_recording,
 CASE WHEN added.value<>'' AND added.value NOT GLOB '*[^0-9]*' AND CAST(added.value AS INTEGER) BETWEEN 0 AND 9007199254740991
 THEN CAST(added.value AS INTEGER) END member_added,
 CASE WHEN l.state='confirmed' AND me.kind='recording' THEN json_array('identity',l.target_id) ELSE json_array('entity',s.recording) END dedup_key
 FROM personal_tag_assignments a JOIN catalog_native_bindings s ON
 (a.target_key=json_array('entity','recording',s.recording) OR a.target_key=json_array('entity','release',s.release))
 LEFT JOIN catalog_state added ON added.key='membership_added:'||s.id
 LEFT JOIN metadata_identity_links l ON l.entity_id=s.recording AND l.kind='recording'
 LEFT JOIN identity_targets me ON me.id=l.target_id
 WHERE a.tag_id=?1 AND EXISTS(SELECT 1 FROM catalog_memberships m WHERE m.source_id=s.id)
 AND (s.provider<>'local' OR (EXISTS(SELECT 1 FROM tracks t WHERE t.id=s.track_id) AND NOT EXISTS(SELECT 1 FROM catalog_pending p WHERE p.track_id=s.track_id)))),
 ranked AS(SELECT *,row_number() OVER(PARTITION BY dedup_key ORDER BY preferred_recording DESC,member_added IS NULL,member_added,id) choice,
 count(*) OVER(PARTITION BY dedup_key) source_count FROM candidates),
 selected AS(SELECT r.*,e.title,e.artist FROM ranked r JOIN catalog_entities e ON e.id=r.recording WHERE choice=1)
