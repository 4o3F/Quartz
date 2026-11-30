import { useId, type ReactNode } from 'react'
import { Doc, DocSection, Table } from './common'
import { Chip } from '../ui'

/*
 * Logo concepts. Every mark is drawn on a 24-unit grid inside a 22-unit live area
 * (1-unit inset), single colour, no gradients — so the same path works as the app
 * icon, the 16 px tray icon (where the bottom-right 7×7 cell may carry a badge),
 * and in monochrome / high-contrast.
 */

type MarkProps = { c: string }
type MarkFn = (p: MarkProps) => ReactNode

/* A · 振荡 Oscillation — a circle sliced into diagonal bands that thicken toward one side. */
function Oscillation({ c }: MarkProps) {
  const id = useId()
  const bands: [number, number][] = [
    [1.5, 3.5],
    [5, 8],
    [9.5, 13.5],
    [15, 24],
  ]
  return (
    <>
      <defs>
        <clipPath id={id}>
          <circle cx={12} cy={12} r={11} />
        </clipPath>
      </defs>
      <g clipPath={`url(#${id})`}>
        <g transform="rotate(-45 12 12)">
          {bands.map(([a, b]) => (
            <rect key={a} x={-6} y={a} width={36} height={b - a} fill={c} />
          ))}
        </g>
      </g>
    </>
  )
}

/* B · 晶面 Facet — a quartz point reduced to three facets separated by hairline gaps. */
function Facet({ c }: MarkProps) {
  return (
    <>
      <path d="M4.5 7 10.9 2.3 7.8 8.4V22.5H4.5Z" fill={c} opacity={0.62} />
      <path d="M12 3.4 14.6 8.6V22.5H9.4V8.6Z" fill={c} />
      <path d="M19.5 7 13.1 2.3 16.2 8.4V22.5H19.5Z" fill={c} opacity={0.62} />
    </>
  )
}

/* C · 刻度 Tick — an open ring with a hand passing through the gap: a Q and a clock in one stroke. */
function Tick({ c }: MarkProps) {
  return (
    <>
      <path d="M14.91 19.99A8.5 8.5 0 1 1 19.99 14.91" fill="none" stroke={c} strokeWidth={3} />
      <path d="M13.6 13.6 21.8 21.8" stroke={c} strokeWidth={3} />
    </>
  )
}

/* D · 轨道 Lanes — three forward-leaning timeline lanes that together read as a crystal. */
function Lanes({ c }: MarkProps) {
  const lanes: [number, number, number, number][] = [
    [8, 21.5, 2.5, 7.5],
    [5, 19.5, 9.5, 14.5],
    [2.5, 14.5, 16.5, 21.5],
  ]
  return (
    <>
      {lanes.map(([x0, x1, y0, y1]) => (
        <path key={y0} d={`M${x0 + 1.8} ${y0}H${x1 + 1.8}L${x1} ${y1}H${x0}Z`} fill={c} />
      ))}
    </>
  )
}

/* E · 相位 Phase — two offset discs with the overlap knocked out: recording and ruling, two halves of one cycle. */
function Phase({ c }: MarkProps) {
  return <path fillRule="evenodd" fill={c} d="M2 14a7 7 0 1 0 14 0a7 7 0 1 0 -14 0ZM8 10a7 7 0 1 0 14 0a7 7 0 1 0 -14 0Z" />
}

/* F · 棱镜 Prism — a triangle split by two slanted gaps, like light passing through a crystal. */
function Prism({ c }: MarkProps) {
  const id = useId()
  return (
    <>
      <defs>
        <clipPath id={id}>
          <path d="M12 2 22.5 21H1.5Z" />
        </clipPath>
      </defs>
      <g clipPath={`url(#${id})`}>
        <g transform="rotate(-28 12 12)">
          <rect x={-6} y={-6} width={36} height={14.2} fill={c} />
          <rect x={-6} y={10} width={36} height={4.6} fill={c} opacity={0.62} />
          <rect x={-6} y={16.4} width={36} height={14} fill={c} opacity={0.32} />
        </g>
      </g>
    </>
  )
}

/* G · 脉冲 Pulse — a rounded square cut by a square wave: the quartz oscillator's tick. */
function Pulse({ c }: MarkProps) {
  const id = useId()
  return (
    <>
      <defs>
        <mask id={id}>
          <rect width={24} height={24} fill="#fff" />
          <path d="M0 15.5H6.5V8.5H12V15.5H17.5V8.5H24" fill="none" stroke="#000" strokeWidth={2.2} />
        </mask>
      </defs>
      <rect x={1.5} y={1.5} width={21} height={21} rx={6} fill={c} mask={`url(#${id})`} />
    </>
  )
}

