-- Shared graph semantics from Electron libraryDatabaseAlbumBrowse.ts.
, album_page AS MATERIALIZED (
        SELECT * FROM album_releases ORDER BY current DESC,title COLLATE NOCASE,id LIMIT ? OFFSET ?)
        SELECT (SELECT count(*) FROM album_requested_projects) project_count,
          (SELECT count(*) FROM album_releases) total,
          (SELECT json_object('id',r.id,'entity_id',r.entity_id,'metadata_target',r.metadata_target,'current',r.current,'source_count',r.source_count,'playback_version_count',r.playback_version_count,'title',r.title,'artist',r.artist) FROM album_releases r WHERE current=1) current_release,
          (SELECT json_object('id',e.id,'title',e.title,'artist',e.artist,'project_target',a.project_target)
            FROM album_anchor a JOIN catalog_entities e ON e.id=a.project_id
            WHERE (SELECT count(*) FROM album_requested_projects)=1) project,
          (SELECT json_group_array(json_object('id',p.id,'entity_id',p.entity_id,'metadata_target',p.metadata_target,'current',p.current,'source_count',p.source_count,'playback_version_count',p.playback_version_count,'title',p.title,'artist',p.artist))
            FROM (SELECT * FROM album_page ORDER BY current DESC,title COLLATE NOCASE,id) p) items
