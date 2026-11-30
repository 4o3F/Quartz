// Sample data from spec §11. Durations are in minutes.

export type CatKey = 'dev' | 'study' | 'comm' | 'ent' | 'sys' | 'browse' | 'research' | 'legacy' | 'none'
export type Tendency = 'focus' | 'neutral' | 'distract'

export interface Category {
  key: CatKey
  zh: string
  en: string
  color: string
  /** HC pattern id (see components.css .q-cat[data-pat]) */
  pat: number
  tendency: Tendency
  builtin: boolean
  archived?: boolean
}

export const CATS: Record<CatKey, Category> = {
  dev: { key: 'dev', zh: '开发', en: 'Development', color: 'var(--cat-8)', pat: 1, tendency: 'focus', builtin: true },
  study: { key: 'study', zh: '学习', en: 'Learning', color: 'var(--cat-1)', pat: 2, tendency: 'focus', builtin: true },
  comm: { key: 'comm', zh: '沟通', en: 'Communication', color: 'var(--cat-3)', pat: 3, tendency: 'neutral', builtin: true },
  ent: { key: 'ent', zh: '娱乐', en: 'Entertainment', color: 'var(--cat-13)', pat: 4, tendency: 'distract', builtin: true },
  sys: { key: 'sys', zh: '系统与工具', en: 'System & tools', color: 'var(--cat-10)', pat: 5, tendency: 'neutral', builtin: true },
  browse: { key: 'browse', zh: '浏览', en: 'Browsing', color: 'var(--cat-2)', pat: 6, tendency: 'neutral', builtin: false },
  research: { key: 'research', zh: 'Research', en: 'Research', color: 'var(--cat-14)', pat: 2, tendency: 'focus', builtin: false },
  legacy: { key: 'legacy', zh: 'Legacy Archive', en: 'Legacy Archive', color: 'var(--cat-9)', pat: 3, tendency: 'neutral', builtin: false, archived: true },
  none: { key: 'none', zh: '未分类', en: 'Uncategorized', color: 'var(--cat-neutral)', pat: 0, tendency: 'neutral', builtin: true },
}

export const PALETTE = Array.from({ length: 14 }, (_, i) => `var(--cat-${i + 1})`)

export interface App {
  key: string
  name: string
  exe: string
  short: string
  bg: string
  min: number
  split: [CatKey, number][]
}

export const APPS: App[] = [
  { key: 'vscode', name: 'Visual Studio Code', exe: 'code.exe', short: '</>', bg: '#0065A9', min: 245, split: [['dev', 230], ['none', 15]] },
  { key: 'edge', name: 'Microsoft Edge', exe: 'msedge.exe', short: 'e', bg: '#0C59A4', min: 95, split: [['dev', 25], ['browse', 30], ['ent', 40]] },
  { key: 'feishu', name: '飞书', exe: 'Feishu.exe', short: '飞', bg: '#3370FF', min: 67, split: [['comm', 67]] },
  { key: 'wechat', name: '微信', exe: 'WeChat.exe', short: '微', bg: '#07A35A', min: 30, split: [['comm', 30]] },
  { key: 'terminal', name: 'Windows Terminal', exe: 'WindowsTerminal.exe', short: '>_', bg: '#3A3A3A', min: 10, split: [['dev', 10]] },
]
export const appByKey = (k: string) => APPS.find((a) => a.key === k)!

export const SITES: { name: string; min: number; split: [CatKey, number][] }[] = [
  { name: 'github.com', min: 48, split: [['dev', 48]] },
  { name: 'docs.rs', min: 32, split: [['dev', 32]] },
  { name: 'zhihu.com', min: 21, split: [['ent', 21]] },
  { name: 'bilibili.com', min: 15, split: [['ent', 15]] },
]

export const DOCS: { name: string; app: string; min: number; split: [CatKey, number][] }[] = [
  { name: 'timeline.rs — quartz', app: 'vscode', min: 96, split: [['dev', 96]] },
  { name: 'main.rs — quartz', app: 'vscode', min: 58, split: [['dev', 58]] },
  { name: '周会纪要 · 11月16日', app: 'feishu', min: 31, split: [['comm', 31]] },
  { name: 'quartz-rules.toml', app: 'vscode', min: 15, split: [['none', 15]] },
]

export const TODAY = {
  active: 447,
  focusPct: 59,
  distractPct: 9,
  uncategorized: 15,
  longestFocus: 105,
  switchesPerHour: 3,
  cats: [
    ['dev', 265],
    ['comm', 97],
    ['ent', 40],
    ['browse', 30],
    ['none', 15],
  ] as [CatKey, number][],
}

export type SegState = 'active' | 'idle' | 'off' | 'gap'
export interface Seg {
  s: number
  e: number
  app: string
  cat: CatKey
  state: SegState
  title?: string
  gapLabel?: string
  gapLabelEn?: string
  clock?: boolean
}
const tm = (v: string) => {
  const [h, m] = v.split(':').map(Number)
  return h * 60 + m
}
const seg = (s: string, e: string, app: string, cat: CatKey, state: SegState = 'active', extra: Partial<Seg> = {}): Seg => ({
  s: tm(s),
  e: tm(e),
  app,
  cat,
  state,
  ...extra,
})

