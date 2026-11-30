import type { CSSProperties, ReactNode } from 'react'
import {
  CheckmarkCircle20Filled,
  Checkmark16Regular,
  ChevronDown16Regular,
  ChevronLeft20Regular,
  ChevronRight16Regular,
  ChevronRight20Regular,
  Dismiss20Regular,
  ErrorCircle20Filled,
  ErrorCircle16Regular,
  Info20Filled,
  Warning20Filled,
} from '@fluentui/react-icons'
import { CATS, type CatKey, type App } from './data'
import { useT } from './ctx'

export type Forced = '' | 'hover' | 'pressed' | 'focus' | 'disabled'
const cx = (...c: (string | false | undefined | null)[]) => c.filter(Boolean).join(' ')
const st = (s?: Forced) => (s ? `is-${s}` : '')
export { cx }

/* ---------- Buttons ---------- */
export function Btn(p: {
  kind?: 'standard' | 'primary' | 'subtle' | 'danger' | 'link'
  icon?: ReactNode
  after?: ReactNode
  children?: ReactNode
  compact?: boolean
  state?: Forced
  loading?: boolean
  title?: string
  className?: string
  style?: CSSProperties
}) {
  const kind = p.kind ?? 'standard'
  const iconOnly = !p.children
  return (
    <button
      title={p.title}
      aria-label={iconOnly ? p.title : undefined}
      className={cx(
        'q-btn',
        kind !== 'standard' && `q-btn--${kind}`,
        iconOnly && 'q-btn--icon',
        p.compact && 'is-compact',
        st(p.state),
        p.loading && 'is-disabled',
        p.className,
      )}
      style={p.style}
    >
      {p.loading ? <span className={cx('q-ring', kind === 'primary' ? 'is-on-accent' : 'is-muted')} /> : p.icon}
      {p.children}
      {p.after}
    </button>
  )
}
export const IconBtn = (p: { icon: ReactNode; title: string; compact?: boolean; kind?: 'standard' | 'subtle'; state?: Forced }) => (
  <Btn kind={p.kind ?? 'subtle'} icon={p.icon} title={p.title} compact={p.compact} state={p.state} />
)

export function Seg(p: { items: (string | { label?: string; icon?: ReactNode; title?: string })[]; value: number; compact?: boolean; state?: Forced; hoverIdx?: number }) {
  return (
    <div role="radiogroup" className={cx('q-seg', p.compact && 'is-compact', p.state === 'focus' && 'is-focus')}>
      {p.items.map((it, i) => {
        const o = typeof it === 'string' ? { label: it } : it
        return (
          <button
            key={i}
            role="radio"
            aria-checked={i === p.value}
            title={o.title}
            className={cx('q-seg__item', i === p.value && 'is-selected', p.hoverIdx === i && 'is-hover', p.state === 'disabled' && 'is-disabled')}
          >
            {o.icon}
            {o.label && <span>{o.label}</span>}
          </button>
        )
      })}
    </div>
  )
}

export function Tabs(p: { items: string[]; value: number; counts?: (number | undefined)[] }) {
  return (
    <div className="q-tabs" role="tablist">
      {p.items.map((it, i) => (
        <button key={i} role="tab" aria-selected={i === p.value} className={cx('q-tab', i === p.value && 'is-selected')}>
          {it}
          {p.counts?.[i] ? <span className="q-chip q-chip--caution">{p.counts[i]}</span> : null}
        </button>
      ))}
    </div>
  )
}

/* ---------- Chips ---------- */
export type Tone = 'neutral' | 'accent' | 'solid' | 'success' | 'caution' | 'critical' | 'outline' | 'muted'
export const Chip = (p: { tone?: Tone; children: ReactNode; icon?: ReactNode; title?: string }) => (
  <span className={cx('q-chip', p.tone && p.tone !== 'neutral' && `q-chip--${p.tone}`)} title={p.title}>
    {p.icon}
    {p.children}
  </span>
)
export function CatFill(p: { cat: CatKey; className?: string; style?: CSSProperties; idle?: boolean }) {
  const c = CATS[p.cat]
  return <i className={cx('q-cat', p.cat === 'none' && 'is-neutral', p.idle && 'is-idle', p.className)} data-pat={c.pat} style={{ ['--c' as string]: c.color, ...p.style }} />
}
export const CatDot = ({ cat, size = 8 }: { cat: CatKey; size?: number }) => <CatFill cat={cat} className="q-dot" style={{ width: size, height: size }} />
export function CatChip({ cat }: { cat: CatKey }) {
  const t = useT()
  const c = CATS[cat]
  return (
    <span className="q-chip">
      <CatDot cat={cat} />
      <span style={{ color: 'var(--text-primary)' }}>{t(c.zh, c.en)}</span>
    </span>
  )
}

