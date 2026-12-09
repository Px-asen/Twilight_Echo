'use strict'
// Keep SongList's scoped specificity while the existing GPUI builders provide
// default geometry and paint. Only authored winners become native CSS patches.
const fs = require('node:fs'), path = require('node:path')
const { createRequire } = require('node:module')
const [source, output] = process.argv.slice(2, 4).map(value => path.resolve(value))
const req = createRequire(path.join(source, 'package.json'))
const { parse, compileStyle } = req('@vue/compiler-sfc')
const postcss = req('postcss')
const filename = path.join(source, 'src/renderer/src/components/SongList.vue')
const { descriptor, errors } = parse(fs.readFileSync(filename, 'utf8'), {filename})
if (errors.length) throw Error(errors.join('\n'))
const styles = descriptor.styles.map(style => {
  const cssFile = style.src ? path.resolve(path.dirname(filename), style.src) : filename
  const css = style.src ? fs.readFileSync(cssFile, 'utf8') : style.content
  const result = compileStyle({source:css,filename:cssFile,id:'data-v-te-song-list',scoped:style.scoped})
  if (result.errors.length) throw Error(result.errors.join('\n'))
  return result.code
})
for(const [component,id] of [
  ['song-list/AlbumArtwork.vue','data-v-te-album-artwork'],
  ['song-list/AlbumCard.vue','data-v-te-album-card'],
  ['song-list/AlbumDetailHeader.vue','data-v-te-album-header'],
  ['song-list/ArtistDetailPage.vue','data-v-te-artist-detail'],
  ['song-list/ArtistIdentityPage.vue','data-v-te-artist-identity'],
  ['song-list/ArtistMetadataManager.vue','data-v-te-artist-manager'],
  ['music-metadata/ArtistImageCredit.vue','data-v-te-artist-image-credit'],
  ['music-metadata/MetadataAttribution.vue','data-v-te-metadata-attribution'],
  ['music-metadata/IdentityReviewPanel.vue','data-v-te-identity-review'],
  ['music-metadata/IdentityReferences.vue','data-v-te-identity-references'],
  ['music-metadata/IdentityHistoryPanel.vue','data-v-te-identity-history'],
  ['music-metadata/IntroductionEditor.vue','data-v-te-introduction-editor'],
  ['music-metadata/PersonalMetadataEditor.vue','data-v-te-personal-metadata'],
  ['music-preferences/PersonalPreferencesPanel.vue','data-v-te-personal-preferences'],
  ['music-preferences/IdentityPreferenceImpact.vue','data-v-te-identity-preference-impact'],
  ['music-ratings/IdentityRatingImpact.vue','data-v-te-identity-rating-impact'],
  ['music-metadata/EntityMetadataPanel.vue','data-v-te-entity-metadata'],
  ['navigation/ApplicationPlaylistsPage.vue','data-v-te-application-playlists'],
  ['navigation/PlaylistLibraryPage.vue','data-v-te-playlist-library'],
  ['song-list/PlaylistLifecycleToolbar.vue','data-v-te-playlist-lifecycle'],
  ['music-exploration/MusicExplorationSearch.vue','data-v-te-exploration-search'],
  ['music-exploration/MusicExplorationPanel.vue','data-v-te-music-exploration'],
  ['music-genres/GenreBrowsePanel.vue','data-v-te-genre-browse'],
  ['music-genres/GenreWorkspacePanel.vue','data-v-te-genre-workspace'],
]) {
  const componentFile=path.join(path.dirname(filename),component)
  const parsed=parse(fs.readFileSync(componentFile,'utf8'),{filename:componentFile})
  if(parsed.errors.length)throw Error(parsed.errors.join('\n'))
  for(const style of parsed.descriptor.styles) {
    const styleFile=style.src ? path.resolve(path.dirname(componentFile),style.src) : componentFile
    const result=compileStyle({source:style.src ? fs.readFileSync(styleFile,'utf8') : style.content,filename:styleFile,id,scoped:style.scoped})
    if(result.errors.length)throw Error(result.errors.join('\n'))
    // AlbumCard is imported before SongList's own stylesheet in the production
    // renderer. Their equally specific root focus rules depend on that order.
    if (component === 'song-list/AlbumCard.vue') styles.unshift(result.code)
    else styles.push(result.code)
  }
}
const libraryClass = /\.(?:song-list(?:-header|-title)?|table-view|track-table(?:-wrapper)?|track-row|track-playing|track-selected|col-index|col-cover(?:-header)?|col-info|col-album|col-duration|track-title(?:-row)?|track-artist|metadata-link|duration-(?:time|quality)|selection-(?:toolbar|count|actions|btn)|empty-(?:state|text|hint)|search-(?:box|input)|btn-(?:play-all|shuffle-all))(?![\w-])/
function globalRules(filename) {
  const parsed = postcss.parse(fs.readFileSync(filename,'utf8'), {from:filename})
  for (const node of [...parsed.nodes]) {
    if (node.type==='atrule'&&node.name==='import') {
      const relative=node.params.match(/^['"]([^'"]+\.css)['"]/)?.[1]
      if(relative)node.replaceWith(postcss.parse(globalRules(path.resolve(path.dirname(filename),relative))).nodes)
      else node.remove()
    }
  }
  parsed.walkComments(comment=>comment.remove())
  parsed.walkRules(rule=>{
    const matching=rule.selectors.flatMap(selector=>{
      if(libraryClass.test(selector))return [selector]
      // A missing cover is translucent: preserve the original dark surface
      // beneath it. Restrict the original global winners to these grid cards
      // without increasing specificity above Workshop rules.
      const card=selector.match(/^html\[data-theme='dark'\] \.(artist-card|playlist-card)(?::where\((?:\.folder-card)?\[data-v-te-song-list\]\))?(:hover|:focus-visible)?$/)
      if(!card)return []
      const scope=card[1]==='artist-card'?'[data-v-te-song-list]':'.folder-card[data-v-te-song-list]'
      return [`html[data-theme='dark'] .${card[1]}:where(${scope})${card[2]||''}`]
    })
    if(matching.length)rule.selector=matching.join(',\n')
    else rule.remove()
  })
  parsed.walkAtRules(rule=>{if(!rule.nodes?.length)rule.remove()})
  return parsed.toString()
}
const globals=globalRules(path.join(source,'src/renderer/src/assets/main.css'))
fs.writeFileSync(output, '/* Generated original global library rules and SongList.vue scoped styles by scripts/generate-native-library-cascade.cjs. */\n' + globals + '\n' + styles.join('\n'))
console.log(output)
if(process.argv[4]) {
  const fixture=JSON.parse(fs.readFileSync(path.resolve(process.argv[4]),'utf8'))
  const describe=e=>e&&({tag:e.tag.toLowerCase(),classes:e.classes,background:e.background,color:e.color,font:e.font,radius:e.radius,hover:e.hover,selected:e.selected,current:e.current,rect:e.rect,padding:e.padding})
  const records=fixture.records.map(record=>({
    name:record.name,key:record.projectKey,viewport:record.computed.viewport,
    list:describe(record.computed.list),wrapper:describe(record.computed.wrapper),
    header:describe(record.computed.header),selection:describe(record.computed.selection),
    rows:[...new Map(record.computed.rows.map(row=>[row.row.classes+'|'+row.row.hover,
      Object.fromEntries(['row','title','artist','album','duration'].map(key=>[key,describe(row[key])]))])).values()]
  }))
  fs.writeFileSync(path.join(path.dirname(output),'library_reference.json'),JSON.stringify({source:'Original SongList.vue and global CSS; actual Electron computed styles, batch89 source-r4',projects:fixture.projects,records},null,2))
}
