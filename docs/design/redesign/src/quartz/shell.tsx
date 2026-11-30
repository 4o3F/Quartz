import { createContext, useContext, type ReactNode } from 'react'
import {
  ArrowLeft20Regular,
  CalendarToday20Filled,
  CalendarToday20Regular,
  CalendarWorkWeek20Filled,
  CalendarWorkWeek20Regular,
  Dismiss20Regular,
  Navigation20Regular,
  Settings20Filled,
  Settings20Regular,
  TagMultiple20Filled,
  TagMultiple20Regular,
  TargetArrow20Filled,
  TargetArrow20Regular,
} from '@fluentui/react-icons'
import { LayoutCtx, computeLayout, useEnv, useLayout, useT } from './ctx'
import { Btn, cx } from './ui'
import { PhaseMark } from './brand'

export type NavKey = 'today' | 'week' | 'self' | 'rules' | 'settings'

/** In-product mark: monochrome, follows text.primary (brand colour is never used inside the app). */
export const QuartzGlyph = ({ size = 16 }: { size?: number }) => <PhaseMark size={size} c="var(--text-primary)" title={size > 16 ? 'Quartz' : undefined} />

function TitleBar() {
  return (
    <div className="q-titlebar">
      <QuartzGlyph />
      <span className="t-caption">Quartz</span>
      <div className="q-sysbtns" aria-hidden>
        <span className="q-sysbtn">
          <svg viewBox="0 0 10 10">
            <path d="M0 5h10" stroke="currentColor" />
          </svg>
        </span>
        <span className="q-sysbtn">
          <svg viewBox="0 0 10 10">
            <rect x=".5" y=".5" width="9" height="9" rx="1.5" stroke="currentColor" fill="none" />
          </svg>
        </span>
        <span className="q-sysbtn">
          <svg viewBox="0 0 10 10">
            <path d="M0 0l10 10M10 0 0 10" stroke="currentColor" />
          </svg>
        </span>
      </div>
    </div>
  )
}

function NavItem(p: { icon: ReactNode; label: string; selected?: boolean; badge?: number; collapsed: boolean }) {
  return (
    <button className={cx('q-nav-item', p.selected && 'is-selected')} title={p.collapsed ? p.label : undefined} aria-current={p.selected ? 'page' : undefined}>
      {p.icon}
      {!p.collapsed && <span className="ellipsis">{p.label}</span>}
      {p.badge ? <span className="q-nav-badge num">{p.badge}</span> : null}
    </button>
  )
}

function Sidebar({ nav, collapsed, pending, selfEnabled, recording }: { nav?: NavKey; collapsed: boolean; pending: number; selfEnabled: boolean; recording: 'on' | 'paused' }) {
  const t = useT()
  const ic = (k: NavKey, r: ReactNode, f: ReactNode) => (nav === k ? f : r)
  return (
    <nav className={cx('q-sidebar', collapsed && 'is-collapsed')} aria-label={t('导航', 'Navigation')}>
      <button className="q-nav-item" title={collapsed ? t('展开导航', 'Expand navigation') : t('折叠导航', 'Collapse navigation')} style={{ width: 40 }}>
        <Navigation20Regular />
      </button>
      <NavItem collapsed={collapsed} icon={ic('today', <CalendarToday20Regular />, <CalendarToday20Filled />)} label={t('今天', 'Today')} selected={nav === 'today'} />
      <NavItem collapsed={collapsed} icon={ic('week', <CalendarWorkWeek20Regular />, <CalendarWorkWeek20Filled />)} label={t('本周', 'This week')} selected={nav === 'week'} />
      {selfEnabled && <NavItem collapsed={collapsed} icon={ic('self', <TargetArrow20Regular />, <TargetArrow20Filled />)} label={t('自控', 'Self-control')} selected={nav === 'self'} badge={pending} />}
      <NavItem collapsed={collapsed} icon={ic('rules', <TagMultiple20Regular />, <TagMultiple20Filled />)} label={t('分类与规则', 'Categories & rules')} selected={nav === 'rules'} />
      <div className="grow" />
      <div className="row g-m t-caption c-2" style={{ padding: collapsed ? '8px 16px' : '8px 12px', minHeight: 32 }} title={recording === 'on' ? t('正在记录', 'Recording') : t('已暂停', 'Paused')}>
        <i style={{ width: 8, height: 8, borderRadius: 4, flex: 'none', background: recording === 'on' ? 'var(--status-success)' : 'transparent', border: recording === 'on' ? 0 : '1.5px solid var(--status-neutral)' }} />
        {!collapsed && <span>{recording === 'on' ? t('正在记录', 'Recording') : t('记录已暂停', 'Recording paused')}</span>}
      </div>
      <NavItem collapsed={collapsed} icon={ic('settings', <Settings20Regular />, <Settings20Filled />)} label={t('设置', 'Settings')} selected={nav === 'settings'} />
    </nav>
  )
}

const PanelModeCtx = createContext<'docked' | 'overlay'>('docked')

