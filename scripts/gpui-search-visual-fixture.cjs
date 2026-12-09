'use strict'
// Create a small, frozen source library using the original application's database writer.
const fs = require('node:fs')
const path = require('node:path')
const { pathToFileURL } = require('node:url')
const { PNG } = require('pngjs')

function cover(index) {
  const palette = [
    [
      [107, 58, 84],
      [241, 161, 137]
    ],
    [
      [43, 68, 89],
      [205, 216, 173]
    ],
    [
      [53, 84, 76],
      [227, 185, 98]
    ]
  ][index]
  const png = new PNG({ width: 64, height: 64 })
  for (let y = 0; y < 64; y++)
    for (let x = 0; x < 64; x++) {
      const foreground =
        index === 0
          ? Math.hypot(x - 38, y - 30) < 20
          : index === 1
            ? x + y > 62 && x + y < 94
            : Math.abs(x - 32) + Math.abs(y - 32) < 22
      png.data.set([...palette[foreground ? 1 : 0], 255], (y * 64 + x) * 4)
    }
  return PNG.sync.write(png)
}
async function main() {
  const [reference, output] = process.argv.slice(2)
  const { LibraryDatabase } = await import(
    pathToFileURL(path.join(reference, 'src/main/library/libraryDatabase.ts')).href
  )
  const legacy = path.join(output, 'fixture-legacy'),
    music = path.join(output, 'fixture-music')
  fs.mkdirSync(legacy)
  fs.mkdirSync(music)
  const noFirstSleeve=process.env.TWILIGHT_GPUI_PARITY_SCENES==='playing-stage' && process.env.TWILIGHT_GPUI_STAGE_NO_ART==='1'
  const albums = ['Night Garden', 'Night Harbor', 'Night Signal']
  const artists = ['Echo Quartet', 'Harbor Choir', 'The Lanterns']
  const titles = [
    'Night Bloom',
    'Night Rain',
    'Night Crossing',
    'Night Ferry',
    'Night Radio',
    'Night Letter'
  ]
  for (const profile of [legacy, path.join(output, 'electron-profile')]) {
    const cache = path.join(profile, 'music-cache', 'cover-cache')
    fs.mkdirSync(cache, { recursive: true })
    for (let i = 0; i < albums.length; i++)
      fs.writeFileSync(path.join(cache, 'night-' + i + '.png'), cover(i))
  }
  const batch = process.env.TWILIGHT_GPUI_PARITY_SCENES === 'album-actions'
  const hifi = ['hifi-tools','hifi-signal','hifi-output','hifi-dsp','manual-members','artist-profile','external-import'].includes(process.env.TWILIGHT_GPUI_PARITY_SCENES)
  const introGroups=process.env.TWILIGHT_GPUI_VERIFY_INTRO_GROUPS==='1'
  const miniTrack = ['mini-track','player-bar-runtime','playing-stage'].includes(process.env.TWILIGHT_GPUI_PARITY_SCENES)
  const physical = miniTrack || hifi || !introGroups && process.env.TWILIGHT_GPUI_IDENTITY_REFERENCE_ONLY!=='1' && process.env.TWILIGHT_GPUI_VERIFY_IDENTITY!=='1' && batch && (process.env.TWILIGHT_GPUI_RELEASE_BROWSE_REFERENCE_ONLY === '1' || process.env.TWILIGHT_GPUI_VERIFY_RELEASE_BROWSE === '1' || process.env.TWILIGHT_GPUI_VERIFY_VERSIONS === '1' || process.env.TWILIGHT_GPUI_VERSIONS_REFERENCE_ONLY === '1' || process.env.TWILIGHT_GPUI_VERIFY_RELEASE_PREFERENCE === '1' || process.env.TWILIGHT_GPUI_VERIFY_RELEASE_TAGS === '1')
  const tracks = (
    batch ? Array.from({ length: 405 }, (_, i) => 'Take ' + String(i).padStart(3, '0')) : titles
  ).map((title, i) => {
    const a = batch ? (i < 401 ? 0 : i < 403 ? 1 : 2) : Math.trunc(i / 2),
      album = batch && a === 2 ? albums[0] : albums[a],
      dir = path.join(music, introGroups && a===0 ? ('Pressing '+(i>=1 && i<=7 ? i : 0)) : batch && a === 0 ? (i % 2 ? 'disc A' : 'disc B') : albums[a])
    fs.mkdirSync(dir, { recursive: true })
    const fileName = title + '.wav',
      filePath = path.join(dir, fileName)
    const duration = batch ? 2 : miniTrack ? 40 : hifi ? 12 : 91 + i * 13,
      rate = 8000,
      length = duration * rate
    const wav = Buffer.alloc(44 + length, 128)
    wav.write('RIFF', 0)
    wav.writeUInt32LE(36 + length, 4)
    wav.write('WAVEfmt ', 8)
    wav.writeUInt32LE(16, 16)
    wav.writeUInt16LE(1, 20)
    wav.writeUInt16LE(1, 22)
    wav.writeUInt32LE(rate, 24)
    wav.writeUInt32LE(rate, 28)
    wav.writeUInt16LE(1, 32)
    wav.writeUInt16LE(8, 34)
    wav.write('data', 36)
    wav.writeUInt32LE(length, 40)
    let size = wav.length
    if (physical) {
      // A configured, playable library is subject to the reference's normal
      // startup scan. Encode its real tags and PCM properties, not metadata
      // which would disappear as soon as the application inspects the files.
      require('./gpui-scan-catalog-reference.cjs').taggedAudio(filePath,
        { INAM: title, IART: artists[a], IPRD: album, ITRK: String(i + 1) },
        i < 31 ? 96000 : 44100, i < 31 ? 24 : 16, duration)
      if(process.env.TWILIGHT_GPUI_PARITY_SCENES==='playing-stage' && i===1){
        const stem=path.join(dir,title);const lyrics=['纸窗的影子','雨落在旧港','从这一行再听','向晚的花园','明天的回声','灯火未熄'];const times=['00:00.00','00:04.00','00:09.00','00:14.00','00:22.00','00:31.00']
        const write=(suffix,words)=>fs.writeFileSync(stem+suffix+'.lrc',words.map((t,n)=>'['+times[n]+']'+t).join('\n'))
        write('',lyrics);write('_trans',['Paper windows','Rain on the old harbour','Listen from here','A garden at dusk','Tomorrow echoes','Lights still burn'])
        write('_roma',['zhi chuang','yu luo','zhe yi hang','xiang wan','ming tian','deng huo'])
      }
      size = fs.statSync(filePath).size
      if (!(noFirstSleeve&&a===0) && !fs.existsSync(path.join(dir, 'cover.png'))) fs.writeFileSync(path.join(dir, 'cover.png'), cover(a))
    } else {
      fs.writeFileSync(filePath, wav)
    }
    return {
      id: (process.env.TWILIGHT_GPUI_VERIFY_MV==='1'?'bili:':'visual-search:') + i,
      title,
      artist: artists[a],
      albumArtist: artists[a],
      album,
      ...(batch
        ? {
            ...(introGroups && a===0? {}:{albumId:'action-album-'+a}),
            sampleRate: i < 31 ? 96000 : 44100,
            bitDepth: i < 31 ? 24 : 16
          }
        : {}),
      trackNumber: batch ? i + 1 : (i % 2) + 1,
      fileName,
      filePath,
      format: physical ? 'WAVE' : 'wav',
      duration,
      size,
      cover: noFirstSleeve&&a===0 ? null : 'cover://night-' + a + '.png',
      source: process.env.TWILIGHT_GPUI_VERIFY_MV==='1'?'bili':'local',
      lyrics: null
    }
  })
  const db = new LibraryDatabase(path.join(legacy, 'music-library.sqlite'))
  try {
    const folders = physical ? [music] : []
    db.replaceDocument({ version: 2, revision: 1, tracks, folders, exclusions: [] })
    // Consent is triggered by published recordings, not raw imported paths.
    // Keep the separate pending-import fixture untouched for its recovery test.
    if (process.env.TWILIGHT_GPUI_METADATA_SETUP_PROBE && !process.env.TWILIGHT_GPUI_SETUP_PENDING_SOURCE) {
      while (db.catalogStatus().localPending) db.catalogAdvance(200)
    }
    if (batch && (process.env.TWILIGHT_GPUI_RELEASE_BROWSE_REFERENCE_ONLY === '1' || process.env.TWILIGHT_GPUI_VERIFY_RELEASE_BROWSE === '1' || process.env.TWILIGHT_GPUI_VERIFY_VERSIONS === '1' || process.env.TWILIGHT_GPUI_VERIFY_RELEASE_TAGS === '1' || process.env.TWILIGHT_GPUI_VERIFY_ALBUM_RATING === '1' ||
        process.env.TWILIGHT_GPUI_VERIFY_RELEASE_PREFERENCE === '1')) {
      // Source catalog IDs are allocated on first indexing. Freeze them *before*
      // copying, so both clients really are rating the same concrete release.
      while (db.catalogStatus().localPending) db.catalogAdvance(200)
      const assert = require('node:assert/strict')
      const targets = [0, 403].map((index) => {
        const context = { type: 'track', provider: 'local', id: tracks[index].id }
        const { items } = db.catalogQuery({ kind: 'release', context })
        assert.equal(items.length, 1, 'one physical release for this source')
        const { id, title, artist } = items[0]
        assert.equal(title, albums[0])
        assert.equal(artist, tracks[index].artist)
        assert.deepEqual(db.ratingsTargets({ entityId: id }).items.map((t) => t.id), [id])
        const { token, value } = db.ratingsDetail(id)
        assert.equal(value, null)
        return { id, title, artist, targetKey: token.targetKey }
      })
      assert.notEqual(targets[0].id, targets[1].id, 'homonymous releases must stay distinct')
      fs.writeFileSync(path.join(output, 'rating-targets.json'), JSON.stringify(targets, null, 2))
      if(process.env.TWILIGHT_GPUI_IDENTITY_REFERENCE_ONLY==='1'||process.env.TWILIGHT_GPUI_VERIFY_IDENTITY==='1'){
        const {LibraryDatabaseIdentification}=await import(pathToFileURL(path.join(reference,'src/main/library/libraryDatabaseIdentification.ts')).href)
        const identity=new LibraryDatabaseIdentification({sql:db.sql,transaction(action){db.sql.exec('BEGIN IMMEDIATE');try{const r=action();db.sql.exec('COMMIT');return r}catch(e){db.sql.exec('ROLLBACK');throw e}}})
        const id=targets[0].id
        db.metadataOverride({entityId:id,revision:db.metadataDetail(id,'en').revision,mode:'value',value:'Local liner notes.',language:'en'},1000)
        const proposal={provider:'ncm',name:'Night Garden — archived release',summary:'Catalog entry for this recording session',matcherVersion:'fixture1',references:[{provider:'ncm',kind:'release',idType:'native',value:'701001'}],evidence:{origin:'search',matches:['name'],missing:['cross_reference'],conflicts:[],incomplete:true,provenance:'fixture'}}
        if(process.env.TWILIGHT_GPUI_IDENTITY_CONFLICTS==='1'){
          const sibling=targets[1].id
          const [peer]=identity.publish(identity.input(sibling),[proposal],990)
          identity.decide({candidateId:peer.id,revision:peer.revision,linkRevision:peer.linkRevision,decision:'confirm'},991)
          for(const [entityId,steps,state] of [[id,5,'ban'],[sibling,9,'favorite']]){
            db.ratingsSet({entityId,token:db.ratingsDetail(entityId).token,steps},995)
            db.preferencesSet({entityId,token:db.preferencesDetail(entityId).token,state},996)
          }
          const keys=entityId=>({rating:db.ratingsDetail(entityId).token.targetKey,preference:db.preferencesDetail(entityId).token.targetKey})
          fs.writeFileSync(path.join(output,'identity-conflict-targets.json'),JSON.stringify({current:keys(id),shared:keys(sibling),target:identity.detail(sibling).link.targetId}))
        }
        if(process.env.TWILIGHT_GPUI_IDENTITY_PAGES==='1')require('./gpui-identity-pages.cjs').seed({db,identity,id,proposal,output})
        else identity.publish(identity.input(id),[proposal],1001)
        if(process.env.TWILIGHT_GPUI_TASK_ARCHIVE)require('./gpui-task-archive.cjs').seed({db,id,output})
      }
    }
  } finally {
    db.close()
  }
  if(process.env.TWILIGHT_GPUI_VERIFY_INTRO_GROUPS === '1'){
    const {DatabaseSync}=require('node:sqlite'),raw=new DatabaseSync(path.join(legacy,'music-library.sqlite'))
    try{
      const targets=[]
      for(let n=0;n<=7;n++){
        const {release_id:id}=raw.prepare("SELECT release_id FROM catalog_sources WHERE track_id=? AND provider='local'").get('visual-search:'+n)
        targets.push(id)
        raw.prepare("INSERT INTO metadata_subjects(id,revision) VALUES(?,1)").run(id)
        raw.prepare("INSERT INTO metadata_overrides VALUES(?,?)").run(id,JSON.stringify({mode:'value',value:'Notes for '+id,language:'en',updatedAt:1}))
      }
      require('node:assert/strict').equal(new Set(targets).size,8)
      fs.writeFileSync(path.join(output,'group-subjects.json'),JSON.stringify(targets))
    }finally{raw.close()}
  }
  if (process.env.TWILIGHT_GPUI_VERIFY_INTRO === '1') {
    const {DatabaseSync}=require('node:sqlite'),raw=new DatabaseSync(path.join(legacy,'music-library.sqlite'))
    try {
      const [a]=JSON.parse(fs.readFileSync(path.join(output,'rating-targets.json'),'utf8'))
      const project=raw.prepare("SELECT project_id FROM catalog_release_projects WHERE release_id=?").get(a.id).project_id
      for(const [entity,kind] of [[a.id,'release'],[project,'album_project']]){
        const t='qa-metadata:'+kind
        raw.prepare("INSERT INTO metadata_entities VALUES (?,'internal',?,?,'Night Garden')").run(t,kind,t)
        raw.prepare("INSERT INTO metadata_identity_links VALUES(?,?,?,1,?,'confirmed')").run('link:'+t,entity,kind,t)
        for(const [p,field,val] of [['wikipedia','introduction',kind==='release'?'An annotated original pressing.':'Project biography.'],['discogs','description','Edition notes from the catalog.'],['musicbrainz','releaseDate','1999-11-21']]){
          raw.prepare('INSERT INTO metadata_facts VALUES(?,?,?,?,?)').run(t,p,field,'en',JSON.stringify({field,value:val,language:'en',attribution:{provider:p,externalId:'fixture',attribution:'Fixture archive',url:'https://example.org/archive',license:'CC0',licenseUrl:'https://creativecommons.org/publicdomain/zero/1.0/',revision:'1'}}))
        }
      }
    }finally{raw.close()}
  }
  if (process.env.TWILIGHT_GPUI_VERIFY_RELEASE_BROWSE === '1') {
    // One project, two separately rateable editions. Edition B is not a member of the
    // current local album: matching titles or using the compact editor would write A.
    const {DatabaseSync}=require('node:sqlite'), file=path.join(legacy,'music-library.sqlite')
    const raw=new DatabaseSync(file)
    try {
      const [a,b]=JSON.parse(fs.readFileSync(path.join(output,'rating-targets.json'),'utf8'))
      raw.prepare("INSERT INTO metadata_entities VALUES ('browse-fixture-project','internal','album_project','night-garden','Night Garden')").run()
      const link=raw.prepare("INSERT INTO metadata_identity_links SELECT 'browse-link:'||project_id,project_id,'album_project',1,'browse-fixture-project','confirmed' FROM catalog_release_projects WHERE release_id=?")
      for (const r of [a,b]) require('node:assert/strict').equal(link.run(r.id).changes,1)
    } finally {raw.close()}
  }
  fs.copyFileSync(
    path.join(legacy, 'music-library.sqlite'),
    path.join(output, 'electron-profile', 'music-library.sqlite')
  )
}
main().catch((e) => {
  console.error(e)
  process.exitCode = 1
})
