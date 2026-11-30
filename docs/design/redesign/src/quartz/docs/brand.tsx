import type { CSSProperties, ReactNode } from 'react'
import { Doc, DocSection, Table } from './common'
import { BRAND, PhaseMark, R, SLOT_BR, SLOT_TL, TrayMark, geo, lensPath, opticalGap } from '../brand'
import { Chip } from '../ui'

const { ink: INK, paper: PAPER, amethyst: AM, amethystLight: AML } = BRAND

const Tile = ({ bg, size = 128, children, radius, style }: { bg: string; size?: number; children: ReactNode; radius?: number; style?: CSSProperties }) => (
  <div
    style={{
      width: size,
      height: size,
      borderRadius: radius ?? size * 0.22,
      background: bg,
      display: 'flex',
      alignItems: 'center',
      justifyContent: 'center',
      flex: 'none',
      boxShadow: bg === PAPER || bg === '#FFFFFF' ? 'inset 0 0 0 1px rgba(0,0,0,.08)' : undefined,
      ...style,
    }}
  >
    {children}
  </div>
)
const Cap = ({ children }: { children: ReactNode }) => <span className="t-caption c-3">{children}</span>
const Panel = ({ bg, children, style }: { bg: string; children: ReactNode; style?: CSSProperties }) => (
  <div style={{ background: bg, borderRadius: 8, padding: 24, boxShadow: bg === PAPER ? 'inset 0 0 0 1px rgba(0,0,0,.08)' : undefined, ...style }}>{children}</div>
)

function Wordmark({ ink, size = 32, two }: { ink: string; size?: number; two?: string }) {
  return (
    <span className="row" style={{ gap: size * 0.34, color: ink }}>
      <PhaseMark size={size} c={ink} c2={two} />
      <span style={{ fontFamily: 'var(--font-display)', fontWeight: 600, fontSize: size * 0.84, letterSpacing: '-0.02em', lineHeight: 1 }}>Quartz</span>
    </span>
  )
}

