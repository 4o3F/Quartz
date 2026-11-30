import type { ReactNode } from 'react'

export const Doc = ({ children }: { children: ReactNode }) => (
  <div style={{ padding: '32px 32px 48px', background: 'var(--bg-base)' }}>
    <div className="col" style={{ maxWidth: 1200, margin: '0 auto', gap: 40 }}>
      {children}
    </div>
  </div>
)
export const DocSection = ({ title, desc, children }: { title: string; desc?: ReactNode; children: ReactNode }) => (
  <section className="col g-l">
    <div className="col g-xs">
      <h2 className="t-subtitle" style={{ margin: 0 }}>
        {title}
      </h2>
      {desc && <div className="c-2" style={{ maxWidth: 820 }}>{desc}</div>}
    </div>
    {children}
  </section>
)
export const Board = ({ children, style }: { children: ReactNode; style?: React.CSSProperties }) => (
  <div className="col g-l" style={{ background: 'var(--fill-layer)', border: '1px solid var(--stroke-card)', borderRadius: 8, padding: 24, ...style }}>
    {children}
  </div>
)
export const Spec = ({ label, children, note }: { label: string; children: ReactNode; note?: ReactNode }) => (
  <div className="col g-s" style={{ minWidth: 0 }}>
    <span className="t-caption c-3">{label}</span>
    <div className="row wrap g-m" style={{ alignItems: 'center' }}>
      {children}
    </div>
    {note && <span className="t-caption c-2">{note}</span>}
  </div>
)
export const Table = ({ head, rows }: { head: string[]; rows: ReactNode[][] }) => (
  <div className="q-settings-group">
    <div className="row t-caption c-2" style={{ padding: '8px 16px', gap: 16, borderBottom: '1px solid var(--stroke-divider)' }}>
      {head.map((h, i) => (
        <span key={i} style={{ flex: i === 0 ? '0 0 220px' : '1 1 0' }}>
          {h}
        </span>
      ))}
    </div>
    {rows.map((r, i) => (
      <div key={i} className="row" style={{ padding: '8px 16px', gap: 16, borderTop: i ? '1px solid var(--stroke-divider)' : 0, alignItems: 'center' }}>
        {r.map((c, j) => (
          <span key={j} style={{ flex: j === 0 ? '0 0 220px' : '1 1 0', minWidth: 0 }}>
            {c}
          </span>
        ))}
      </div>
    ))}
  </div>
)
