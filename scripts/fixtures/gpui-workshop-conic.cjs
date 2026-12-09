'use strict'
const fs = require('node:fs')
const path = require('node:path')
const assert = require('node:assert/strict')

// The original ambient artwork is reused as an author's material on an existing
// shell surface. Its selector and tile size change, not its stop list or colors.
exports.styles = (source) => {
  const sheet = fs.readFileSync(path.join(source, 'src/renderer/src/assets/base.css'), 'utf8')
  const ambient = sheet.match(/^body::before\s*\{[^}]*?\bbackground:\s*([^;]+);/m)?.[1]
  assert(ambient?.includes('from 18deg at 72% 18%') && ambient.includes('linear-gradient('))
  return `
@supports not (background-image:conic-gradient(red,blue)) {
  :is(#author-shell, .title-bar-background).title-bar-background {backdrop-filter:none !important;background: #ba106a !important;}
}
@supports (background-image:conic-gradient(red,blue)) {
  :is(#author-shell, .title-bar-background).title-bar-background {backdrop-filter:none !important;background: ${ambient} !important; background-size:128px 40px !important;}
  .title-bar .notification-btn {
    background-image: repeating-conic-gradient(from .125turn at 50% 50%,
      currentColor 0 15deg, transparent 15deg 25%) !important;
  }
  @media (max-width:900px) {
    :is(#author-shell, .title-bar-background).title-bar-background {backdrop-filter:none !important;color:#3358ab !important;
      background: repeating-conic-gradient(from 0.125turn at 42% center,
        currentColor -30deg 0deg, rgba(235,110,46,.85) 0deg 15deg, transparent 15deg 60deg),
        linear-gradient(90deg,#f0d99e,#d0edf1) !important;
      background-size:128px 40px !important;
    }
  }
}`
}