/* ---------- InfoBar ---------- */
export type Sev = 'info' | 'neutral' | 'success' | 'caution' | 'critical'
const sevIcon: Record<Sev, ReactNode> = {
  info: <Info20Filled />,
  neutral: <Info20Filled />,
  success: <CheckmarkCircle20Filled />,
  caution: <Warning20Filled />,
  critical: <ErrorCircle20Filled />,
}
export function InfoBar(p: { sev: Sev; title?: ReactNode; children?: ReactNode; actions?: ReactNode; closable?: boolean; page?: boolean; icon?: ReactNode }) {
  const t = useT()
  return (
    <div role={p.sev === 'critical' ? 'alert' : 'status'} className={cx('q-infobar', `q-infobar--${p.sev}`, p.page && 'is-page')}>
      <span className="q-infobar__icon">{p.icon ?? sevIcon[p.sev]}</span>
      <div className="q-infobar__body">
        <div className="q-infobar__text">
          {p.title && <span className="q-infobar__title">{p.title}</span>}
          {p.children}
        </div>
        {p.actions && <div className="q-infobar__actions">{p.actions}</div>}
      </div>
      {p.closable && <Btn kind="subtle" icon={<Dismiss20Regular />} title={t('关闭', 'Close')} />}
    </div>
  )
}

/* ---------- Empty, skeleton, progress ---------- */
export const Empty = (p: { icon: ReactNode; title: ReactNode; desc?: ReactNode; actions?: ReactNode; compact?: boolean }) => (
  <div className="q-empty" style={p.compact ? { padding: 'var(--space-xxl) var(--space-l)' } : undefined}>
    <div className="q-empty__icon">{p.icon}</div>
    <div className="t-strong">{p.title}</div>
    {p.desc && <div className="q-empty__desc">{p.desc}</div>}
    {p.actions && <div className="q-empty__actions">{p.actions}</div>}
  </div>
)
export const Skel = (p: { w?: number | string; h?: number; r?: number; grow?: boolean; style?: CSSProperties }) => (
  <i className="q-skel" style={{ width: p.w ?? '100%', height: p.h ?? 12, borderRadius: p.r, flex: p.grow ? '1 1 0' : undefined, ...p.style }} />
)
export const Progress = ({ value, thick }: { value: number; thick?: boolean }) => (
  <div className={cx('q-progress', thick && 'is-thick')} role="progressbar" aria-valuenow={value}>
    <i style={{ width: `${value}%` }} />
  </div>
)
export const Ring = ({ large, muted }: { large?: boolean; muted?: boolean }) => <span className={cx('q-ring', large && 'is-large', muted && 'is-muted')} role="progressbar" />

/* ---------- Stat ---------- */
export function Stat(p: { label: string; parts: [number | string, string][]; clickable?: boolean; state?: Forced; width?: string | number }) {
  const T = p.clickable ? 'button' : 'div'
  return (
    <T className={cx('q-stat', p.clickable && 'is-clickable', st(p.state))} style={{ width: p.width, flex: 'none' }}>
      <span className="q-stat__label t-body c-2 row g-xs">
        {p.label}
        {p.clickable && <ChevronRight16Regular />}
      </span>
      <span className="q-stat__value">
        {p.parts.map(([v, u], i) => (
          <span key={i} className="row base g-xxs">
            <span className="t-title num">{v}</span>
            {u && <span className="t-large q-stat__unit">{u}</span>}
          </span>
        ))}
      </span>
    </T>
  )
}

