'use strict'
const fs = require('node:fs'),
  path = require('node:path')
const { pathToFileURL } = require('node:url')
const { execFileSync } = require('node:child_process')
const reference = path.resolve(process.argv[2])
const output = path.resolve(process.argv[3])
const source = pathToFileURL(path.join(reference, 'src/shared/audioOutputConfig.ts')).href
const script = `import {normalizeOutputConfig} from ${JSON.stringify(source)};
const keys=['preferredBufferSize','asioOutputChannelStart','wasapiExclusivePushMode','upmixCenterGain','upmixLfeGain','upmixLfeLowpassHz','upmixSurroundGain','upmixSideGain','upmixSurroundDelayMs'];
const cases=[{}, {preferredBufferSize:65536,asioOutputChannelStart:900,wasapiExclusivePushMode:true}, {asioOutputChannelStart:-5}, {asioOutputChannelStart:6.9}];
for(const number of [-10,0,0.7071,2,900])cases.push(Object.fromEntries(keys.filter(k=>k.startsWith('upmix')).map(k=>[k,number])));
console.log(JSON.stringify({source:'src/shared/audioOutputConfig.ts',cases:cases.map(input=>({input,expected:Object.fromEntries(keys.map(k=>[k,normalizeOutputConfig(input)[k]]))}))},null,2));`
const json = execFileSync(
  process.execPath,
  ['--experimental-strip-types', '--input-type=module', '--eval', script],
  { encoding: 'utf8', windowsHide: true }
)
fs.mkdirSync(path.dirname(output), { recursive: true })
fs.writeFileSync(output, json)
