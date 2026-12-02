// Export the "相位 Phase" mark (src/quartz/brand.tsx geometry) as flat SVG paths and quartz.ico.
// Usage: node brand-export.mjs <repoRoot>
// Writes:
//   crates/quartz-ui/assets/brand/QuartzMark-{small,text,display}.svg  mono, black, GPUI-tintable
//   crates/quartz/assets/quartz-mark.svg, quartz-mark-duo-{light,dark}.svg  masters
//   crates/quartz/assets/quartz.ico  ink tile + duo mark, 16/20/24/32/48/256 PNG entries
//   extension/icons/quartz-{16,32,48,96,128}.png  the same tile for the browser extension
import { chromium } from 'playwright-core'
import fs from 'node:fs'
import path from 'node:path'

const root = process.argv[2]
if (!root) throw new Error('usage: node brand-export.mjs <repoRoot>')

const BRAND = { ink: '#0E1014', amethyst: '#7A5CFA', amethystLight: '#B4A2FF' }
const R = 7.5
const M = 12
const S = Math.SQRT1_2
// Lower-left circle ("记录") and upper-right circle ("裁决"), d = r along the 45° diagonal.
const C1 = [M - (S * R) / 2, M + (S * R) / 2]
const C2 = [M + (S * R) / 2, M - (S * R) / 2]

const f = (v) => +v.toFixed(4)
const pt = (p) => `${f(p[0])} ${f(p[1])}`

// Intersections of circle (a, ra) and circle (b, rb).
function intersect(a, ra, b, rb) {
  const dx = b[0] - a[0]
  const dy = b[1] - a[1]
  const d = Math.hypot(dx, dy)
  const l = (ra * ra - rb * rb + d * d) / (2 * d)
  const h = Math.sqrt(ra * ra - l * l)
  const mx = a[0] + (l * dx) / d
  const my = a[1] + (l * dy) / d
  return [
    [mx + (h * dy) / d, my - (h * dx) / d],
    [mx - (h * dy) / d, my + (h * dx) / d],
  ]
}

// Disk (a, r) minus disk (b, r + g/2): the crescent that stays after the lens and channel are knocked out.
function crescent(a, b, g) {
  const rb = R + g / 2
  const [q1, q2] = intersect(a, R, b, rb)
  // Outer arc: the long way round circle a (away from b); inner arc: back along circle b inside a.
  return `M${pt(q1)}A${R} ${R} 0 1 0 ${pt(q2)}A${f(rb)} ${f(rb)} 0 0 1 ${pt(q1)}Z`
}

const OPTICAL = { small: 1.8, text: 1.2, display: 0.8 }

function markSvg({ g, c = '#000000', c2 = c, size }) {
  const dim = size ? ` width="${size}" height="${size}"` : ''
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"${dim}><path d="${crescent(C1, C2, g)}" fill="${c}"/><path d="${crescent(C2, C1, g)}" fill="${c2}"/></svg>\n`
}

function tileSvg(px) {
  // Main icon: ink tile (radius 22 %), white "记录" crescent, light amethyst "裁决" crescent.
  const g = px <= 16 ? OPTICAL.small : px <= 32 ? OPTICAL.text : OPTICAL.display
  // Small tiles give the mark more of the tile so the channel survives.
  const scale = px <= 24 ? 0.74 : px <= 48 ? 0.68 : 0.625
  const inset = (24 * (1 - scale)) / 2
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" width="${px}" height="${px}"><rect width="24" height="24" rx="${24 * 0.22}" fill="${BRAND.ink}"/><g transform="translate(${inset} ${inset}) scale(${scale})"><path d="${crescent(C1, C2, g)}" fill="#FFFFFF"/><path d="${crescent(C2, C1, g)}" fill="${BRAND.amethystLight}"/></g></svg>`
}

const uiDir = path.join(root, 'crates/quartz-ui/assets/brand')
const coreDir = path.join(root, 'crates/quartz/assets')
fs.mkdirSync(uiDir, { recursive: true })
fs.mkdirSync(coreDir, { recursive: true })
for (const [name, g] of Object.entries(OPTICAL)) {
  fs.writeFileSync(path.join(uiDir, `QuartzMark-${name}.svg`), markSvg({ g }))
}
fs.writeFileSync(path.join(coreDir, 'quartz-mark.svg'), markSvg({ g: OPTICAL.display, c: 'currentColor' }))
fs.writeFileSync(path.join(coreDir, 'quartz-mark-duo-light.svg'), markSvg({ g: OPTICAL.display, c: BRAND.ink, c2: BRAND.amethyst }))
fs.writeFileSync(path.join(coreDir, 'quartz-mark-duo-dark.svg'), markSvg({ g: OPTICAL.display, c: '#FFFFFF', c2: BRAND.amethystLight }))