/* ---------- Inputs ---------- */
export function Input(p: {
  value?: ReactNode
  placeholder?: string
  compact?: boolean
  active?: boolean
  invalid?: boolean
  disabled?: boolean
  state?: Forced
  icon?: ReactNode
  suffix?: ReactNode
  mono?: boolean
  width?: number | string
  grow?: boolean
  caret?: boolean
  label?: string
}) {
  return (
    <div
      role="textbox"
      aria-label={p.label}
      className={cx('q-input', p.compact && 'is-compact', p.active && 'is-active', p.invalid && 'is-invalid', p.disabled && 'is-disabled', st(p.state))}
      style={{ width: p.width, flex: p.grow ? '1 1 0' : undefined }}
    >
      {p.icon && <span className="c-2 row">{p.icon}</span>}
      <span className={cx('q-input__value ellipsis', p.mono && 't-mono')}>
        {p.value !== undefined && p.value !== '' ? p.value : <span className="q-input__ph">{p.placeholder}</span>}
        {p.caret && <span className="q-caret" />}
      </span>
      {p.suffix}
    </div>
  )
}
export function TextArea(p: { value?: string; placeholder?: string; counter?: string; active?: boolean; rows?: number; invalid?: boolean }) {
  return (
    <div className={cx('q-input is-textarea', p.active && 'is-active', p.invalid && 'is-invalid')} style={{ minHeight: p.rows ? `calc(var(--type-body-line) * var(--ts) * ${p.rows} + 36px)` : undefined }}>
      <span style={{ flex: '1 1 auto', whiteSpace: 'pre-wrap' }}>{p.value ? p.value : <span className="q-input__ph">{p.placeholder}</span>}</span>
      {p.counter && <span className="q-input__counter t-caption num">{p.counter}</span>}
    </div>
  )
}
export function Select(p: { value: ReactNode; compact?: boolean; state?: Forced; width?: number | string; icon?: ReactNode }) {
  return (
    <button className={cx('q-btn', p.compact && 'is-compact', st(p.state))} style={{ justifyContent: 'space-between', width: p.width, minWidth: p.width ? undefined : 120 }} aria-haspopup="listbox">
      <span className="row g-s ellipsis">
        {p.icon}
        <span className="ellipsis">{p.value}</span>
      </span>
      <ChevronDown16Regular />
    </button>
  )
}
export function Toggle(p: { on?: boolean; state?: Forced; label?: string | false; busy?: boolean }) {
  const t = useT()
  const label = p.label === false ? null : (p.label ?? (p.on ? t('开', 'On') : t('关', 'Off')))
  return (
    <button role="switch" aria-checked={!!p.on} className={cx('q-toggle', p.on && 'is-on', st(p.state), p.busy && 'is-disabled')}>
      {label && <span style={{ minWidth: 24, textAlign: 'right' }}>{label}</span>}
      {p.busy && <Ring muted />}
      <span className="q-toggle__track">
        <span className="q-toggle__knob" />
      </span>
    </button>
  )
}
export const Check = (p: { on?: boolean; children?: ReactNode; state?: Forced; desc?: ReactNode }) => (
  <button role="checkbox" aria-checked={!!p.on} className={cx('q-check', p.on && 'is-on', st(p.state))}>
    <span className="q-check__box">{p.on && <Checkmark16Regular />}</span>
    {(p.children || p.desc) && (
      <span className="col">
        {p.children}
        {p.desc && <span className="t-caption c-2">{p.desc}</span>}
      </span>
    )}
  </button>
)
export const Radio = (p: { on?: boolean; children?: ReactNode; state?: Forced; desc?: ReactNode }) => (
  <button role="radio" aria-checked={!!p.on} className={cx('q-radio', p.on && 'is-on', st(p.state))}>
    <span className="q-radio__dot" />
    {(p.children || p.desc) && (
      <span className="col">
        {p.children}
        {p.desc && <span className="t-caption c-2">{p.desc}</span>}
      </span>
    )}
  </button>
)
export const Kbd = ({ keys }: { keys: string }) => (
  <span className="row g-xs wrap">
    {keys.split('+').map((k, i) => (
      <span key={i} className="q-kbd">
        {k}
      </span>
    ))}
  </span>
)