export const SEGMENTS: Seg[] = [
  seg('09:00', '09:10', 'feishu', 'comm', 'active', { title: '项目群 · Quartz' }),
  seg('09:10', '10:55', 'vscode', 'dev', 'active', { title: 'timeline.rs — quartz — Visual Studio Code' }),
  seg('10:55', '11:06', 'edge', 'dev', 'active', { title: 'github.com' }),
  seg('11:06', '11:07', 'wechat', 'comm'),
  seg('11:07', '11:50', 'vscode', 'dev', 'active', { title: 'main.rs — quartz' }),
  seg('11:50', '11:58', 'terminal', 'dev'),
  seg('11:58', '12:08', 'edge', 'browse'),
  seg('12:08', '12:52', 'lock', 'none', 'off', { gapLabel: '锁屏', gapLabelEn: 'Locked' }),
  seg('12:52', '13:20', 'edge', 'ent', 'active', { title: 'bilibili.com' }),
  seg('13:20', '13:22', 'gap', 'none', 'gap'),
  seg('13:22', '13:58', 'feishu', 'comm', 'active', { title: '周会纪要 · 11月16日' }),
  seg('13:58', '14:41', 'vscode', 'dev', 'active', { title: 'timeline.rs — quartz — Visual Studio Code' }),
  seg('14:41', '14:42', 'wechat', 'comm'),
  seg('14:42', '14:54', 'edge', 'dev', 'active', { title: 'docs.rs' }),
  seg('14:54', '15:12', 'vscode', 'dev', 'active', { title: 'main.rs — quartz' }),
  seg('15:12', '15:32', 'vscode', 'dev', 'idle'),
  seg('15:32', '15:53', 'feishu', 'comm'),
  seg('15:53', '16:12', 'edge', 'browse'),
  seg('16:12', '16:27', 'vscode', 'none', 'active', { title: 'quartz-rules.toml' }),
  seg('16:27', '16:37', 'gap', 'none', 'gap', { gapLabel: '采集缺口', gapLabelEn: 'Capture gap' }),
  seg('16:37', '16:58', 'vscode', 'dev', 'active', { title: 'main.rs — quartz' }),
  seg('16:58', '17:00', 'wechat', 'comm', 'active', { clock: true }),
]

export function hourly(): [CatKey, number][][] {
  const hours: Record<string, number>[] = Array.from({ length: 24 }, () => ({}))
  for (const sg of SEGMENTS) {
    if (sg.state !== 'active') continue
    for (let m = sg.s; m < sg.e; m++) {
      const h = Math.floor(m / 60)
      hours[h][sg.cat] = (hours[h][sg.cat] || 0) + 1
    }
  }
  const order: CatKey[] = ['dev', 'comm', 'ent', 'browse', 'none']
  return hours.map((h) => order.filter((k) => h[k]).map((k) => [k, h[k]] as [CatKey, number]))
}

export interface WeekDay {
  zh: string
  en: string
  date: string
  hours: number | null
  focus: number | null
  distract: number | null
  cats: Partial<Record<CatKey, number>>
}
export const WEEK: WeekDay[] = [
  { zh: '周一', en: 'Mon', date: '11/16', hours: 7.45, focus: 80, distract: 6, cats: { dev: 4.42, comm: 1.62, ent: 0.67, browse: 0.5, none: 0.24 } },
  { zh: '周二', en: 'Tue', date: '11/17', hours: 6.9, focus: 73, distract: 9, cats: { dev: 3.9, study: 0.8, comm: 1.5, ent: 0.5, none: 0.2 } },
  { zh: '周三', en: 'Wed', date: '11/18', hours: 0, focus: null, distract: null, cats: {} },
  { zh: '周四', en: 'Thu', date: '11/19', hours: 8.1, focus: 84, distract: 5, cats: { dev: 5.6, study: 0.9, comm: 1.1, ent: 0.3, none: 0.2 } },
  { zh: '周五', en: 'Fri', date: '11/20', hours: 5.6, focus: 41, distract: 22, cats: { dev: 1.6, study: 0.7, comm: 1.6, ent: 1.2, browse: 0.4, none: 0.1 } },
  { zh: '周六', en: 'Sat', date: '11/21', hours: 4.0, focus: 76, distract: 8, cats: { study: 2.2, dev: 0.85, comm: 0.4, ent: 0.3, none: 0.25 } },
  { zh: '周日', en: 'Sun', date: '11/22', hours: null, focus: null, distract: null, cats: {} },
]

export function fmtDur(min: number, lang: 'zh' | 'en' = 'zh'): string {
  const h = Math.floor(min / 60)
  const m = Math.round(min % 60)
  if (lang === 'en') return h ? (m ? `${h}h ${m}m` : `${h}h`) : `${m}m`
  return h ? (m ? `${h} 小时 ${m} 分` : `${h} 小时`) : `${m} 分`
}
export function durParts(min: number, lang: 'zh' | 'en' = 'zh'): [number, string][] {
  const h = Math.floor(min / 60)
  const m = Math.round(min % 60)
  const H = lang === 'en' ? 'h' : '小时'
  const M = lang === 'en' ? 'm' : '分'
  if (!h) return [[m, M]]
  if (!m) return [[h, H]]
  return [
    [h, H],
    [m, M],
  ]
}
export const hm = (min: number) => `${String(Math.floor(min / 60)).padStart(2, '0')}:${String(min % 60).padStart(2, '0')}`