// Rasterize the tile at every ICO size with Chromium, then pack PNG entries into an ICO.
const SIZES = [16, 20, 24, 32, 48, 256]
const cache = path.join(process.env.HOME, '.cache/ms-playwright')
const chrome =
  process.env.CHROMIUM ??
  path.join(cache, fs.readdirSync(cache).filter((d) => /^chromium-\d+$/.test(d)).sort().at(-1), 'chrome-linux64/chrome')
const browser = await chromium.launch({ executablePath: chrome })
const page = await browser.newPage({ deviceScaleFactor: 1 })
const html = SIZES.map((s) => `<div id="s${s}" style="width:${s}px;height:${s}px;line-height:0">${tileSvg(s)}</div>`).join('')
await page.setContent(`<body style="margin:0;background:transparent">${html}</body>`)
const pngs = []
for (const s of SIZES) pngs.push(await page.locator(`#s${s}`).screenshot({ omitBackground: true }))
// Browser extension icons: the app tile keeps the mark legible on light and dark toolbars.
const EXTENSION_SIZES = [16, 32, 48, 96, 128]
const extensionDir = path.join(root, 'extension/icons')
fs.mkdirSync(extensionDir, { recursive: true })
await page.setContent(
  `<body style="margin:0;background:transparent">${EXTENSION_SIZES.map((s) => `<div id="e${s}" style="width:${s}px;height:${s}px;line-height:0">${tileSvg(s)}</div>`).join('')}</body>`,
)
for (const s of EXTENSION_SIZES) {
  fs.writeFileSync(
    path.join(extensionDir, `quartz-${s}.png`),
    await page.locator(`#e${s}`).screenshot({ omitBackground: true }),
  )
}
if (process.env.BRAND_PREVIEW) {
  // Proof sheet: tiles, mono marks on light/dark, at true size and 8x.
  const marks = Object.entries(OPTICAL)
    .map(([n, g]) => `<div style="display:flex;gap:16px;align-items:center"><span style="width:60px">${n}</span>${[16, 24, 32, 64].map((s) => markSvg({ g, size: s, c: '#1A1A1A' })).join('')}<span style="background:#202020;padding:6px;display:flex;gap:16px">${[16, 24, 32, 64].map((s) => markSvg({ g, size: s, c: '#FFFFFF' })).join('')}</span></div>`)
    .join('')
  await page.setContent(`<body style="margin:16px;font:12px sans-serif;background:#F3F3F3"><div style="display:flex;gap:12px;align-items:end">${SIZES.map((s) => tileSvg(s)).join('')}</div><div style="display:flex;gap:12px;margin:12px 0">${SIZES.slice(0, 4).map((s) => `<img src="data:image/png;base64,${pngs[SIZES.indexOf(s)].toString('base64')}" style="width:${s * 8}px;image-rendering:pixelated">`).join('')}</div>${marks}</body>`)
  await page.screenshot({ path: process.env.BRAND_PREVIEW, fullPage: true })
}
await browser.close()

const header = Buffer.alloc(6)
header.writeUInt16LE(0, 0)
header.writeUInt16LE(1, 2)
header.writeUInt16LE(SIZES.length, 4)
const entries = []
let offset = 6 + 16 * SIZES.length
SIZES.forEach((s, i) => {
  const e = Buffer.alloc(16)
  e.writeUInt8(s >= 256 ? 0 : s, 0)
  e.writeUInt8(s >= 256 ? 0 : s, 1)
  e.writeUInt16LE(1, 4) // planes
  e.writeUInt16LE(32, 6) // bits per pixel
  e.writeUInt32LE(pngs[i].length, 8)
  e.writeUInt32LE(offset, 12)
  offset += pngs[i].length
  entries.push(e)
})
fs.writeFileSync(path.join(coreDir, 'quartz.ico'), Buffer.concat([header, ...entries, ...pngs]))
console.log('exported mark SVGs and quartz.ico')