/* H · 切角 Notch — a rounded square with its corner sheared off: the minimum gesture of a Q. */
function Notch({ c }: MarkProps) {
  const a = useId()
  const b = useId()
  return (
    <>
      <defs>
        <clipPath id={a}>
          <path d="M0 0H24V6.4L6.4 24H0Z" />
        </clipPath>
        <clipPath id={b}>
          <path d="M24 8.6V24H8.6Z" />
        </clipPath>
      </defs>
      <rect x={2} y={2} width={20} height={20} rx={5} fill={c} clipPath={`url(#${a})`} />
      <rect x={2} y={2} width={20} height={20} rx={5} fill={c} clipPath={`url(#${b})`} />
    </>
  )
}

interface Concept {
  key: string
  letter: string
  zh: string
  en: string
  Mark: MarkFn
  idea: string
  build: string
  pros: string[]
  cons: string[]
  score: { small: number; unique: number; meaning: number; badge: number }
}

const CONCEPTS: Concept[] = [
  {
    key: 'osc',
    letter: 'A',
    zh: '振荡',
    en: 'Oscillation',
    Mark: Oscillation,
    idea: '石英钟靠晶体振荡计时。圆被斜切成四条由窄到宽的带：时间被切成片段，越往后越厚——一天里积累起来的记录。',
    build: '圆 r = 11；按 −45° 切出 4 条带，带宽 2 / 3 / 4 / 9，间隙恒为 1.5。',
    pros: ['最接近 Linear 的气质：一个圆、几刀斜切', '16 px 下仍是清楚的四条', '单色、高对比度直接可用'],
    cons: ['“斜线圆”在 SaaS 标志里较常见，需要靠带宽节奏区分'],
    score: { small: 5, unique: 3, meaning: 4, badge: 4 },
  },
  {
    key: 'facet',
    letter: 'B',
    zh: '晶面',
    en: 'Facet',
    Mark: Facet,
    idea: '一根石英晶柱只保留三个面。中间面实、两侧面淡，像晶体在光下的明暗；三面之间的细缝是“不被记录的部分”。',
    build: '六棱柱 + 尖顶的正视投影，三个面之间留 1.6 间隙；两侧面 62% 不透明度（单色版改为实色）。',
    pros: ['名字与形象直接对应，最好讲故事', '纵向构图在任务栏里辨识度高'],
    cons: ['依赖明暗两色；纯单色时三面差别只剩缝隙', '偏具象'],
    score: { small: 4, unique: 4, meaning: 5, badge: 3 },
  },
  {
    key: 'tick',
    letter: 'C',
    zh: '刻度',
    en: 'Tick',
    Mark: Tick,
    idea: '一个缺口圆环，一根指针从中心穿过缺口——既是字母 Q 的尾巴，也是表盘指针。一笔同时说出“Quartz”和“时间”。',
    build: '环 r = 8.5、笔画 3；缺口 20°–70°；指针 45°，从中心偏移 1.6 处到画布角。',
    pros: ['同时有字母与含义，最容易被记住', '线性图形，与 Fluent 图标同一语言'],
    cons: ['指针位于右下，托盘角标会盖住它；托盘需用无角标变体或改左下尾巴'],
    score: { small: 4, unique: 4, meaning: 5, badge: 2 },
  },
  {
    key: 'lanes',
    letter: 'D',
    zh: '轨道',
    en: 'Lanes',
    Mark: Lanes,
    idea: '时间轴上的三条泳道，向前倾斜、长短错开，合起来又像一块晶体的侧影。产品里最核心的画面被压成一个符号。',
    build: '三条平行四边形，高 5、间隙 2、倾斜 1.8；右端依次后退，左端依次前伸。',
    pros: ['与时间轴页面直接呼应', '有方向感（向前）'],
    cons: ['“三条杠”在小尺寸下容易被看成菜单 / 列表图标'],
    score: { small: 3, unique: 3, meaning: 4, badge: 4 },
  },
  {
    key: 'phase',
    letter: 'E',
    zh: '相位',
    en: 'Phase',
    Mark: Phase,
    idea: '两个错位的圆，重叠处被挖空。一半是“记录”，一半是“裁决”——Quartz 的两件事；挖空的部分是两者之间由你判断的空间。',
    build: '两个 r = 7 的圆，圆心 (9,14) 与 (15,10)，奇偶填充挖空交集。',
    pros: ['最抽象、最独特', '一条路径即可实现，任何尺寸都干净', '右下角被角标覆盖后仍可辨认'],
    cons: ['含义需要讲才知道'],
    score: { small: 5, unique: 5, meaning: 3, badge: 5 },
  },
  {
    key: 'prism',
    letter: 'F',
    zh: '棱镜',
    en: 'Prism',
    Mark: Prism,
    idea: '三角形被两道斜缝分开，由实到淡——光穿过晶体被分开。对应“分类”：同一段时间被拆成不同的颜色。',
    build: '等腰三角形；按 −28° 切两道 1.8 的缝；三段不透明度 100% / 62% / 32%。',
    pros: ['有层次，适合做大尺寸 App 图标'],
    cons: ['依赖透明度层次，单色 16 px 下最后一段太弱', '三角形与“播放 / 警告”联想接近'],
    score: { small: 2, unique: 3, meaning: 4, badge: 3 },
  },
  {
    key: 'pulse',
    letter: 'G',
    zh: '脉冲',
    en: 'Pulse',
    Mark: Pulse,
    idea: '圆角方块被一条方波切开：石英振荡器的脉冲信号，也是专注 / 离开的开关节奏。',
    build: '21 × 21 方块、圆角 6；方波笔画 2.2、周期 11、振幅 7，作为负形挖出。',
    pros: ['方块轮廓与 Windows 11 应用图标一致', '负形在深浅底上都稳定'],
    cons: ['方波也像“信号 / 网络”类产品', '切出的碎块在 16 px 下略碎'],
    score: { small: 3, unique: 3, meaning: 4, badge: 3 },
  },
  {
    key: 'notch',
    letter: 'H',
    zh: '切角',
    en: 'Notch',
    Mark: Notch,
    idea: 'Q 的最少笔画：一个方块，右下角被一刀切下并留在原处。极简，几乎只是一个“手势”。',
    build: '20 × 20、圆角 5；沿 x + y = 31 切开，缝宽 1.6。',
    pros: ['最安静，适合与文字标并排', '与 Fluent 方形图标并列时最协调'],
    cons: ['切角正好落在托盘角标位置', '辨识度依赖那一刀，过于克制'],
    score: { small: 4, unique: 2, meaning: 2, badge: 1 },
  },
]

