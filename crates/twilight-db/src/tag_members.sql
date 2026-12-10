WITH RECURSIVE usable AS (
 SELECT from_id,to_id FROM music_exploration_relations r
 WHERE (json_type(payload,'$.usage') IS NULL OR (json_extract(payload,'$.usage.display')=1 AND json_extract(payload,'$.usage.cache')=1))
 AND (json_extract(payload,'$.usage.expiresAt') IS NULL OR json_extract(payload,'$.usage.expiresAt')>CAST(strftime('%s','now') AS INTEGER)*1000)
 AND json_extract(payload,'$.sourceProvider') IS NULL AND (kind<>'credit' OR json_extract(payload,'$.credit.direction') IS NOT 'forward')
), equivalents(anchor,entity) AS (
 SELECT entity_id,entity_id FROM music_exploration_refs
 UNION SELECT r.entity_id,l.entity_id FROM music_exploration_refs r JOIN metadata_identity_refs ir ON ir.provider=r.provider AND ir.kind=r.kind AND ir.id_type=r.id_type AND ir.value=r.value
 JOIN metadata_identity_links l ON l.target_id=ir.target_id AND l.kind=r.kind AND l.state='confirmed'
), actual AS (
 SELECT s.* FROM catalog_sources s LEFT JOIN tracks t ON s.provider='local' AND t.id=s.track_id WHERE EXISTS(SELECT 1 FROM catalog_memberships m WHERE m.source_id=s.id)
 AND (s.provider<>'local' OR (t.id IS NOT NULL AND NOT EXISTS(SELECT 1 FROM catalog_pending p WHERE p.track_id=s.track_id)))
), direct(entity,source) AS (
 SELECT recording_id,id FROM actual UNION SELECT release_id,id FROM actual WHERE release_id IS NOT NULL
 UNION SELECT a.artist_id,a.source_id FROM catalog_source_artists a JOIN actual s ON s.id=a.source_id
 UNION SELECT p.project_id,s.id FROM actual s JOIN catalog_release_projects p ON p.release_id=s.release_id
), seeds(entity,source) AS (
 SELECT * FROM direct UNION SELECT e.anchor,d.source FROM equivalents e JOIN direct d ON d.entity=e.entity
), memberships(entity,source) AS (
 SELECT * FROM seeds UNION SELECT r.from_id,m.source FROM memberships m JOIN usable r ON r.to_id=m.entity
)
SELECT e.id,e.kind,e.title,e.artist,
 CASE WHEN e.kind IN ('recording','release') THEN (SELECT count(DISTINCT s.id) FROM catalog_sources s JOIN catalog_memberships m ON m.source_id=s.id WHERE s.recording_id=e.id OR s.release_id=e.id)
 ELSE (SELECT count(DISTINCT source) FROM memberships WHERE entity=e.id) END
FROM personal_tag_assignments a JOIN catalog_entities e ON e.id=json_extract(CASE WHEN json_valid(a.target_key) THEN a.target_key END,'$[2]')
 AND a.target_key=json_array('entity',e.kind,e.id)
WHERE a.tag_id=?1 ORDER BY e.kind,e.title,e.id LIMIT ?2 OFFSET ?3