export function AppWindow(p: {
  nav?: NavKey
  panel?: ReactNode
  dialog?: ReactNode
  children: ReactNode
  noNav?: boolean
  pending?: number
  selfEnabled?: boolean
  recording?: 'on' | 'paused'
}) {
  const env = useEnv()
  const layout = computeLayout(env.w, env.ts, !!p.panel, p.noNav)
  return (
    <LayoutCtx.Provider value={layout}>
      <div className="q-window">
        <TitleBar />
        <div className="q-body" style={{ position: 'relative' }}>
          {!p.noNav && <Sidebar nav={p.nav} collapsed={layout.sidebar === 'collapsed'} pending={p.pending ?? 2} selfEnabled={p.selfEnabled ?? true} recording={p.recording ?? 'on'} />}
          {p.noNav ? (
            <div className="q-scroll" style={{ display: 'flex' }}>
              {p.children}
            </div>
          ) : (
            <main className="q-main">
              <div className="q-scroll">{p.children}</div>
              {p.panel && <PanelModeCtx.Provider value={layout.panel === 'overlay' ? 'overlay' : 'docked'}>{p.panel}</PanelModeCtx.Provider>}
            </main>
          )}
          {p.dialog}
        </div>
      </div>
    </LayoutCtx.Provider>
  )
}

/** The one right-panel spec shared by every side surface. */
export function Panel(p: { title: ReactNode; subtitle?: ReactNode; icon?: ReactNode; back?: boolean; footer?: ReactNode; children: ReactNode; headExtra?: ReactNode }) {
  const mode = useContext(PanelModeCtx)
  const t = useT()
  return (
    <aside className={cx('q-panel', mode === 'overlay' && 'is-overlay')} role="complementary">
      <div className={cx('q-panel__head', p.back && 'has-back')}>
        {p.back && <Btn kind="subtle" icon={<ArrowLeft20Regular />} title={t('返回', 'Back')} />}
        {p.icon && <span style={{ paddingTop: 6 }}>{p.icon}</span>}
        <div className="q-panel__title">
          <span className="t-subtitle">{p.title}</span>
          {p.subtitle && <span className="t-caption c-2">{p.subtitle}</span>}
        </div>
        {p.headExtra}
        <Btn kind="subtle" icon={<Dismiss20Regular />} title={t('关闭', 'Close')} />
      </div>
      <div className="q-panel__content">{p.children}</div>
      {p.footer && <div className="q-panel__foot">{p.footer}</div>}
    </aside>
  )
}
export const PanelSection = ({ title, actions, children }: { title?: ReactNode; actions?: ReactNode; children: ReactNode }) => (
  <section className="q-panel-section">
    {title && (
      <div className="q-panel-section__title">
        <span className="t-strong grow">{title}</span>
        {actions}
      </div>
    )}
    {children}
  </section>
)

/* ---------- Templates ---------- */

/** Template A — Dashboard. head → banners → sections (vertical flow). */
export function DashboardPage({ head, banners, children }: { head: ReactNode; banners?: ReactNode; children: ReactNode }) {
  return (
    <div className="q-page">
      {head}
      {banners && <div className="col g-s">{banners}</div>}
      {children}
    </div>
  )
}

/** Template B — Master / detail. Below 720 effective px it shows one pane at a time. */
export function MasterDetailPage(p: { head: ReactNode; banners?: ReactNode; master: ReactNode; detail: ReactNode; masterW?: number; compactShow?: 'master' | 'detail' }) {
  const { effW } = useLayout()
  const stacked = effW < 720
  return (
    <div className="q-page">
      {p.head}
      {p.banners && <div className="col g-s">{p.banners}</div>}
      {stacked ? (
        <div className="col" style={{ gap: 'var(--card-gap)' }}>
          {p.compactShow === 'detail' ? p.detail : p.master}
        </div>
      ) : (
        <div className="row start" style={{ gap: 'var(--card-gap)', alignItems: 'flex-start' }}>
          <div className="col none" style={{ width: p.masterW ?? 340, gap: 'var(--card-gap)' }}>
            {p.master}
          </div>
          <div className="col grow" style={{ gap: 'var(--card-gap)' }}>
            {p.detail}
          </div>
        </div>
      )}
    </div>
  )
}

/** Template C — Form. Group index on the left (sticky), groups fill the remaining width. */
export function FormPage(p: { head: ReactNode; banners?: ReactNode; groups: { id: string; title: string }[]; active: string; children: ReactNode; compactIndex?: ReactNode }) {
  const { effW } = useLayout()
  const stacked = effW < 720
  return (
    <div className="q-page">
      {p.head}
      {p.banners && <div className="col g-s">{p.banners}</div>}
      <div className={cx(stacked ? 'col' : 'row start')} style={{ gap: stacked ? 'var(--space-l)' : 'var(--space-xxl)', alignItems: 'flex-start' }}>
        {stacked ? (
          p.compactIndex
        ) : (
          <nav className="col none g-xxs" style={{ width: 180, position: 'sticky', top: 0 }} aria-label="分组">
            {p.groups.map((g) => (
              <button key={g.id} className={cx('q-nav-item', g.id === p.active && 'is-selected')} style={{ minHeight: 32, padding: '6px 12px' }}>
                <span className="ellipsis">{g.title}</span>
              </button>
            ))}
          </nav>
        )}
        <div className="col grow" style={{ gap: 'var(--section-gap)', width: stacked ? '100%' : undefined }}>
          {p.children}
        </div>
      </div>
    </div>
  )
}

export const SettingsGroup = ({ id, title, desc, children }: { id?: string; title: string; desc?: ReactNode; children: ReactNode }) => (
  <section className="q-section" id={id}>
    <div className="col">
      <h2 className="t-subtitle" style={{ margin: 0 }}>
        {title}
      </h2>
      {desc && <span className="t-caption c-2">{desc}</span>}
    </div>
    {children}
  </section>
)