export function Field(p: { label?: ReactNode; required?: boolean; help?: ReactNode; error?: ReactNode; children: ReactNode; style?: CSSProperties }) {
  return (
    <div className="q-field" style={p.style}>
      {p.label && (
        <span className="q-field__label">
          {p.label}
          {p.required && <span className="req">*</span>}
        </span>
      )}
      {p.children}
      {p.error ? (
        <span className="q-field__error t-caption" role="alert">
          <ErrorCircle16Regular />
          <span>{p.error}</span>
        </span>
      ) : (
        p.help && <span className="q-field__help t-caption">{p.help}</span>
      )}
    </div>
  )
}

/* ---------- Setting ---------- */
export function Setting(p: { icon?: ReactNode; title: ReactNode; desc?: ReactNode; control?: ReactNode; error?: ReactNode; expander?: boolean; expanded?: boolean }) {
  return (
    <div className="q-setting">
      {p.icon && <span className="q-setting__icon">{p.icon}</span>}
      <div className="q-setting__text">
        <span>{p.title}</span>
        {p.desc && <span className="t-caption c-2">{p.desc}</span>}
        {p.error && (
          <span className="q-field__error t-caption" style={{ marginTop: 2 }}>
            <ErrorCircle16Regular />
            {p.error}
          </span>
        )}
      </div>
      {(p.control || p.expander) && (
        <div className="q-setting__control">
          {p.control}
          {p.expander && <Btn kind="subtle" icon={<ChevronDown16Regular style={{ transform: p.expanded ? 'rotate(180deg)' : undefined }} />} title="展开" />}
        </div>
      )}
    </div>
  )
}

/* ---------- Card & headers ---------- */
export function Card(p: {
  title?: ReactNode
  desc?: ReactNode
  actions?: ReactNode
  list?: boolean
  children?: ReactNode
  clickable?: boolean
  selected?: boolean
  state?: Forced
  style?: CSSProperties
  className?: string
}) {
  return (
    <section className={cx('q-card', p.list && 'is-list', p.clickable && 'is-clickable', p.selected && 'is-selected', st(p.state), p.className)} style={p.style}>
      {(p.title || p.actions) && (
        <div className="q-card__head">
          <div className="col grow">
            {p.title && <span className="t-strong">{p.title}</span>}
            {p.desc && <span className="t-caption c-2">{p.desc}</span>}
          </div>
          {p.actions && <div className="row g-s wrap q-compact">{p.actions}</div>}
        </div>
      )}
      {p.children}
    </section>
  )
}
export function SectionHead(p: { title: ReactNode; desc?: ReactNode; actions?: ReactNode; meta?: ReactNode }) {
  return (
    <div className="q-section-head">
      <div className="q-section-head__title">
        <div className="row base g-m wrap">
          <h2 className="t-subtitle" style={{ margin: 0 }}>
            {p.title}
          </h2>
          {p.meta && <span className="c-2 num">{p.meta}</span>}
        </div>
        {p.desc && <span className="t-caption c-2">{p.desc}</span>}
      </div>
      {p.actions && <div className="q-section-head__actions">{p.actions}</div>}
    </div>
  )
}
export function PageHead(p: { title: ReactNode; meta?: ReactNode; actions?: ReactNode; tabs?: ReactNode; back?: boolean }) {
  return (
    <header className="q-page-head">
      <div className="q-page-head__row">
        <div className="q-page-head__title">
          <h1 className="t-title" style={{ margin: 0 }}>
            {p.title}
          </h1>
          {p.meta && <div className="row g-s wrap c-2">{p.meta}</div>}
        </div>
        {p.actions && <div className="q-page-head__actions">{p.actions}</div>}
      </div>
      {p.tabs}
    </header>
  )
}