const INK = '#0E1014'
const PAPER = '#F5F5F3'
const ACCENT = '#005FB8'

const Logo = ({ Mark, size, c }: { Mark: MarkFn; size: number; c: string }) => (
  <svg width={size} height={size} viewBox="0 0 24 24" aria-hidden style={{ display: 'block', flex: 'none' }}>
    <Mark c={c} />
  </svg>
)

/** 16 px tray rendering with the "in focus" badge knocked into the bottom-right 7×7 cell. */
const TrayWithBadge = ({ Mark, bg, ink }: { Mark: MarkFn; bg: string; ink: string }) => (
  <svg width={32} height={32} viewBox="0 0 24 24" aria-hidden style={{ display: 'block' }}>
    <Mark c={ink} />
    <rect x={13.4} y={13.4} width={10.6} height={10.6} rx={1.5} fill={bg} />
    <circle cx={19} cy={19} r={3.8} fill={ink} />
  </svg>
)

const Tile = ({ bg, children, size = 112, radius = 24 }: { bg: string; children: ReactNode; size?: number; radius?: number }) => (
  <div style={{ width: size, height: size, borderRadius: radius, background: bg, display: 'flex', alignItems: 'center', justifyContent: 'center', flex: 'none', boxShadow: bg === PAPER ? 'inset 0 0 0 1px rgba(0,0,0,.08)' : undefined }}>
    {children}
  </div>
)

const Dots = ({ n }: { n: number }) => (
  <span className="row" style={{ gap: 3 }} aria-label={`${n}/5`}>
    {Array.from({ length: 5 }).map((_, i) => (
      <i key={i} style={{ width: 8, height: 8, borderRadius: 4, background: i < n ? 'var(--text-primary)' : 'transparent', border: '1.5px solid var(--text-tertiary)', borderColor: i < n ? 'var(--text-primary)' : undefined }} />
    ))}
  </span>
)

const Wordmark = ({ Mark, ink, size = 28 }: { Mark: MarkFn; ink: string; size?: number }) => (
  <span className="row" style={{ gap: size * 0.36, color: ink }}>
    <Logo Mark={Mark} size={size} c={ink} />
    <span style={{ fontFamily: 'var(--font-display)', fontWeight: 600, fontSize: size * 0.86, letterSpacing: '-0.02em', lineHeight: 1 }}>Quartz</span>
  </span>
)

