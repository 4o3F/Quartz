import { useId } from 'react'

/*
 * Quartz mark — "相位 Phase".
 * Two equal circles in a vesica piscis (each passes through the other's centre),
 * offset along the 45° diagonal, with the shared lens knocked out plus a small channel.
 * 24-unit grid; r = 7.5 → the mark spans 1.85…22.15 (live area 22 with optical overshoot).
 */

export const BRAND = {
  ink: '#0E1014',
  graphite: '#2B2E36',
  mist: '#DCDCE3',
  paper: '#F5F5F3',
  amethyst: '#7A5CFA', // on light
  amethystLight: '#B4A2FF', // on dark
  rose: '#D9668F',
  roseLight: '#F4AFC8',
  citrine: '#C98F12',
  citrineLight: '#F2C14E',
}

export const R = 7.5

export interface Geo {
  r: number
  c1: [number, number]
  c2: [number, number]
  p1: [number, number]
  p2: [number, number]
}

/** t scales the centre distance (1 = vesica, d = r). Used for the launch storyboard. */
export function geo(t = 1, r = R): Geo {
  const d = r * t
  const u: [number, number] = [Math.SQRT1_2, -Math.SQRT1_2] // toward top-right
  const n: [number, number] = [Math.SQRT1_2, Math.SQRT1_2] // toward bottom-right
  const h = Math.sqrt(Math.max(r * r - (d / 2) ** 2, 0))
  const m = 12
  return {
    r,
    c1: [m - (u[0] * d) / 2, m - (u[1] * d) / 2],
    c2: [m + (u[0] * d) / 2, m + (u[1] * d) / 2],
    p1: [m + n[0] * h, m + n[1] * h],
    p2: [m - n[0] * h, m - n[1] * h],
  }
}
const f = (v: number) => +v.toFixed(3)
const pt = (p: [number, number]) => `${f(p[0])} ${f(p[1])}`
export const lensPath = (g: Geo) => `M${pt(g.p2)}A${g.r} ${g.r} 0 0 1 ${pt(g.p1)}A${g.r} ${g.r} 0 0 1 ${pt(g.p2)}Z`
export const crescent1 = (g: Geo) => `M${pt(g.p2)}A${g.r} ${g.r} 0 1 0 ${pt(g.p1)}A${g.r} ${g.r} 0 0 1 ${pt(g.p2)}Z`
export const crescent2 = (g: Geo) => `M${pt(g.p1)}A${g.r} ${g.r} 0 1 0 ${pt(g.p2)}A${g.r} ${g.r} 0 0 1 ${pt(g.p1)}Z`

/** Optical sizes, like Segoe UI Variable: the channel widens as the mark gets smaller. */
export function opticalGap(px: number) {
  if (px <= 16) return 1.8
  if (px <= 32) return 1.2
  return 0.8
}

export interface MarkProps {
  size?: number
  /** Lower-left crescent ("记录") */
  c?: string
  /** Upper-right crescent ("裁决"); defaults to c */
  c2?: string
  gap?: number
  outline?: boolean
  t?: number
  /** Extra knock-outs (tray status slots), in grid units: [cx, cy, r] */
  cut?: [number, number, number][]
  title?: string
}

export function PhaseMark({ size = 24, c = 'currentColor', c2, gap, outline, t = 1, cut = [], title }: MarkProps) {
  const id = useId()
  const g = geo(t)
  const channel = gap ?? opticalGap(size)
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" role={title ? 'img' : undefined} aria-label={title} aria-hidden={title ? undefined : true} style={{ display: 'block', flex: 'none' }}>
      <defs>
        <mask id={id} maskUnits="userSpaceOnUse" x={0} y={0} width={24} height={24}>
          <rect width={24} height={24} fill="#fff" />
          {!outline && t > 0 && <path d={lensPath(g)} fill="#000" stroke="#000" strokeWidth={channel} strokeLinejoin="round" />}
          {cut.map(([x, y, r], i) => (
            <circle key={i} cx={x} cy={y} r={r} fill="#000" />
          ))}
        </mask>
      </defs>
      <g mask={`url(#${id})`}>
        {outline ? (
          <>
            <path d={crescent1(g)} fill="none" stroke={c} strokeWidth={1.6} strokeLinejoin="round" />
            <path d={crescent2(g)} fill="none" stroke={c2 ?? c} strokeWidth={1.6} strokeLinejoin="round" />
          </>
        ) : t === 0 ? (
          <circle cx={12} cy={12} r={g.r} fill={c} />
        ) : (
          <>
            <circle cx={g.c1[0]} cy={g.c1[1]} r={g.r} fill={c} />
            <circle cx={g.c2[0]} cy={g.c2[1]} r={g.r} fill={c2 ?? c} />
          </>
        )}
      </g>
    </svg>
  )
}

/*
 * Tray icon. The mark leaves two empty corners, which become two status slots:
 *   top-left     = system state  (privacy: redaction bar, error: warning triangle)
 *   bottom-right = self-control  (focus: dot, reserved: ring, pending: diamond)
 * Each slot knocks a 1-unit channel out of the mark so it reads on any taskbar.
 */
export type TrayBase = 'rec' | 'paused' | 'privacy' | 'error'
export type TrayBadge = 'none' | 'focus' | 'reserved' | 'pending'
export const SLOT_TL: [number, number] = [4, 4]
export const SLOT_BR: [number, number] = [19.6, 19.6]

export function TrayMark({ size, ink, base = 'rec', badge = 'none', warn = '#F7B500', mono }: { size: number; ink: string; base?: TrayBase; badge?: TrayBadge; warn?: string; mono?: boolean }) {
  const cut: [number, number, number][] = []
  if (base === 'privacy' || base === 'error') cut.push([SLOT_TL[0], SLOT_TL[1], 4.6])
  if (badge !== 'none') cut.push([SLOT_BR[0], SLOT_BR[1], 4.8])
  const [bx, by] = SLOT_BR
  const [tx, ty] = SLOT_TL
  return (
    <span style={{ position: 'relative', width: size, height: size, display: 'inline-block', flex: 'none' }}>
      <PhaseMark size={size} c={ink} outline={base === 'paused'} cut={cut} gap={opticalGap(size)} />
      <svg width={size} height={size} viewBox="0 0 24 24" style={{ position: 'absolute', inset: 0 }} aria-hidden>
        {base === 'privacy' && <rect x={tx - 3.2} y={ty - 1.4} width={6.4} height={2.8} rx={1.4} fill={ink} />}
        {base === 'error' && (
          <g>
            <path d={`M${tx} ${ty - 3.4}L${tx + 3.6} ${ty + 2.9}H${tx - 3.6}Z`} fill={mono ? ink : warn} strokeLinejoin="round" />
            <path d={`M${tx} ${ty - 1}V${ty + 1}`} stroke={mono ? '#000' : '#000'} strokeOpacity={mono ? 0 : 1} strokeWidth={1} />
          </g>
        )}
        {badge === 'focus' && <circle cx={bx} cy={by} r={3.3} fill={ink} />}
        {badge === 'reserved' && <circle cx={bx} cy={by} r={2.7} fill="none" stroke={ink} strokeWidth={1.5} />}
        {badge === 'pending' && <path d={`M${bx} ${by - 3.5}L${bx + 3.5} ${by}L${bx} ${by + 3.5}L${bx - 3.5} ${by}Z`} fill="none" stroke={ink} strokeWidth={1.4} strokeLinejoin="round" />}
      </svg>
    </span>
  )
}