/* ---------- Flyouts ---------- */
export interface MenuItem {
  label?: ReactNode
  icon?: ReactNode
  check?: boolean
  disabled?: boolean
  hover?: boolean
  sep?: boolean
  header?: ReactNode
  hint?: ReactNode
  sub?: boolean
}
export function Menu({ items, style, width }: { items: MenuItem[]; style?: CSSProperties; width?: number }) {
  const hasCheck = items.some((i) => i.check !== undefined)
  return (
    <div className="q-flyout" role="menu" style={{ width, ...style }}>
      {items.map((it, i) =>
        it.sep ? (
          <div key={i} className="q-menu-sep" />
        ) : it.header ? (
          <div key={i} className="q-menu-header t-caption">
            {it.header}
          </div>
        ) : (
          <button key={i} role="menuitem" className={cx('q-menu-item', it.disabled && 'is-disabled', it.hover && 'is-hover')}>
            {hasCheck && <span className="q-menu-check">{it.check && <Checkmark16Regular />}</span>}
            {it.icon && <span className="row">{it.icon}</span>}
            <span className="grow ellipsis">{it.label}</span>
            {it.hint && <span className="t-caption c-3">{it.hint}</span>}
            {it.sub && <ChevronRight16Regular />}
          </button>
        ),
      )}
    </div>
  )
}
export const Anchor = ({ children, flyout, align = 'left', top }: { children: ReactNode; flyout?: ReactNode; align?: 'left' | 'right'; top?: boolean }) => (
  <span style={{ position: 'relative', display: 'inline-flex' }}>
    {children}
    {flyout && <span style={{ position: 'absolute', [align]: 0, [top ? 'bottom' : 'top']: 'calc(100% + 4px)', zIndex: 20 }}>{flyout}</span>}
  </span>
)

export function Calendar({ selected = 16, today = 16, monthZh = '2026年11月', monthEn = 'November 2026' }: { selected?: number; today?: number; monthZh?: string; monthEn?: string }) {
  const t = useT()
  // Nov 2026 starts on Sunday; week starts Monday → 6 leading days from October (26–31).
  const cells: { d: number; out?: boolean }[] = []
  for (let d = 26; d <= 31; d++) cells.push({ d, out: true })
  for (let d = 1; d <= 30; d++) cells.push({ d })
  let n = 1
  while (cells.length % 7) cells.push({ d: n++, out: true })
  const weeks = []
  for (let i = 0; i < cells.length; i += 7) weeks.push(cells.slice(i, i + 7))
  const wd = t('一 二 三 四 五 六 日', 'Mo Tu We Th Fr Sa Su').split(' ')
  return (
    <div className="q-flyout q-cal" role="dialog" aria-label={t('选择日期', 'Pick a date')}>
      <div className="q-cal__head">
        <span className="t-strong grow">{t(monthZh, monthEn)}</span>
        <Btn kind="subtle" compact icon={<ChevronLeft20Regular />} title={t('上个月', 'Previous month')} />
        <Btn kind="subtle" compact icon={<ChevronRight20Regular />} title={t('下个月', 'Next month')} state="disabled" />
      </div>
      <div className="q-cal__week t-caption c-2">
        {wd.map((w) => (
          <span key={w}>{w}</span>
        ))}
      </div>
      {weeks.map((wk, i) => (
        <div key={i} className="q-cal__week">
          {wk.map((c, j) => {
            const future = !c.out && c.d > today
            const outFuture = c.out && i > 2
            return (
              <span key={j}>
                <button
                  className={cx(
                    'q-cal__day num',
                    c.out && 'is-out',
                    (future || outFuture) && 'is-future',
                    !c.out && c.d === today && 'is-today',
                    !c.out && c.d === selected && 'is-selected',
                  )}
                  aria-disabled={future || outFuture}
                >
                  {c.d}
                </button>
              </span>
            )
          })}
        </div>
      ))}
    </div>
  )
}

export function Dialog(p: { title: ReactNode; children: ReactNode; actions: ReactNode; width?: number }) {
  return (
    <div className="q-smoke">
      <div className="q-dialog" role="dialog" aria-modal="true" style={{ maxWidth: p.width }}>
        <div className="q-dialog__body">
          <h2 className="t-subtitle" style={{ margin: 0 }}>
            {p.title}
          </h2>
          {p.children}
        </div>
        <div className="q-dialog__foot">{p.actions}</div>
      </div>
    </div>
  )
}

export const KV = ({ rows }: { rows: [ReactNode, ReactNode][] }) => (
  <div className="q-kv">
    {rows.map(([k, v], i) => (
      <div key={i} className="q-kv__row">
        <span className="q-kv__k">{k}</span>
        <span className="q-kv__v">{v}</span>
      </div>
    ))}
  </div>
)

export const AppIcon = ({ app, small }: { app: Pick<App, 'short' | 'bg'>; small?: boolean }) => (
  <span className={cx('q-app-icon', small && 'is-16')} style={{ background: app.bg }} aria-hidden>
    {app.short}
  </span>
)