function ConceptCard({ k }: { k: Concept }) {
  const { Mark } = k
  return (
    <section className="q-card" style={{ flex: '1 1 520px', minWidth: 0, padding: 20, gap: 20 }}>
      <div className="row g-m">
        <span className="t-caption c-3 num" style={{ width: 20 }}>
          {k.letter}
        </span>
        <span className="t-subtitle">{k.zh}</span>
        <span className="c-2">{k.en}</span>
        {k.key === 'phase' && <Chip tone="accent">已选定</Chip>}
      </div>
      <div className="row g-m wrap start">
        <Tile bg={INK}>
          <Logo Mark={Mark} size={64} c="#FFFFFF" />
        </Tile>
        <Tile bg={PAPER}>
          <Logo Mark={Mark} size={64} c={INK} />
        </Tile>
        <Tile bg={ACCENT}>
          <Logo Mark={Mark} size={64} c="#FFFFFF" />
        </Tile>
        <div className="col g-s" style={{ flex: '1 1 160px', minWidth: 0 }}>
          <span>{k.idea}</span>
          <span className="t-caption c-2">构成：{k.build}</span>
        </div>
      </div>

      <div className="row g-l wrap" style={{ alignItems: 'flex-end' }}>
        <div className="col g-xs">
          <span className="t-caption c-3">尺寸 16 · 20 · 24 · 32 · 48</span>
          <div className="row" style={{ gap: 14, alignItems: 'flex-end', padding: '10px 12px', borderRadius: 6, background: PAPER }}>
            {[16, 20, 24, 32, 48].map((s) => (
              <Logo key={s} Mark={Mark} size={s} c={INK} />
            ))}
          </div>
          <div className="row" style={{ gap: 14, alignItems: 'flex-end', padding: '10px 12px', borderRadius: 6, background: '#202020' }}>
            {[16, 20, 24, 32, 48].map((s) => (
              <Logo key={s} Mark={Mark} size={s} c="#FFFFFF" />
            ))}
          </div>
        </div>
        <div className="col g-xs">
          <span className="t-caption c-3">托盘 16 px · 专注中角标（放大 2×）</span>
          <div className="row g-s" style={{ padding: 8, borderRadius: 6, background: '#F3F3F3' }}>
            <TrayWithBadge Mark={Mark} bg="#F3F3F3" ink="#1A1A1A" />
            <span style={{ display: 'flex', padding: 0, background: '#202020', borderRadius: 4 }}>
              <TrayWithBadge Mark={Mark} bg="#202020" ink="#FFFFFF" />
            </span>
          </div>
        </div>
      </div>

      <div className="row g-xl wrap" style={{ padding: '16px 0', borderTop: '1px solid var(--stroke-divider)', borderBottom: '1px solid var(--stroke-divider)' }}>
        <Wordmark Mark={Mark} ink="var(--text-primary)" />
        <Wordmark Mark={Mark} ink="var(--text-primary)" size={18} />
      </div>

      <div className="row g-xl wrap start">
        <div className="col g-xs" style={{ flex: '1 1 200px' }}>
          {k.pros.map((p) => (
            <span key={p} className="row start g-s">
              <span className="c-success" style={{ width: 12 }}>
                +
              </span>
              <span className="t-caption">{p}</span>
            </span>
          ))}
          {k.cons.map((p) => (
            <span key={p} className="row start g-s">
              <span className="c-3" style={{ width: 12 }}>
                −
              </span>
              <span className="t-caption c-2">{p}</span>
            </span>
          ))}
        </div>
        <div className="col g-xs t-caption c-2" style={{ flex: '0 0 auto' }}>
          {(
            [
              ['小尺寸', k.score.small],
              ['独特性', k.score.unique],
              ['含义', k.score.meaning],
              ['角标兼容', k.score.badge],
            ] as [string, number][]
          ).map(([l, n]) => (
            <span key={l} className="row g-m between">
              <span>{l}</span>
              <Dots n={n} />
            </span>
          ))}
        </div>
      </div>
    </section>
  )
}

