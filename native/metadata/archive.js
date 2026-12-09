// Bounded read of the same persistent task archive as Electron, independent of provider startup.
import {
  metadataTasks,
  metadataTaskDemands
} from '../../src/main/library/libraryDatabaseMetadataTasks.ts'
import {
  canRestartMetadataTask,
  metadataTaskStateLabel,
  metadataTaskReasonLabel,
  metadataTaskTypeLabel
} from '../../src/renderer/src/components/music-metadata/metadataTasksView.ts'
import { canRequeryMetadataTask } from '../../src/renderer/src/components/music-metadata/metadataRequeryView.ts'
import { identityKindLabel } from '../../src/renderer/src/components/music-metadata/identityReviewView.ts'
function pageAt(read, offset) {
  const page = read(offset)
  return offset > 0 && offset >= page.total ? read(0) : page
}
export function taskArchive(sql, repo, q) {
  const page = pageAt(
    (offset) =>
      metadataTasks(sql, {
        filter: q.filter,
        ...(q.batch ? { batchId: q.batch } : {}),
        offset,
        limit: 10
      }),
    q.offset ?? 0
  )
  const items = page.items.map((t) => ({
    ...t,
    restart: canRestartMetadataTask(t),
    requery: canRequeryMetadataTask(t),
    kindLabel: t.kind ? identityKindLabel(t.kind) : '',
    typeLabel: metadataTaskTypeLabel[t.type],
    stateLabel:
      t.outcome === 'not_found'
        ? '暂无资料'
        : t.state === 'failed'
          ? '查询未成功'
          : metadataTaskStateLabel[t.state],
    outcomeLabel:
      { matched: '已取得结果', not_found: '未找到', partial: '部分结果' }[t.outcome] ?? '',
    reasonLabel: t.reason ? metadataTaskReasonLabel(t.reason) : ''
  }))
  const task = items.find((t) => t.id === q.demands)
  const demands = task
    ? pageAt(
        (offset) => metadataTaskDemands(sql, { jobId: task.id, offset, limit: 6 }),
        q.demandOffset ?? 0
      )
    : null
  const look = items.find((t) => t.id === q.sources && t.requery)
  const sources = look
    ? pageAt(
        (offset) => repo.taskSources({ jobId: look.id, offset, limit: 6 }),
        q.sourceOffset ?? 0
      )
    : null
  return { ...page, items, demands, sources }
}
