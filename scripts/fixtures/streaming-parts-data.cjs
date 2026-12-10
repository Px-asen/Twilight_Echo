'use strict'
// A single 22-part recording exercises the original 20-part page boundary.
// Identities and queue positions remain distinct even when the title is shared.
module.exports = track => {
  const index = Number(track.sourceTrackId.split('-').at(-1)) + 1
  return {
    ...track,
    id: `bili:BV1TEPart000:${1000 + index}`,
    source: 'bili',
    sourceTrackId: `BV1TEPart000:${1000 + index}`,
    title: `海岸现场 · 分P ${String(index).padStart(2, '0')}`,
    mediaPart: { groupId: 'bili:BV1TEPart000', groupTitle: '海岸现场 · 完整演出', count: 22, index, title: `第 ${index} 乐章 · 海风与潮汐` }
  }
}