/* ---------- Construction diagram ---------- */
function Construction() {
  const g = geo()
  const S = 15 // px per unit
  const lab = { fontSize: 0.62, fill: 'var(--text-secondary)', fontFamily: 'var(--font-small)' } as const
  return (
    <svg width={24 * S} height={24 * S} viewBox="0 0 24 24" style={{ display: 'block', background: 'var(--bg-flyout)', borderRadius: 8, border: '1px solid var(--stroke-card)' }} role="img" aria-label="构成图">
      {Array.from({ length: 25 }).map((_, i) => (
        <g key={i}>
          <line x1={i} x2={i} y1={0} y2={24} stroke="var(--stroke-divider)" strokeWidth={i % 6 === 0 ? 0.05 : 0.025} />
          <line y1={i} y2={i} x1={0} x2={24} stroke="var(--stroke-divider)" strokeWidth={i % 6 === 0 ? 0.05 : 0.025} />
        </g>
      ))}
      <rect x={1} y={1} width={22} height={22} fill="none" stroke="var(--accent-fill)" strokeWidth={0.05} strokeDasharray="0.3 0.3" />
      <g opacity={0.14}>
        <PhaseInline />
      </g>
      <line x1={2} y1={22} x2={22} y2={2} stroke="var(--text-tertiary)" strokeWidth={0.05} strokeDasharray="0.4 0.3" />
      <circle cx={g.c1[0]} cy={g.c1[1]} r={R} fill="none" stroke="var(--text-primary)" strokeWidth={0.07} />
      <circle cx={g.c2[0]} cy={g.c2[1]} r={R} fill="none" stroke="var(--text-primary)" strokeWidth={0.07} />
      <path d={lensPath(g)} fill="var(--accent-fill)" fillOpacity={0.14} stroke="var(--accent-fill)" strokeWidth={0.07} />
      <line x1={g.c1[0]} y1={g.c1[1]} x2={g.c2[0]} y2={g.c2[1]} stroke="var(--accent-fill)" strokeWidth={0.08} />
      <line x1={g.c1[0]} y1={g.c1[1]} x2={g.c1[0] - R} y2={g.c1[1]} stroke="var(--text-secondary)" strokeWidth={0.06} />
      {[g.c1, g.c2].map((c, i) => (
        <circle key={i} cx={c[0]} cy={c[1]} r={0.22} fill="var(--accent-fill)" />
      ))}
      {[g.p1, g.p2].map((p, i) => (
        <circle key={i} cx={p[0]} cy={p[1]} r={0.18} fill="var(--text-primary)" />
      ))}
      <text x={g.c1[0] - 5.6} y={g.c1[1] - 0.35} {...lab}>
        r = 7.5
      </text>
      <text x={12.4} y={11.6} {...lab} fill="var(--accent-text)">
        d = r
      </text>
      <text x={g.c1[0] - 0.6} y={g.c1[1] + 1.1} {...lab}>
        C₁ 记录
      </text>
      <text x={g.c2[0] - 0.6} y={g.c2[1] - 0.6} {...lab}>
        C₂ 裁决
      </text>
      <text x={g.p1[0] + 0.4} y={g.p1[1] + 0.6} {...lab}>
        P₁
      </text>
      <text x={g.p2[0] - 1.3} y={g.p2[1] - 0.3} {...lab}>
        P₂
      </text>
      <text x={18.6} y={4.4} {...lab}>
        45°
      </text>
      <text x={1.2} y={0.8} {...lab} fill="var(--accent-text)">
        活动区 22 × 22
      </text>
    </svg>
  )
}
/** Same geometry inline (for use inside another <svg>). */
function PhaseInline() {
  const g = geo()
  return (
    <>
      <path d={`M${g.p2[0]} ${g.p2[1]}A${R} ${R} 0 1 0 ${g.p1[0]} ${g.p1[1]}A${R} ${R} 0 0 1 ${g.p2[0]} ${g.p2[1]}Z`} fill="var(--text-primary)" />
      <path d={`M${g.p1[0]} ${g.p1[1]}A${R} ${R} 0 1 0 ${g.p2[0]} ${g.p2[1]}A${R} ${R} 0 0 1 ${g.p1[0]} ${g.p1[1]}Z`} fill="var(--text-primary)" />
    </>
  )
}

function PixelPreview({ px, gap }: { px: number; gap: number }) {
  const S = 160
  return (
    <div style={{ position: 'relative', width: S, height: S, background: PAPER, borderRadius: 6, overflow: 'hidden', boxShadow: 'inset 0 0 0 1px rgba(0,0,0,.08)' }}>
      <PhaseMark size={S} c={INK} gap={gap} />
      <svg width={S} height={S} viewBox={`0 0 ${px} ${px}`} style={{ position: 'absolute', inset: 0 }} aria-hidden>
        {Array.from({ length: px + 1 }).map((_, i) => (
          <g key={i}>
            <line x1={i} x2={i} y1={0} y2={px} stroke="#7A5CFA" strokeOpacity={0.35} strokeWidth={px / S} />
            <line y1={i} y2={i} x1={0} x2={px} stroke="#7A5CFA" strokeOpacity={0.35} strokeWidth={px / S} />
          </g>
        ))}
      </svg>
    </div>
  )
}

