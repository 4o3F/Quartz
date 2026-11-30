// Screenshot every screen/state and doc page of the built mockup (dist/).
// Usage: pnpm build && node shoot.mjs <outDir> [light|dark|hc] [zh|en]
// Chromium: $CHROMIUM, else the newest Playwright download in ~/.cache/ms-playwright.
import { chromium } from 'playwright-core'
import fs from 'node:fs'
import http from 'node:http'
import path from 'node:path'

const here = path.dirname(new URL(import.meta.url).pathname)
const [out, theme = 'light', lang = 'zh'] = process.argv.slice(2)
if (!out) throw new Error('usage: node shoot.mjs <outDir> [theme] [lang]')

function chromiumPath() {
  if (process.env.CHROMIUM) return process.env.CHROMIUM
  const cache = path.join(process.env.HOME, '.cache/ms-playwright')
  const dirs = fs.readdirSync(cache).filter((d) => /^chromium-\d+$/.test(d)).sort()
  if (!dirs.length) throw new Error('no Playwright Chromium found; set CHROMIUM')
  return path.join(cache, dirs.at(-1), 'chrome-linux64/chrome')
}

// Screen id -> page source file and the exported *_STATES constant.
const screens = {
  today: ['today', 'TODAY'],
  week: ['week', 'WEEK'],
  rules: ['rules', 'RULES'],
  settings: ['settings', 'SETTINGS'],
  focus: ['focus', 'FOCUS'],
  ruling: ['focus', 'RULING'],
  policy: ['policy', 'POLICY'],
  connecting: ['system', 'CONNECT'],
  fault: ['system', 'FAULT'],
}
const docs = ['tokens', 'templates', 'components', 'tray', 'brand', 'logo', 'notes']

function states(file, constant) {
  const text = fs.readFileSync(path.join(here, 'src/quartz/pages', file + '.tsx'), 'utf8')
  const start = text.indexOf(`export const ${constant}_STATES`)
  const open = text.indexOf('= [', start)
  const block = text.slice(start, text.indexOf(']', open + 3))
  return [...block.matchAll(/id: '([^']+)'/g)].map((m) => m[1])
}

const dist = path.join(here, 'dist')
const types = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.png': 'image/png' }
const server = http.createServer((req, res) => {
  const rel = decodeURIComponent(req.url.split('?')[0])
  const file = path.join(dist, rel === '/' ? 'index.html' : rel)
  if (!file.startsWith(dist) || !fs.existsSync(file)) return res.writeHead(404).end()
  res.writeHead(200, { 'Content-Type': types[path.extname(file)] ?? 'application/octet-stream' })
  fs.createReadStream(file).pipe(res)
})
await new Promise((ok) => server.listen(0, '127.0.0.1', ok))
const base = `http://127.0.0.1:${server.address().port}`

fs.mkdirSync(out, { recursive: true })
const browser = await chromium.launch({ executablePath: chromiumPath() })
const page = await browser.newPage({ viewport: { width: 1900, height: 1200 } })
// The app reads the hash only on load, so every shot is a full navigation (n busts the cache).
let n = 0
const url = (hash) => `${base}/?theme=${theme}&lang=${lang}&n=${n++}#${hash}`
for (const [id, [file, constant]] of Object.entries(screens)) {
  for (const st of states(file, constant)) {
    await page.goto(url(`${id}/${st}`))
    await page.waitForTimeout(300)
    await page.locator('.spec-frame').first().screenshot({ path: path.join(out, `${id}--${st}.png`) })
  }
}
for (const doc of docs) {
  await page.goto(url(doc))
  await page.waitForTimeout(300)
  await page.locator('.spec-main').first().screenshot({ path: path.join(out, `doc--${doc}.png`) })
}
await browser.close()
server.close()
console.log(`${fs.readdirSync(out).length} screenshots in ${out}`)
