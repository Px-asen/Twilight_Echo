-- Shared graph semantics from Electron libraryDatabaseAlbumBrowse.ts.
, album_selected_release AS MATERIALIZED (
          SELECT * FROM album_releases WHERE id=?),
        album_selected_sources AS MATERIALIZED (
          SELECT s.* FROM album_project_sources s JOIN album_selected_release r ON r.id=s.release_group),
        album_source_page AS MATERIALIZED (
          SELECT s.*,coalesce(CAST(json_extract(c.payload,'$.discNumber') AS INTEGER),0) disc_position,
            coalesce(CAST(json_extract(c.payload,'$.trackNumber') AS INTEGER),0) track_position
          FROM album_selected_sources s JOIN catalog_sources c ON c.id=s.id
          ORDER BY s.preferred_release DESC,disc_position,track_position,s.id LIMIT ? OFFSET ?),
        album_source_details AS (
          SELECT s.*,json_extract(c.payload,'$.title') title,json_extract(c.payload,'$.artist') artist,
          json_extract(c.payload,'$.album') album,v.id version_id,v.entity_id version_entity,v.label version_label,
          v.family_id,v.preferred_version,vl.target_id version_target,vpl.target_id version_project_target
        FROM album_source_page s JOIN catalog_sources c ON c.id=s.id LEFT JOIN catalog_versions v
          ON v.scope='albums' AND v.entity_id=s.release
        LEFT JOIN metadata_identity_links vl ON vl.entity_id=v.entity_id
          AND vl.kind='release' AND vl.state='confirmed' AND vl.target_id IS NOT NULL
        LEFT JOIN metadata_identity_links vpl ON vpl.entity_id=s.playback_project_id
          AND vpl.kind='album_project' AND vpl.state='confirmed' AND vpl.target_id IS NOT NULL
        ) SELECT (SELECT json_object('id',r.id,'entity_id',r.entity_id,'metadata_target',r.metadata_target,'current',r.current,'source_count',r.source_count,'playback_version_count',r.playback_version_count,'title',r.title,'artist',r.artist) FROM album_selected_release r) release,
          (SELECT count(DISTINCT provider) FROM album_selected_sources) provider_count,
          (SELECT json_group_array(provider) FROM (
            SELECT DISTINCT provider FROM album_selected_sources ORDER BY provider LIMIT 128)) providers,
          (SELECT json_group_array(json_object('id',d.id,'provider',d.provider,'recording',d.recording,'availability',d.availability,'preferred_release',d.preferred_release,'release_target',d.release_target,'project_target',d.project_target,'title',d.title,'artist',d.artist,'album',d.album,'version_id',d.version_id,'version_entity',d.version_entity,'version_label',d.version_label,'family_id',d.family_id,'preferred_version',d.preferred_version,'version_target',d.version_target,'version_project_target',d.version_project_target)) FROM (
            SELECT * FROM album_source_details ORDER BY preferred_release DESC,disc_position,track_position,id) d) items