/* ---------- Taskbar mock ---------- */
function Taskbar({ dark }: { dark?: boolean }) {
  const bg = dark ? '#1C1C1C' : '#EEEEEE'
  const fg = dark ? '#FFFFFF' : INK
  const ph = dark ? '#3A3A3A' : '#D2D2D6'
  return (
    <div className="row" style={{ background: bg, height: 48, borderRadius: 8, padding: '0 16px', gap: 6, justifyContent: 'center', position: 'relative' }}>
      {[0, 1, 2].map((i) => (
        <span key={i} style={{ width: 40, height: 40, display: 'flex', alignItems: 'center', justifyContent: 'center' }}>
          <i style={{ width: 24, height: 24, borderRadius: 6, background: ph }} />
        </span>
      ))}
      <span style={{ width: 40, height: 40, display: 'flex', alignItems: 'center', justifyContent: 'center', borderRadius: 4, background: dark ? '#FFFFFF14' : '#FFFFFFB3', position: 'relative' }}>
        <PhaseMark size={24} c={fg} c2={dark ? AML : AM} />
        <i style={{ position: 'absolute', bottom: 2, width: 16, height: 3, borderRadius: 2, background: dark ? '#60CDFF' : '#005FB8' }} />
      </span>
      {[0, 1].map((i) => (
        <span key={i} style={{ width: 40, height: 40, display: 'flex', alignItems: 'center', justifyContent: 'center' }}>
          <i style={{ width: 24, height: 24, borderRadius: 6, background: ph }} />
        </span>
      ))}
      <span className="row g-s" style={{ position: 'absolute', right: 16, color: fg, fontSize: 12 }}>
        <TrayMark size={16} ink={fg} badge="focus" />
        <span style={{ opacity: 0.8 }}>21:16</span>
      </span>
    </div>
  )
}

