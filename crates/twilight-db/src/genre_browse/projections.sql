-- All objects live only on the classification reader. Indexed main tables and their original
-- data remain authoritative; the Electron relational owner consumes these column-compatible views.
CREATE TEMP VIEW catalog_bindings AS SELECT * FROM main.catalog_native_bindings;
CREATE TEMP VIEW catalog_entity_sources AS SELECT * FROM main.catalog_native_entity_sources;
CREATE TEMP VIEW catalog_state AS SELECT key,value FROM main.catalog_state WHERE key<>'revision'
 UNION ALL SELECT 'revision',CAST(revision AS TEXT) FROM main.browse_revisions WHERE scope='catalog';
CREATE TEMP VIEW music_genre_state AS SELECT 'revision' AS key,CAST(revision AS TEXT) AS value FROM main.browse_revisions WHERE scope='genres'
 UNION ALL SELECT 'dictionary_version',CAST(max(1,coalesce(max(dictionary_version),1)) AS TEXT) FROM main.music_genres;
CREATE TEMP VIEW music_genres AS SELECT g.id,g.name,g.name_en,(SELECT min(parent_genre_id) FROM main.music_genre_edges WHERE child_genre_id=g.id) parent_id,g.dictionary_version,g.user_modified FROM main.music_genres g;
CREATE TEMP VIEW music_genre_aliases AS SELECT provider,normalized,raw_value AS value,genre_id,ignored,normalization_version,user_modified FROM main.music_genre_scoped_aliases
 UNION ALL SELECT '*',a.alias,a.alias,a.genre_id,0,1,0 FROM main.music_genre_aliases a WHERE NOT EXISTS(SELECT 1 FROM main.music_genre_scoped_aliases s WHERE a.alias=s.normalized AND a.genre_id=s.genre_id);
CREATE TEMP VIEW music_genre_alias_bridges AS SELECT b.value->>'$.provider' provider,b.value->>'$.normalized' normalized,b.value->>'$.genre_id' genre_id,b.value->>'$.ignored' ignored FROM main.app_kv_domains d,json_each(d.payload_json,'$.music_genre_alias_bridges') b WHERE d.domain='backup:music-transport';
CREATE TEMP VIEW music_genre_import_overrides AS SELECT v.value->>'$.target_kind' target_kind,v.value->>'$.target_id' target_id,v.value->>'$.import_key' import_key,v.value->>'$.genre_ids' genre_ids FROM main.app_kv_domains d,json_each(d.payload_json,'$.music_genre_import_overrides') v WHERE d.domain='backup:music-transport';
CREATE TEMP VIEW music_genre_overrides AS SELECT o.target_kind,coalesce(s.id,o.target_id) target_id,o.genre_ids_json genre_ids FROM main.music_genre_overrides o
 LEFT JOIN main.tracks t ON o.target_kind='source' AND t.id=o.target_id
 LEFT JOIN main.catalog_sources s ON s.provider=t.source AND s.track_id=t.id;
CREATE TEMP VIEW music_genre_evidence AS
 SELECT e.target_kind,coalesce(s.id,e.target_id) target_id,e.evidence_key,e.provider,e.origin,e.provenance,e.raw_json raw,te_genre_values(e.values_json,0) values_json FROM main.music_genre_evidence e
 LEFT JOIN main.tracks t ON e.target_kind='source' AND t.id=e.target_id
 LEFT JOIN main.catalog_sources s ON s.provider=t.source AND s.track_id=t.id
 UNION ALL SELECT 'source',s.id,'catalog:genre',s.provider,'source','catalog_sources.payload.genre',
  CASE WHEN s.provider='local' THEN json_object('format','text','value',coalesce(t.genre,json_extract(s.payload,'$.genre'),''),'separators',te_genre_separators()) ELSE json_object('format','text','value',coalesce(json_extract(s.payload,'$.genre'),'')) END,
  CASE WHEN s.provider='local' THEN te_genre_values(coalesce(t.genre,json_extract(s.payload,'$.genre'),''),1) ELSE te_genre_values(json_array(coalesce(json_extract(s.payload,'$.genre'),'')),0) END
 FROM main.catalog_sources s LEFT JOIN main.tracks t ON s.provider='local' AND t.id=s.track_id
 WHERE EXISTS(SELECT 1 FROM main.catalog_memberships m WHERE m.source_id=s.id)
 AND length(trim(coalesce(t.genre,json_extract(s.payload,'$.genre'),'')))>0
 AND NOT EXISTS(SELECT 1 FROM main.music_genre_evidence e WHERE e.target_kind='source' AND e.target_id IN (s.id,t.id) AND e.provider=s.provider AND e.origin='source' AND e.evidence_key IN ('catalog:genre','live:track-genre'));
