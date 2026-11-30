import { useEffect, useRef, useState, type ReactNode } from 'react'
import { CATS, SEGMENTS, appByKey, fmtDur, hm, type CatKey, type Seg } from './data'
import { AppIcon, CatDot, CatFill, cx } from './ui'
import { useEnv, useT } from './ctx'

export function useWidth<T extends HTMLElement>(initial = 600) {
  const ref = useRef<T>(null)
  const [w, setW] = useState(initial)
  useEffect(() => {
    if (!ref.current) return
    const ro = new ResizeObserver((e) => setW(e[0].contentRect.width))
    ro.observe(ref.current)
    return () => ro.disconnect()
  }, [])
  return [ref, w] as const
}

/* ---------- 100% category bar + legend ---------- */
export function CategoryBar({ data, total }: { data: [CatKey, number][]; total?: number }) {
  const sum = total ?? data.reduce((a, [, v]) => a + v, 0)
  return (
    <div className="q-catbar" role="img" aria-label="分类占比">
      {data.map(([k, v]) => (
        <CatFill key={k} cat={k} style={{ flex: `${v / sum} 1 0`, minWidth: 2 }} />
      ))}
    </div>
  )
}
export function Legend({ data, showValue = true }: { data: [CatKey, number][]; showValue?: boolean }) {
  const { lang } = useEnv()
  const t = useT()
  return (
    <div className="q-legend">
      {data.map(([k, v]) => (
        <span key={k} className="q-legend__item">
          <CatDot cat={k} size={10} />
          <span>{t(CATS[k].zh, CATS[k].en)}</span>
          {showValue && <span className="c-2 num">{fmtDur(v, lang)}</span>}
        </span>
      ))}
    </div>
  )
}

/* ---------- Ranking bar ---------- */
export function RankBar({ split, max }: { split: [CatKey, number][]; max: number }) {
  const total = split.reduce((a, [, v]) => a + v, 0)
  return (
    <span className="q-rank-track">
      <span className="q-rank-bar" style={{ width: `${(total / max) * 100}%`, minWidth: 4 }}>
        {split.map(([k, v]) => (
          <CatFill key={k} cat={k} style={{ flex: `${v} 1 0`, minWidth: 2 }} />
        ))}
      </span>
    </span>
  )
}

/* ---------- Stacked bars (generic) ---------- */
export function StackedBars(p: {
  bars: { segs: [CatKey, number][]; future?: boolean; empty?: boolean; dim?: boolean }[]
  max: number
  ticks: { v: number; label: string }[]
  xlabels: ReactNode[]
  height?: number
  ariaLabel: string
  /** Cap bar width; bars stay centred in equal slots so x labels line up. */
  maxBar?: number
}) {
  const h = p.height ?? 160
  return (
    <div className="col" role="img" aria-label={p.ariaLabel}>
      <div className="q-chart" style={{ height: h }}>
        <div className="q-chart__axis t-caption num" style={{ position: 'relative', width: 44 }}>
          {p.ticks.map((tk) => (
            <span key={tk.v} style={{ position: 'absolute', right: 8, bottom: `calc(${(tk.v / p.max) * 100}% - 8px)` }}>
              {tk.label}
            </span>
          ))}
        </div>
        <div className="q-chart__plot">
          {p.ticks.map((tk) => (
            <i key={tk.v} className="q-chart__grid" style={{ bottom: `${(tk.v / p.max) * 100}%` }} />
          ))}
          <div className="q-bars">
            {p.bars.map((b, i) => (
              <div key={i} className={cx('q-bar', b.future && 'is-future')} style={{ opacity: b.dim ? 0.45 : 1, maxWidth: p.maxBar, margin: p.maxBar ? '0 auto' : undefined }}>
                {b.future ? (
                  <i className="q-bar__placeholder" style={{ height: '100%' }} />
                ) : (
                  b.segs.map(([k, v], j) => <CatFill key={j} cat={k} style={{ height: `calc(${(v / p.max) * 100}% - 1px)`, minHeight: 1 }} />)
                )}
              </div>
            ))}
          </div>
        </div>
      </div>
      <div className="row">
        <span style={{ width: 44, flex: 'none' }} />
        <div className="q-chart__xlabels t-caption grow">
          {p.xlabels.map((l, i) => (
            <span key={i}>{l}</span>
          ))}
        </div>
      </div>
    </div>
  )
}

