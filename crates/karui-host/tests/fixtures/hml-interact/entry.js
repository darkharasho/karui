// The main script of the interaction scenarios' app: HML's real main process with `fetch`
// answered from local fixtures, so no scenario touches the network. prepare.mjs writes this
// folder (this file, package.json, stage.json, readme.md, cover.png) next to the profile.
//
// - Thunderstore README requests get readme.md; changelogs are 404s.
// - Images (any URL whose path ends in an image extension) get cover.png, a solid colour, so
//   covers load and a game's accent colour is always the same.
// - Everything else fails as fetch does offline, and the URL is logged.
'use strict'
const fs = require('node:fs')
const path = require('node:path')

const here = __dirname
const stage = JSON.parse(fs.readFileSync(path.join(here, 'stage.json'), 'utf8')).stage
const readme = fs.readFileSync(path.join(here, 'readme.md'), 'utf8')
const cover = fs.readFileSync(path.join(here, 'cover.png'))

const TS_DOC = /^https:\/\/thunderstore\.io\/api\/experimental\/package\/[^/]+\/[^/]+\/[^/]+\/(readme|changelog)\/$/
const IMAGE = /\.(png|jpe?g|webp|gif)$/i

globalThis.fetch = async function fixtureFetch(input) {
  const url = typeof input === 'string' ? input : String(input?.url ?? input)
  const doc = TS_DOC.exec(url)
  if (doc && doc[1] === 'readme') {
    return new Response(JSON.stringify({ markdown: readme }), {
      status: 200,
      headers: { 'content-type': 'application/json' }
    })
  }
  if (doc) return new Response('{"detail":"Not found."}', { status: 404 })
  let pathname = ''
  try {
    pathname = new URL(url).pathname
  } catch {
    // Not a URL: offline below.
  }
  if (IMAGE.test(pathname)) {
    return new Response(new Uint8Array(cover), {
      status: 200,
      headers: { 'content-type': 'image/png' }
    })
  }
  console.log(`karui-interact: offline fetch ${url}`)
  throw new TypeError('fetch failed')
}

require(path.join(stage, 'out', 'main', 'index.js'))