export function LogoDoc() {
  const pick = CONCEPTS.find((c) => c.key === 'phase')!
  const alt = CONCEPTS.find((c) => c.key === 'osc')!
  return (
    <Doc>
      <div className="col g-xs">
        <h1 className="t-title" style={{ margin: 0 }}>
          Logo 方案
        </h1>
        <span className="c-2" style={{ maxWidth: 860 }}>
          8 个抽象方向，参照 Linear、Anycast 这类标志：几何、单色、一刀或两刀的切割、靠负形说话。全部画在同一张 24 单位网格上，不用渐变，因此同一条路径可以用于应用图标、16 px 托盘图标、单色和高对比度。
        </span>
      </div>

      <DocSection title="并排对比" desc="上排 48 px，下排是任务栏里的 16 px 实际大小。">
        <div className="col g-s">
          {[
            [PAPER, INK],
            [INK, '#FFFFFF'],
          ].map(([bg, ink]) => (
            <div key={bg} className="row wrap" style={{ background: bg, borderRadius: 8, padding: '20px 24px', gap: 0, boxShadow: bg === PAPER ? 'inset 0 0 0 1px rgba(0,0,0,.08)' : undefined }}>
              {CONCEPTS.map((k) => (
                <div key={k.key} className="col g-m" style={{ alignItems: 'center', width: 120, padding: '4px 0' }}>
                  <Logo Mark={k.Mark} size={48} c={ink} />
                  <Logo Mark={k.Mark} size={16} c={ink} />
                  <span className="t-caption" style={{ color: ink, opacity: 0.6 }}>
                    {k.letter} · {k.zh}
                  </span>
                </div>
              ))}
            </div>
          ))}
        </div>
      </DocSection>

      <DocSection title="方案">
        <div className="row wrap" style={{ gap: 16, alignItems: 'stretch' }}>
          {CONCEPTS.map((k) => (
            <ConceptCard key={k.key} k={k} />
          ))}
        </div>
      </DocSection>

      <DocSection title="推荐" desc="已选定 E · 相位，细化后的规范见“Logo · 相位规范”。">
        <div className="row g-xl wrap start">
          <div className="col g-m" style={{ alignItems: 'flex-start' }}>
            <div className="row g-m">
              <Tile bg={INK} size={160} radius={36}>
                <Logo Mark={pick.Mark} size={96} c="#FFFFFF" />
              </Tile>
              <Tile bg={PAPER} size={160} radius={36}>
                <Logo Mark={alt.Mark} size={96} c={INK} />
              </Tile>
            </div>
            <div className="row g-l">
              <Chip tone="accent">首选 · E 相位</Chip>
              <Chip>备选 · A 振荡</Chip>
            </div>
          </div>
          <div className="col g-s" style={{ flex: '1 1 360px', maxWidth: 640 }}>
            <span>
              <span className="t-strong">E · 相位</span>
              ：一条路径、没有细节，16 px 和 512 px 看起来是同一个东西；右下角被托盘角标挖掉一块后仍然认得出。“记录 + 裁决，中间由你判断”正好对应 Quartz 现在的两半功能，又不会把产品锁死在“时钟”或“晶体”的具象上。
            </span>
            <span className="c-2">
              <span className="t-strong" style={{ color: 'var(--text-primary)' }}>
                A · 振荡
              </span>
              ：最有 Linear 的味道，16 px 下也最清楚；如果更希望一眼看出“时间”，选它。
            </span>
            <span className="c-2">C · 刻度有最好的故事，但指针落在托盘角标的位置；如果选 C，托盘需要单独的变体。</span>
          </div>
        </div>
      </DocSection>

      <DocSection title="使用规范（适用于任一方案）">
        <Table
          head={['项', '规则']}
          rows={[
            ['网格', '24 × 24，活动区 22 × 22（四周 1 单位留白）；只用直线、圆弧与 45° / 圆角，便于导出为 ICO / PNG 各尺寸。'],
            ['留白', '标志四周至少留出 ¼ 标志宽度；与文字标并排时间距为 0.36 倍标志高度。'],
            ['最小尺寸', '16 px（托盘、标题栏）。16 / 20 / 24 / 32 px 各出一张像素对齐的位图，不要直接缩放 SVG。'],
            ['颜色', '标志本身只有一种颜色：墨 #0E1014 / 白。应用图标底色三选一：墨、纸 #F5F5F3、Windows 默认蓝 #005FB8。界面内（标题栏）跟随 text.primary，不用强调色。'],
            ['文字标', 'Quartz，Segoe UI Variable Display Semibold，字距 −2%。不加粗体、不加斜体。'],
            ['托盘', '角标统一占右下 7 × 7，并在四周挖 1 px 背景色切口（见“托盘与通知”）。'],
            ['不要', '加渐变或阴影、描边化、旋转、改变各部分比例、放在照片或花纹上。'],
          ].map(([a, b]) => [<span className="t-strong">{a}</span>, <span className="c-2">{b}</span>])}
        />
      </DocSection>
    </Doc>
  )
}