/* ---------- Line chart: focus (solid) vs distraction (dashed); neutral ink, no judgement colours ---------- */
export function LineChart(p: { series: { name: string; values: (number | null)[]; dashed?: boolean; marker: 'circle' | 'square' }[]; xlabels: ReactNode[]; height?: number }) {
  const [ref, w] = useWidth<HTMLDivElement>()
  const h = p.height ?? 160
  const n = p.series[0].values.length
  const x = (i: number) => (w / n) * (i + 0.5)
  const y = (v: number) => h - (v / 100) * h
  return (
    <div className="col" role="img" aria-label={p.series.map((s) => s.name).join(' / ')}>
      <div className="q-chart" style={{ height: h }}>
        <div className="q-chart__axis t-caption num" style={{ position: 'relative', width: 44 }}>
          {[0, 50, 100].map((v) => (
            <span key={v} style={{ position: 'absolute', right: 8, bottom: `calc(${v}% - 8px)` }}>
              {v}%
            </span>
          ))}
        </div>
        <div className="q-chart__plot" ref={ref}>
          {[0, 50, 100].map((v) => (
            <i key={v} className="q-chart__grid" style={{ bottom: `${v}%` }} />
          ))}
          <svg width={w} height={h} style={{ position: 'absolute', inset: 0, overflow: 'visible' }}>
            {p.series.map((s, si) => {
              const color = si === 0 ? 'var(--text-primary)' : 'var(--text-secondary)'
              // Break the line where data is missing
              const runs: [number, number][][] = []
              let cur: [number, number][] = []
              s.values.forEach((v, i) => {
                if (v === null) {
                  if (cur.length) runs.push(cur)
                  cur = []
                } else cur.push([x(i), y(v)])
              })
              if (cur.length) runs.push(cur)
              return (
                <g key={si}>
                  {runs.map((r, ri) => (
                    <polyline key={ri} points={r.map((pt) => pt.join(',')).join(' ')} fill="none" stroke={color} strokeWidth={2} strokeDasharray={s.dashed ? '5 4' : undefined} strokeLinejoin="round" />
                  ))}
                  {s.values.map((v, i) =>
                    v === null ? null : s.marker === 'circle' ? (
                      <circle key={i} cx={x(i)} cy={y(v)} r={4} fill="var(--bg-base)" stroke={color} strokeWidth={2} />
                    ) : (
                      <rect key={i} x={x(i) - 3.5} y={y(v) - 3.5} width={7} height={7} fill="var(--bg-base)" stroke={color} strokeWidth={2} />
                    ),
                  )}
                </g>
              )
            })}
          </svg>
        </div>
      </div>
      <div className="row">
        <span style={{ width: 44, flex: 'none' }} />
        <div className="q-chart__xlabels t-caption grow">
          {p.xlabels.map((l, i) => (
            <span key={i}>{l}</span>
          ))}
        </div>
      </div>
    </div>
  )
}

export function LineLegend({ items }: { items: { name: string; dashed?: boolean; marker: 'circle' | 'square' }[] }) {
  return (
    <div className="q-legend">
      {items.map((it, i) => (
        <span key={i} className="q-legend__item">
          <svg width={28} height={10}>
            <line x1={0} x2={28} y1={5} y2={5} stroke={i === 0 ? 'var(--text-primary)' : 'var(--text-secondary)'} strokeWidth={2} strokeDasharray={it.dashed ? '5 4' : undefined} />
            {it.marker === 'circle' ? (
              <circle cx={14} cy={5} r={3.5} fill="var(--bg-base)" stroke={i === 0 ? 'var(--text-primary)' : 'var(--text-secondary)'} strokeWidth={2} />
            ) : (
              <rect x={11} y={2} width={6} height={6} fill="var(--bg-base)" stroke="var(--text-secondary)" strokeWidth={2} />
            )}
          </svg>
          {it.name}
        </span>
      ))}
    </div>
  )
}