export function BrandDoc() {
  return (
    <Doc>
      {/* Hero */}
      <div className="row g-xxl wrap" style={{ alignItems: 'center' }}>
        <Tile bg={INK} size={200}>
          <PhaseMark size={124} c="#FFFFFF" c2={AML} />
        </Tile>
        <div className="col g-s" style={{ flex: '1 1 360px', maxWidth: 640 }}>
          <span className="row g-s">
            <Chip tone="accent">已选定</Chip>
            <span className="t-caption c-3">E · 相位 Phase · v1.0</span>
          </span>
          <h1 className="t-title" style={{ margin: 0 }}>
            Logo · 相位
          </h1>
          <span className="c-2">
            两个等大的圆，各自经过对方的圆心（vesica piscis），沿 45° 错开；重叠的透镜被挖空。左下的圆是“记录”，右上的圆是“裁决”，挖空的透镜是两者之间由你判断的空间——Quartz 只记录与提醒，判断永远留给你。
          </span>
        </div>
      </div>

      <DocSection title="1 · 构成" desc="全部尺寸以 24 单位网格表示；一个参数（r）决定整个标志。">
        <div className="row g-xxl wrap start">
          <Construction />
          <div style={{ flex: '1 1 320px', maxWidth: 560 }}>
            <Table
              head={['参数', '值', '说明']}
              rows={[
                ['半径 r', '7.5', '两圆等大'],
                ['圆心距 d', '= r', '每个圆都经过另一个圆的圆心；透镜张角恰为 120°，比例最稳定'],
                ['方向', '45°，左下 → 右上', '向右上 = 向前；左上与右下天然留空，成为托盘的两个状态位'],
                ['中心', '(12, 12)', '透镜中心与画布中心重合'],
                ['外廓', '1.85 – 22.15', '比 22 × 22 活动区各超出 0.15，作为圆形的视觉补偿'],
                ['挖空', '透镜 + 通道 g', '通道把两个月牙彻底分开，尖端变钝，小尺寸不糊'],
              ].map((r) => r.map((c, i) => (i === 0 ? <span className="t-strong">{c}</span> : i === 1 ? <span className="t-mono t-caption">{c}</span> : <span className="t-caption c-2">{c}</span>)))}
            />
          </div>
        </div>
      </DocSection>

      <DocSection title="2 · 光学尺寸" desc="和 Segoe UI Variable 的思路一样：标志越小，挖空通道越宽，保证两个月牙在像素上仍然分开。">
        <div className="row g-xl wrap start">
          {[
            ['Small', '≤ 16 px', 1.8, 16],
            ['Text', '20 – 32 px', 1.2, 24],
            ['Display', '≥ 48 px', 0.8, 64],
          ].map(([n, range, g, px]) => (
            <div key={n as string} className="col g-s">
              <div className="row g-s base">
                <span className="t-strong">{n}</span>
                <Cap>
                  {range} · g = {g as number}
                </Cap>
              </div>
              <div className="row g-l" style={{ alignItems: 'flex-end' }}>
                <Tile bg={PAPER} size={160} radius={8}>
                  <PhaseMark size={120} c={INK} gap={g as number} />
                </Tile>
                <div className="col g-s" style={{ alignItems: 'center' }}>
                  <PhaseMark size={px as number} c={INK} gap={g as number} />
                  <Cap>{px as number} px 实际</Cap>
                </div>
              </div>
            </div>
          ))}
        </div>
        <div className="row g-xl wrap start">
          <div className="col g-s">
            <Cap>16 px · 像素网格（Small，g = 1.8）</Cap>
            <PixelPreview px={16} gap={1.8} />
          </div>
          <div className="col g-s">
            <Cap>20 px · 像素网格（Text，g = 1.2）</Cap>
            <PixelPreview px={20} gap={1.2} />
          </div>
          <div className="col g-s" style={{ flex: '1 1 280px', maxWidth: 480 }}>
            <Cap>交付</Cap>
            <span className="c-2 t-caption">
              16 / 20 / 24 / 32 px 各出一张在像素网格上手工微调的位图（打包进 .ico），48 px 以上直接由 SVG 生成。微调时允许把圆心挪动 ≤ 0.25 px 以对齐像素，但通道宽度不得小于 1 px。
            </span>
          </div>
        </div>
      </DocSection>

      <DocSection title="3 · 配色" desc="标志本身只有两种状态：单色（默认），或双色（仅用于应用图标、安装程序、网站）。界面内永远单色，跟随 text.primary。">
        <div className="row g-m wrap" style={{ alignItems: 'stretch' }}>
          {[
            ['墨 Ink', INK, '主色：单色标志、深色图标底', '#FFFFFF'],
            ['石墨 Graphite', BRAND.graphite, '深色辅助面、文字标在深底的次级文字', '#FFFFFF'],
            ['雾 Mist', BRAND.mist, '浅色辅助面、分隔', INK],
            ['纸 Paper', PAPER, '浅色图标底、文档底', INK],
            ['紫晶 Amethyst', AM, '品牌色（浅底）。双色标志的“裁决”月牙', '#FFFFFF'],
            ['浅紫晶', AML, '品牌色（深底）', INK],
          ].map(([n, hex, use, fg]) => (
            <div key={hex} className="col" style={{ width: 180, borderRadius: 8, overflow: 'hidden', border: '1px solid var(--stroke-card)', background: 'var(--fill-card)' }}>
              <div style={{ height: 96, background: hex, color: fg, padding: 12, display: 'flex', alignItems: 'flex-end' }}>
                <PhaseMark size={28} c={fg} />
              </div>
              <div className="col g-xxs" style={{ padding: 12 }}>
                <span className="t-strong">{n}</span>
                <span className="t-mono t-caption">{hex}</span>
                <span className="t-caption c-2">{use}</span>
              </div>
            </div>
          ))}
        </div>
        <Table
          head={['规则', '说明']}
          rows={[
            ['为什么是紫晶', '紫晶就是紫色的石英，名字自带故事；冷静、不带“好 / 坏”暗示，又与 Windows 默认强调色（蓝）明显区分，不会被误认为可点击。'],
            ['双色分工', '左下“记录”用墨或白（主），右上“裁决”用紫晶（辅）。两色不得互换，也不得两个都用紫晶。'],
            ['界面内', '标题栏、连接页、故障页、托盘、通知一律单色，跟随系统主题；紫晶不进入界面，避免与分类色（cat.1 学习，紫）混淆。'],
            ['对比度', '白 / 墨 21:1 以上；浅紫晶 #B4A2FF 在墨上 8.6:1；紫晶 #7A5CFA 在纸上 4.1:1（图形元素要求 3:1）。'],
          ].map(([a, b]) => [<span className="t-strong">{a}</span>, <span className="c-2">{b}</span>])}
        />
        <div className="col g-s">
          <Cap>备选品牌色（同为石英变种，如需更换只改这一处）</Cap>
          <div className="row g-l wrap">
            {[
              ['紫晶 Amethyst · 推荐', AM, AML],
              ['粉晶 Rose quartz', BRAND.rose, BRAND.roseLight],
              ['黄水晶 Citrine', BRAND.citrine, BRAND.citrineLight],
            ].map(([n, onLight, onDark]) => (
              <div key={n} className="col g-s">
                <div className="row g-s">
                  <Tile bg={INK} size={88}>
                    <PhaseMark size={54} c="#FFFFFF" c2={onDark} />
                  </Tile>
                  <Tile bg={PAPER} size={88}>
                    <PhaseMark size={54} c={INK} c2={onLight} />
                  </Tile>
                </div>
                <span className="t-caption">{n}</span>
              </div>
            ))}
          </div>
        </div>
      </DocSection>

      <DocSection title="4 · 应用图标" desc="Windows 11 同时需要“带底板”（商店、安装程序、关于页）与“无底板”（任务栏、开始菜单、Alt+Tab）两套。">
        <div className="row g-l wrap" style={{ alignItems: 'flex-end' }}>
          {[
            ['主图标 · 墨底双色', INK, '#FFFFFF', AML],
            ['纸底双色', PAPER, INK, AM],
            ['墨底单色', INK, '#FFFFFF', undefined],
            ['紫晶底单色', AM, '#FFFFFF', undefined],
          ].map(([n, bg, c, c2], i) => (
            <div key={n} className="col g-s">
              <Tile bg={bg as string} size={i === 0 ? 160 : 120}>
                <PhaseMark size={i === 0 ? 100 : 76} c={c as string} c2={c2} />
              </Tile>
              <Cap>{n}</Cap>
            </div>
          ))}
        </div>
        <div className="row g-l wrap start">
          {[
            [PAPER, INK, AM, '无底板 · 浅色主题（altform-lightunplated）'],
            ['#202020', '#FFFFFF', AML, '无底板 · 深色主题（altform-unplated）'],
          ].map(([bg, c, c2, n]) => (
            <div key={n} className="col g-s" style={{ flex: '1 1 420px' }}>
              <Panel bg={bg} style={{ display: 'flex', gap: 28, alignItems: 'flex-end', flexWrap: 'wrap' }}>
                {[16, 24, 32, 48, 96].map((s) => (
                  <div key={s} className="col g-s" style={{ alignItems: 'center' }}>
                    <PhaseMark size={s} c={c} c2={c2} />
                    <span style={{ fontSize: 11, color: c, opacity: 0.55 }}>{s}</span>
                  </div>
                ))}
              </Panel>
              <Cap>{n}</Cap>
            </div>
          ))}
        </div>
        <div className="col g-s">
          <Cap>任务栏（中间为运行中的 Quartz；右侧托盘 16 px，带“专注中”角标）</Cap>
          <Taskbar />
          <Taskbar dark />
        </div>
      </DocSection>

      <DocSection title="5 · 托盘与状态位" desc="标志沿对角线排布，左上与右下的空白成为两个固定状态位，任何状态组合都不会互相遮挡。完整矩阵见“托盘与通知”。">
        <div className="row g-xxl wrap start">
          <div style={{ position: 'relative', width: 200, height: 200 }}>
            <Tile bg={PAPER} size={200} radius={12}>
              <TrayMark size={168} ink={INK} base="privacy" badge="pending" />
            </Tile>
            <svg width={200} height={200} viewBox="-1.43 -1.43 28.57 28.57" style={{ position: 'absolute', inset: 0 }} aria-hidden>
              <circle cx={SLOT_TL[0]} cy={SLOT_TL[1]} r={4.6} fill="none" stroke={AM} strokeWidth={0.12} strokeDasharray="0.5 0.4" />
              <circle cx={SLOT_BR[0]} cy={SLOT_BR[1]} r={4.8} fill="none" stroke={AM} strokeWidth={0.12} strokeDasharray="0.5 0.4" />
            </svg>
          </div>
          <div style={{ flex: '1 1 360px', maxWidth: 560 }}>
            <Table
              head={['状态位', '内容']}
              rows={[
                ['左上 · 系统', '隐私模式 = 遮挡条（像被涂黑的一行字）；异常 = 警告三角（彩色系统中为琥珀色）。两者互斥，异常优先。'],
                ['右下 · 自控', '专注中 = 实心圆点；预约中 = 空心圆环；待裁决 = 空心菱形。'],
                ['整体', '已暂停 = 标志变为空心轮廓（不只是变灰）。'],
                ['切口', '每个状态位从标志上挖出半径 4.6–4.8 的圆，留出 1 单位通道。'],
              ].map(([a, b]) => [<span className="t-strong">{a}</span>, <span className="t-caption c-2">{b}</span>])}
            />
          </div>
        </div>
        <div className="row g-l wrap">
          {(
            [
              ['rec', 'none', '正在记录'],
              ['paused', 'none', '已暂停'],
              ['privacy', 'none', '隐私'],
              ['error', 'none', '异常'],
              ['rec', 'focus', '专注中'],
              ['rec', 'reserved', '预约中'],
              ['rec', 'pending', '待裁决'],
              ['error', 'pending', '异常 + 待裁决'],
            ] as const
          ).map(([b, bd, n]) => (
            <div key={n} className="col g-s" style={{ alignItems: 'center', width: 96 }}>
              <div className="row g-s" style={{ padding: 10, borderRadius: 6, background: '#202020' }}>
                <TrayMark size={32} ink="#FFFFFF" base={b} badge={bd} />
                <TrayMark size={16} ink="#FFFFFF" base={b} badge={bd} />
              </div>
              <Cap>{n}</Cap>
            </div>
          ))}
        </div>
      </DocSection>

      <DocSection title="6 · 组合与留白">
        <div className="row g-l wrap">
          <Panel bg={PAPER} style={{ flex: '1 1 420px', display: 'flex', flexDirection: 'column', gap: 28 }}>
            <Wordmark ink={INK} size={40} two={AM} />
            <Wordmark ink={INK} size={24} />
            <div className="col g-s" style={{ alignItems: 'flex-start' }}>
              <PhaseMark size={56} c={INK} c2={AM} />
              <span style={{ fontFamily: 'var(--font-display)', fontWeight: 600, fontSize: 30, letterSpacing: '-0.02em', color: INK }}>Quartz</span>
            </div>
          </Panel>
          <Panel bg={INK} style={{ flex: '1 1 420px', display: 'flex', flexDirection: 'column', gap: 28 }}>
            <Wordmark ink="#FFFFFF" size={40} two={AML} />
            <Wordmark ink="#FFFFFF" size={24} />
            <div className="col g-s" style={{ alignItems: 'flex-start' }}>
              <PhaseMark size={56} c="#FFFFFF" c2={AML} />
              <span style={{ fontFamily: 'var(--font-display)', fontWeight: 600, fontSize: 30, letterSpacing: '-0.02em', color: '#FFFFFF' }}>Quartz</span>
            </div>
          </Panel>
        </div>
        <div className="row g-xxl wrap start">
          <div style={{ position: 'relative', padding: 30, border: '1px dashed var(--accent-fill)', borderRadius: 4 }}>
            <div style={{ outline: '1px solid var(--stroke-control-strong)' }}>
              <Wordmark ink="var(--text-primary)" size={60} />
            </div>
            <span className="t-caption c-accent" style={{ position: 'absolute', top: 6, left: 8 }}>
              x = ½ 标志高度
            </span>
          </div>
          <div style={{ flex: '1 1 320px', maxWidth: 560 }}>
            <Table
              head={['项', '规则']}
              rows={[
                ['留白', '四周至少 x = ½ 标志高度；任何文字、边框、其他标志不得进入。'],
                ['横排', '标志与文字标间距 0.34 × 标志高度；文字标字号 0.84 × 标志高度，光学居中对齐。'],
                ['竖排', '标志在上，左对齐；间距 0.2 × 标志高度。仅用于方形位置（启动画面、社交头像）。'],
                ['文字标', 'Quartz · Segoe UI Variable Display Semibold · 字距 −2%。不加粗、不倾斜、不全大写。'],
                ['最小尺寸', '标志 16 px；横排组合 80 px 宽。'],
              ].map(([a, b]) => [<span className="t-strong">{a}</span>, <span className="t-caption c-2">{b}</span>])}
            />
          </div>
        </div>
      </DocSection>

      <DocSection title="7 · 动效" desc="只有一次性的出场：连接成功时，一个整圆在 250 ms 内裂成两半。不循环；系统“减少动画”时直接显示最终帧。">
        <div className="row g-l wrap" style={{ alignItems: 'flex-end' }}>
          {[
            [0, '0 ms'],
            [0.35, '80 ms'],
            [0.7, '170 ms'],
            [1, '250 ms'],
          ].map(([t, ms]) => (
            <div key={ms} className="col g-s" style={{ alignItems: 'center' }}>
              <Tile bg={PAPER} size={120} radius={12}>
                <PhaseMark size={80} c={INK} t={t as number} gap={0.8} />
              </Tile>
              <Cap>
                {ms} · d = {t as number}r
              </Cap>
            </div>
          ))}
          <div className="col g-xs" style={{ flex: '1 1 220px', maxWidth: 360 }}>
            <span className="t-caption c-2">曲线 cubic-bezier(0, 0, 0, 1)（--ease-standard），时长 --motion-slide 250 ms。只在“正在连接…”成功、进入主界面的那一刻播放。</span>
          </div>
        </div>
      </DocSection>

      <DocSection title="8 · 使用中的样子">
        <div className="row g-l wrap start">
          <div className="col g-s" style={{ flex: '1 1 380px' }}>
            <Cap>标题栏 16 px · 单色，跟随主题</Cap>
            {[
              ['#F3F3F3', INK],
              ['#202020', '#FFFFFF'],
            ].map(([bg, fg]) => (
              <div key={bg} className="row g-m" style={{ background: bg, height: 32, padding: '0 16px', borderRadius: 6, color: fg, fontSize: 12 }}>
                <PhaseMark size={16} c={fg} />
                <span>Quartz</span>
                <span style={{ marginLeft: 'auto', opacity: 0.7, letterSpacing: 18 }}>– ▢ ✕</span>
              </div>
            ))}
          </div>
          <div className="col g-s">
            <Cap>正在连接（48 px）</Cap>
            <div className="col g-m" style={{ width: 260, height: 150, background: 'var(--bg-base)', border: '1px solid var(--stroke-card)', borderRadius: 8, alignItems: 'center', justifyContent: 'center' }}>
              <PhaseMark size={48} c="var(--text-primary)" />
              <span className="t-caption c-2">正在连接 Quartz 核心…</span>
            </div>
          </div>
          <div className="col g-s">
            <Cap>安装程序横幅</Cap>
            <div className="col g-m" style={{ width: 360, height: 150, background: INK, borderRadius: 8, padding: 24, justifyContent: 'space-between' }}>
              <Wordmark ink="#FFFFFF" size={30} two={AML} />
              <span style={{ color: '#FFFFFFB0', fontSize: 13 }}>本地时间追踪 · 所有记录只保存在这台电脑</span>
            </div>
          </div>
          <div className="col g-s">
            <Cap>通知来源行</Cap>
            <div className="row g-s t-caption c-2" style={{ width: 300, padding: 12, background: 'var(--bg-flyout)', border: '1px solid var(--stroke-surface)', borderRadius: 8 }}>
              <PhaseMark size={16} c="var(--text-primary)" />
              Quartz · 深度工作：有一项记录待裁决
            </div>
          </div>
        </div>
      </DocSection>

      <DocSection title="9 · 不要">
        <svg width={0} height={0} style={{ position: 'absolute' }} aria-hidden>
          <defs>
            <linearGradient id="brand-dont-grad" x1="0" y1="0" x2="1" y2="1">
              <stop offset="0" stopColor="#7A5CFA" />
              <stop offset="1" stopColor="#22C1EE" />
            </linearGradient>
          </defs>
        </svg>
        <div className="row g-l wrap" style={{ alignItems: 'flex-start' }}>
          {(
            [
              ['旋转（方向即含义：向右上）', <div style={{ transform: 'rotate(90deg)' }}><PhaseMark size={64} c={INK} /></div>],
              ['改变圆心距', <PhaseMark size={64} c={INK} t={0.55} />],
              ['拉伸', <div style={{ transform: 'scaleX(1.35)' }}><PhaseMark size={64} c={INK} /></div>],
              ['渐变填充', <PhaseMark size={64} c="url(#brand-dont-grad)" />],
              ['用分类色着色', <PhaseMark size={64} c="#002D9C" c2="#8A3800" />],
              ['两色互换 / 双紫', <PhaseMark size={64} c={AM} c2={INK} />],
              ['描边化', <PhaseMark size={64} c={INK} outline />],
              ['加阴影', <div style={{ filter: 'drop-shadow(0 6px 8px rgba(0,0,0,.35))' }}><PhaseMark size={64} c={INK} /></div>],
              ['填满挖空', <PhaseMark size={64} c={INK} gap={0} t={0} />],
            ] as [string, ReactNode][]
          ).map(([n, el]) => (
            <div key={n} className="col g-s" style={{ width: 150 }}>
              <Tile bg={PAPER} size={150} radius={8} style={{ position: 'relative' }}>
                {el}
                <span style={{ position: 'absolute', top: 8, right: 10, fontSize: 14, color: '#00000066' }}>✕</span>
              </Tile>
              <span className="t-caption c-2">{n}</span>
            </div>
          ))}
        </div>
        <span className="t-caption c-3">“描边化”只允许用于托盘的“已暂停”状态。</span>
      </DocSection>

      <DocSection title="交付清单">
        <Table
          head={['文件', '内容']}
          rows={[
            ['quartz-mark.svg', '单色标志，currentColor；参数 r = 7.5、d = r、g 按光学尺寸'],
            ['quartz-mark-duo.svg', '双色（墨 / 白 + 紫晶），浅深两版'],
            ['quartz.ico', '16 / 20 / 24 / 32 / 48 / 256，前四个为手工微调位图'],
            ['Square44x44Logo.*.png', '无底板：targetsize-16…256 + altform-unplated / altform-lightunplated'],
            ['StoreLogo / Square150x150', '墨底双色带底板'],
            ['tray-*.ico', '8 种托盘状态 × 浅 / 深任务栏 × 16 / 20 / 24 / 32'],
            ['quartz-lockup-*.svg', '横排、竖排；墨、白'],
          ].map(([a, b]) => [<span className="t-mono t-caption">{a}</span>, <span className="t-caption c-2">{b}</span>])}
        />
      </DocSection>
    </Doc>
  )
}
