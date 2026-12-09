// The shared reader derives sourceCount by following licensed edges to real catalog
// memberships. Older native profiles persist manually created performances in the typed
// exploration table instead of catalog_entities. Project those identities and refs while
// reading; never classify an entity by its title or a display flag from metadata_json.
import { LibraryDatabaseExploration } from '../../src/main/library/libraryDatabaseExploration.ts'
const entities = `(SELECT id,kind,title,artist,identity FROM catalog_entities UNION ALL
 SELECT n.id,n.kind,n.title,coalesce(json_extract(n.metadata_json,'$.artist'),''),CASE WHEN n.kind='performance' THEN 'manual' ELSE 'source' END
 FROM music_exploration_items n WHERE n.kind IN ('artist','work','performance') AND NOT EXISTS(SELECT 1 FROM catalog_entities e WHERE e.id=n.id))`
const refs = `(SELECT provider,kind,id_type,value,entity_id FROM music_exploration_refs UNION ALL
 SELECT 'twilight','performance','manual',n.id,n.id FROM music_exploration_items n
 WHERE n.kind='performance' AND NOT EXISTS(SELECT 1 FROM catalog_entities e WHERE e.id=n.id) AND EXISTS(SELECT 1 FROM music_exploration_sets s WHERE s.owner_id=n.id AND s.origin='manual')
 AND NOT EXISTS(SELECT 1 FROM music_exploration_refs x WHERE x.entity_id=n.id AND x.provider='twilight' AND x.kind='performance' AND x.id_type='manual' AND x.value=n.id))`
// Native stores typed performance anchors alongside the graph. Keep all graph commands and
// revision checks in the source owner. Translate only the writes for which the physical
// native schema differs (the native relation table does not have ON DELETE CASCADE).
const manualWhere = `owner_id=?1 AND origin='manual' AND
 ((provider='twilight' AND set_key='manual-performance') OR
  (provider='local' AND id='set:perf:'||owner_id AND set_key='performance:'||owner_id))`
function graphStatement(sql, query) {
  const norm = query.trim().replace(/\s+/g, ' ')
  if (
    /^SELECT \* FROM music_exploration_sets WHERE owner_id=\? AND provider='twilight' AND set_key='manual-performance' AND origin='manual'$/i.test(
      norm
    )
  )
    return sql.prepare('SELECT * FROM music_exploration_sets WHERE ' + manualWhere)
  if (/^INSERT INTO catalog_entities VALUES\(\?,'performance',\?,'','manual'\)$/i.test(norm))
    return sql.prepare(`INSERT INTO music_exploration_items(id,kind,target_key,title,subtitle,score,metadata_json,updated_at)
      VALUES(?1,'performance',json_array('entity','performance',?1),?2,'',0,'{"subkind":"performance"}',0)`)
  if (norm === 'UPDATE catalog_entities SET title=? WHERE id=?')
    return sql.prepare(
      "UPDATE music_exploration_items SET title=? WHERE id=? AND kind='performance'"
    )
  if (
    norm.startsWith("INSERT INTO music_exploration_sets VALUES(?,?,'twilight','manual-performance'")
  ) {
    return {
      run: (setId, id) => {
        sql
          .prepare(
            "UPDATE music_exploration_sets SET provider='twilight',set_key='manual-performance' WHERE " +
              manualWhere +
              " AND provider='local'"
          )
          .run(id)
        // A pre-existing native performance has a derived reference only while its legacy set exists.
        sql
          .prepare(
            "INSERT OR IGNORE INTO music_exploration_refs VALUES('twilight','performance','manual',?1,?1)"
          )
          .run(id)
        return sql.prepare(query).run(setId, id)
      }
    }
  }
  if (
    norm ===
    "DELETE FROM music_exploration_sets WHERE owner_id=? AND provider='twilight' AND set_key='manual-performance' AND origin='manual'"
  ) {
    return {
      run: (id) => {
        const set = sql
          .prepare('SELECT id FROM music_exploration_sets WHERE ' + manualWhere)
          .get(id)
        if (!set) return { changes: 0 }
        sql
          .prepare(
            "INSERT OR IGNORE INTO music_exploration_refs VALUES('twilight','performance','manual',?1,?1)"
          )
          .run(id)
        sql.prepare('DELETE FROM music_exploration_relations WHERE set_id=?').run(set.id)
        sql
          .prepare(
            "UPDATE music_exploration_items SET subtitle='',score=0,metadata_json=json_set(json_remove(metadata_json,'$.workId'),'$.recordingIds',json('[]'),'$.inLibrary',json('false')),updated_at=? WHERE id=? AND kind='performance'"
          )
          .run(Date.now(), id)
        return sql.prepare('DELETE FROM music_exploration_sets WHERE id=?').run(set.id)
      }
    }
  }
  return sql.prepare(
    /^(SELECT|WITH)\b/i.test(norm)
      ? query
          .replace(/\bcatalog_entities\b/g, entities)
          .replace(/\bmusic_exploration_refs\b/g, refs)
      : query
  )
}
export function explorationReads(owner) {
  const reader = new LibraryDatabaseExploration({
    ...owner,
    sql: {
      ...owner.sql,
      prepare(query) {
        return graphStatement(owner.sql, query)
      }
    }
  })
  return {
    explorationDetailRead: (op, q, contexts) => {
      const ctx = { platformContexts: contexts }
      switch (op) {
        case 'detail':
          return reader.detail(q, ctx)
        case 'lookup':
          return reader.lookupReference(q, ctx)
        case 'relations':
          return reader.relations(q, ctx)
        case 'participation':
          return reader.participation(q, ctx)
        case 'query':
          return reader.query(q, ctx)
        default:
          throw Error('未知人物资料读取')
      }
    },
    explorationPerformance: (op, q) => {
      if (op === 'delete') return reader.performanceDelete(q)
      if (op !== 'save') throw Error('未知演绎操作')
      const result = reader.performanceSave(q),
        id = result.entity.id,
        n = q.recordingIds.length
      owner.sql
        .prepare(
          `UPDATE music_exploration_items SET subtitle=?1,score=?2,
        metadata_json=json_set(metadata_json,'$.subkind','performance','$.workId',?3,'$.recordingIds',json(?4),'$.inLibrary',json(?5)),updated_at=?6 WHERE id=?7 AND kind='performance'`
        )
        .run(
          n + ' 个录音',
          n,
          q.workId,
          JSON.stringify(q.recordingIds),
          result.entity.inLibrary ? 'true' : 'false',
          Date.now(),
          id
        )
      return result
    },
    explorationPeople: (q, contexts) => reader.query(q, { platformContexts: contexts }),
    explorationCard: (id, token, contexts, scope, offset, role) => {
      const ctx = { platformContexts: contexts },
        detail = reader.detail({ entityId: id, ...(token ? { token } : {}) }, ctx)
      const q = {
        entityId: id,
        scope,
        offset,
        limit: 12,
        token: detail.token,
        ...(role ? { roles: [role] } : {})
      }
      const relations = !detail.entity
        ? null
        : detail.entity.kind === 'artist'
          ? reader.participation(q, ctx)
          : reader.relations({ ...q, direction: 'both' }, ctx)
      return { detail, relations }
    }
  }
}