/* ---------- 7-day mini bars (panel) ---------- */
export function MiniBars({ values, cat, labels, todayIdx }: { values: number[]; cat: CatKey; labels: string[]; todayIdx: number }) {
  const max = Math.max(...values, 1)
  return (
    <div className="col g-xs" role="img" aria-label="近 7 天">
      <div className="row stretch" style={{ height: 56, gap: 4, alignItems: 'flex-end', borderBottom: '1px solid var(--stroke-divider)' }}>
        {values.map((v, i) => (
          <div key={i} className="col grow" style={{ height: '100%', justifyContent: 'flex-end' }}>
            {v > 0 ? (
              <CatFill cat={cat} style={{ height: `${(v / max) * 100}%`, borderRadius: '2px 2px 0 0', opacity: i === todayIdx ? 1 : 0.55 }} />
            ) : (
              <i style={{ height: 1 }} />
            )}
          </div>
        ))}
      </div>
      <div className="row t-caption c-3" style={{ gap: 4 }}>
        {labels.map((l, i) => (
          <span key={i} className="grow" style={{ textAlign: 'center', color: i === todayIdx ? 'var(--text-primary)' : undefined }}>
            {l}
          </span>
        ))}
      </div>
    </div>
  )
}

/* ---------- Timeline ---------- */
const LANES = ['vscode', 'edge', 'feishu', 'wechat', 'terminal']

function mergeByCat(segs: Seg[]): Seg[] {
  const out: Seg[] = []
  for (const s of segs) {
    const last = out[out.length - 1]
    if (last && last.cat === s.cat && last.state === s.state && last.e === s.s && s.state !== 'gap' && s.state !== 'off' && !s.clock) last.e = s.e
    else out.push({ ...s })
  }
  return out
}

export interface TimelineProps {
  range?: [number, number]
  lanes?: boolean
  hoverIdx?: number
  selection?: [number, number]
  tooltip?: boolean
  menuAt?: number
  menu?: ReactNode
  empty?: boolean
}

