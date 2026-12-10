'use strict'
// Loopback-only protocol companion for the hidden native settings fixture.
const fs = require('node:fs'), assert = require('node:assert/strict'), crypto = require('node:crypto')
const [action, input, sessionPath] = process.argv.slice(2)
const host = JSON.parse(fs.readFileSync(input, 'utf8'))
assert.equal(host.address, '127.0.0.1')
function receipt(result) {
  fs.appendFileSync(require('node:path').join(require('node:path').dirname(sessionPath), 'protocol-receipts.jsonl'), JSON.stringify({ action, ...result }) + '\n')
  console.log(JSON.stringify(result))
}
async function request(secure, pathname, payload, token) {
  const transport = require(secure ? 'node:https' : 'node:http')
  return new Promise((resolve, reject) => {
    const req = transport.request({ hostname: host.address, port: host.port, path: pathname, method: payload ? 'POST' : 'GET', agent: false, rejectUnauthorized: false, headers: { 'content-type': 'application/json', ...(token ? { Authorization: 'Bearer ' + token } : {}) } }, (res) => {
      let body = ''; res.setEncoding('utf8'); res.on('data', (chunk) => { body += chunk });
      res.on('end', () => { try { resolve({ status: res.statusCode, body: JSON.parse(body) }) } catch (e) { reject(e) } })
    })
    req.on('error', reject)
    if (secure) req.on('socket', (socket) => socket.once('secureConnect', () => {
      try { assert.equal(socket.getPeerCertificate().fingerprint256.replaceAll(':', '').toLowerCase(), host.fingerprint.replaceAll(':', '').toLowerCase()) } catch (e) { req.destroy(e) }
    }))
    req.end(payload ? JSON.stringify(payload) : undefined)
  })
}
async function main() {
  if (action === 'browser') {
    const result = await request(false, '/api/pair', { pin: host.pin })
    assert.equal(result.status, 200); assert(result.body.token)
    fs.writeFileSync(sessionPath, JSON.stringify({ browserToken: result.body.token }))
    receipt({ browserPaired: true }); return
  }
  if (action === 'begin') {
    const nonce = crypto.randomBytes(32).toString('base64url')
    const start = await request(true, '/api/pair/requests', { deviceName: 'Fixture Phone', commitment: crypto.createHash('sha256').update(nonce).digest('base64url') })
    assert.equal(start.status, 202)
    const proof = { requestId: start.body.requestId, claimSecret: start.body.claimSecret }
    assert(proof.requestId && proof.claimSecret)
    const revealed = await request(true, '/api/pair/reveal', { ...proof, nonce })
    assert.equal(revealed.status, 200)
    const code = String(crypto.createHash('sha256').update('twilight-pair-v2|' + host.fingerprint.toLowerCase() + '|' + nonce + '|' + start.body.serverNonce).digest().readUInt32BE(0) % 1000000).padStart(6, '0')
    fs.writeFileSync(sessionPath, JSON.stringify({ proof, code }))
    receipt({ requestId: proof.requestId, verificationCode: code }); return
  }
  const session = JSON.parse(fs.readFileSync(sessionPath, 'utf8'))
  if (action === 'claim') {
    const result = await request(true, '/api/pair/claim', session.proof)
    assert.equal(result.status, 200); assert(result.body.token)
    session.token = result.body.token; fs.writeFileSync(sessionPath, JSON.stringify(session))
    const check = await request(true, '/api/state', null, session.token)
    assert.equal(check.status, 200)
    receipt({ claimed: true, authorized: check.status }); return
  }
  if (action === 'revoked') {
    const check = await request(true, '/api/state', null, session.token)
    assert.equal(check.status, 401)
    receipt({ revoked: check.status }); return
  }
  throw Error('Unknown action')
}
main().catch((e) => { console.error(e); process.exitCode = 1 })