export function Timeline(p: TimelineProps) {
  const { lang, ts } = useEnv()
  const t = useT()
  const [r0, r1] = p.range ?? [8 * 60 + 45, 17 * 60 + 15]
  const span = r1 - r0
  const [ref, trackW] = useWidth<HTMLDivElement>(700)
  const iconOnly = trackW < 360 * ts
  const labelW = iconOnly ? 20 : Math.round(132 * Math.min(ts, 1.5))
  const pct = (m: number) => ((m - r0) / span) * 100
  const main = mergeByCat(SEGMENTS)
  const hours: number[] = []
  const step = trackW / ts < 420 ? 120 : 60
  for (let m = Math.ceil(r0 / 60) * 60; m <= r1; m += step) hours.push(m)

  const renderSeg = (s: Seg, i: number, isMain: boolean) => {
    const wpx = ((s.e - s.s) / span) * trackW
    const narrow = wpx < 4
    const style = { left: `${pct(s.s)}%`, width: narrow ? 3 : `calc(${((s.e - s.s) / span) * 100}% - 1px)` }
    const hovered = isMain && p.hoverIdx === i
    if (s.state === 'off')
      return (
        <i key={i} className="q-tl__seg is-off t-caption" style={style} title={s.gapLabel}>
          {isMain && wpx > 48 && <span className="c-2" style={{ position: 'absolute', left: 6, top: '50%', transform: 'translateY(-50%)' }}>{t(s.gapLabel ?? '', s.gapLabelEn)}</span>}
        </i>
      )
    if (s.state === 'gap')
      return (
        <i key={i} className={cx('q-tl__seg is-gap t-caption', narrow && 'is-narrow')} style={style}>
          {isMain && wpx > 64 && s.gapLabel ? t(s.gapLabel, s.gapLabelEn) : null}
        </i>
      )
    return <CatFill key={i} cat={s.cat} idle={s.state === 'idle'} className={cx('q-tl__seg', narrow && 'is-narrow', s.clock && 'is-clock', hovered && 'is-hovered')} style={style} />
  }

  // Tooltip describes the underlying app segment, not the category-merged block.
  const hoveredMain = p.hoverIdx !== undefined ? main[p.hoverIdx] : undefined
  const hovered = hoveredMain ? (SEGMENTS.find((s) => s.s === hoveredMain.s) ?? hoveredMain) : undefined

  return (
    <div className="q-tl" role="img" aria-label={t('时间轴', 'Timeline')}>
      {/* ticks */}
      <div className="q-tl__row">
        <span style={{ width: labelW, flex: 'none' }} />
        <div className="q-tl__ticks t-caption num grow">
          {hours.map((m) => (
            <span key={m} className="q-tl__tick" style={{ left: `${pct(m)}%` }}>
              {hm(m)}
            </span>
          ))}
        </div>
      </div>
      <div style={{ position: 'relative' }} className="col g-xs">
        {/* gridlines */}
        <div style={{ position: 'absolute', top: 0, bottom: 0, left: labelW + 12, right: 0, pointerEvents: 'none' }}>
          {hours.map((m) => (
            <i key={m} className="q-tl__gridline" style={{ left: `${pct(m)}%` }} />
          ))}
          {p.selection && (
            <div className="q-tl__selection" style={{ left: `${pct(p.selection[0])}%`, width: `${((p.selection[1] - p.selection[0]) / span) * 100}%` }}>
              <i className="q-tl__handle" style={{ left: -5 }} />
              <i className="q-tl__handle" style={{ right: -5 }} />
            </div>
          )}
        </div>
        <div className="q-tl__row">
          <span className="q-tl__label t-caption" style={{ width: labelW }}>
            {iconOnly ? '' : t('分类', 'Category')}
          </span>
          <div className="q-tl__track" style={{ height: 28 }} ref={ref}>
            {!p.empty && main.map((s, i) => renderSeg(s, i, true))}
            {hovered && p.tooltip && (
              <div style={{ position: 'absolute', left: `${pct(hovered.s)}%`, top: 36, zIndex: 10 }}>
                <SegTooltip seg={hovered} />
              </div>
            )}
            {p.menu && p.menuAt !== undefined && (
              <div style={{ position: 'absolute', left: `${pct(main[p.menuAt].s) + 2}%`, top: 20, zIndex: 10 }}>{p.menu}</div>
            )}
          </div>
        </div>
        {p.lanes !== false &&
          LANES.map((k) => {
            const app = appByKey(k)
            return (
              <div key={k} className="q-tl__row">
                <span className="q-tl__label t-caption" style={{ width: labelW }} title={app.name}>
                  <AppIcon app={app} small />
                  {!iconOnly && <span className="ellipsis">{app.name}</span>}
                </span>
                <div className="q-tl__track" style={{ height: 16 }}>
                  {!p.empty && SEGMENTS.filter((s) => s.app === k).map((s, i) => renderSeg(s, i, false))}
                </div>
              </div>
            )
          })}
      </div>
      <span className="sr-only">{fmtDur(span, lang)}</span>
    </div>
  )
}

export function SegTooltip({ seg }: { seg: Seg }) {
  const { lang } = useEnv()
  const t = useT()
  const app = appByKey(seg.app)
  return (
    <div className="q-tooltip" style={{ width: 280 }}>
      <div className="row g-s">
        <AppIcon app={app} small />
        <span className="t-strong ellipsis">{app.name}</span>
        <span className="ml-auto c-2 num">{fmtDur(seg.e - seg.s, lang)}</span>
      </div>
      <span className="c-2 ellipsis t-caption">{seg.title ?? app.exe}</span>
      <span className="c-3 t-caption num">
        {hm(seg.s)} – {hm(seg.e)}
      </span>
      <div className="divider" style={{ margin: '4px 0' }} />
      <div className="row g-s t-caption">
        <CatDot cat={seg.cat} />
        <span>{t(CATS[seg.cat].zh, CATS[seg.cat].en)}</span>
        <span className="c-2 ellipsis">
          · {t('规则：', 'Rule: ')}
          {seg.title && /^[a-z0-9.-]+\.[a-z]+$/.test(seg.title) ? seg.title : app.exe} → {t(CATS[seg.cat].zh, CATS[seg.cat].en)}
        </span>
      </div>
    </div>
  )
}
