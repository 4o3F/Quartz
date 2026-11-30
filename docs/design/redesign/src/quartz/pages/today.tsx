import type { ReactNode } from 'react'
import {
  Add20Regular,
  ArrowUndo20Regular,
  Bed20Regular,
  CalendarLtr20Regular,
  ChevronDown16Regular,
  ChevronLeft20Regular,
  ChevronRight20Regular,
  CursorClick20Regular,
  Delete20Regular,
  HandLeft20Regular,
  MoreHorizontal20Regular,
  NoteEdit20Regular,
  Play20Regular,
  ShieldLock20Regular,
  TextBulletListLtr20Regular,
  ZoomIn20Regular,
  ZoomOut20Regular,
} from '@fluentui/react-icons'
import { useEnv, useLayout, useT } from '../ctx'
import { APPS, CATS, DOCS, SITES, SEGMENTS, TODAY, appByKey, durParts, fmtDur, hourly, type CatKey } from '../data'
import { Anchor, AppIcon, Btn, Calendar, Card, CatChip, CatDot, Chip, Empty, Field, InfoBar, Input, Menu, PageHead, Ring, SectionHead, Seg, Skel, Stat, TextArea, cx } from '../ui'
import { CategoryBar, Legend, MiniBars, RankBar, StackedBars, Timeline } from '../charts'
import { AppWindow, DashboardPage, Panel, PanelSection } from '../shell'

export type TodayState =
  | 'normal'
  | 'hover'
  | 'select'
  | 'context'
  | 'calendar'
  | 'detail'
  | 'annotations'
  | 'annotate'
  | 'loading'
  | 'refreshing'
  | 'empty'
  | 'emptyPast'
  | 'error'
  | 'paused'
  | 'writeFailed'

export const TODAY_STATES: { id: TodayState; zh: string }[] = [
  { id: 'normal', zh: '正常' },
  { id: 'hover', zh: '时间轴悬停' },
  { id: 'select', zh: '选择范围' },
  { id: 'context', zh: '右键归类' },
  { id: 'calendar', zh: '日历浮层' },
  { id: 'detail', zh: '详情面板' },
  { id: 'annotations', zh: '标注列表' },
  { id: 'annotate', zh: '标注编辑 · 校验错误' },
  { id: 'loading', zh: '首次加载' },
  { id: 'refreshing', zh: '刷新中' },
  { id: 'empty', zh: '空 · 今天' },
  { id: 'emptyPast', zh: '空 · 过去日期' },
  { id: 'error', zh: '查询失败' },
  { id: 'paused', zh: '记录已暂停' },
  { id: 'writeFailed', zh: '写入失败' },
]

function statCols(effW: number) {
  if (effW >= 6 * 150) return 6
  if (effW >= 3 * 150) return 3
  if (effW >= 2 * 140) return 2
  return 1
}

function DateNav({ past, calendar }: { past?: boolean; calendar?: boolean }) {
  const t = useT()
  return (
    <div className="row g-s wrap">
      <div className="row g-xs">
        <Btn kind="subtle" icon={<ChevronLeft20Regular />} title={t('前一天', 'Previous day')} />
        <Anchor align="right" flyout={calendar ? <Calendar selected={past ? 12 : 16} /> : undefined}>
          <Btn icon={<CalendarLtr20Regular />} after={<ChevronDown16Regular />} state={calendar ? 'pressed' : ''}>
            {past ? t('11月12日 周四', 'Thu, Nov 12') : t('11月16日 周一', 'Mon, Nov 16')}
          </Btn>
        </Anchor>
        <Btn kind="subtle" icon={<ChevronRight20Regular />} title={t('后一天', 'Next day')} state={past ? '' : 'disabled'} />
      </div>
      <Btn state={past ? '' : 'disabled'}>{t('今天', 'Today')}</Btn>
    </div>
  )
}

function Overview({ loading }: { loading?: boolean }) {
  const { lang } = useEnv()
  const { effW } = useLayout()
  const t = useT()
  const cols = statCols(effW)
  const w = `${100 / cols}%`
  if (loading)
    return (
      <section className="q-section">
        <div className="q-stats">
          {Array.from({ length: 6 }).map((_, i) => (
            <div key={i} className="q-stat" style={{ width: w, flex: 'none' }}>
              <Skel w={72} h={14} />
              <Skel w={110} h={32} style={{ marginTop: 6 }} />
            </div>
          ))}
        </div>
        <Skel h={16} />
        <div className="row g-l">
          <Skel w={96} />
          <Skel w={96} />
          <Skel w={80} />
        </div>
      </section>
    )
  return (
    <section className="q-section" aria-label={t('概览', 'Overview')}>
      <div className="q-stats">
        <Stat width={w} label={t('活跃时长', 'Active time')} parts={durParts(TODAY.active, lang)} />
        <Stat width={w} label={t('专注占比', 'Focus share')} parts={[[TODAY.focusPct, '%']]} />
        <Stat width={w} label={t('分心占比', 'Distraction share')} parts={[[TODAY.distractPct, '%']]} />
        <Stat width={w} label={t('未分类', 'Uncategorized')} parts={durParts(TODAY.uncategorized, lang)} clickable />
        <Stat width={w} label={t('最长连续专注', 'Longest focus')} parts={durParts(TODAY.longestFocus, lang)} />
        <Stat width={w} label={t('每小时切换', 'Switches / hour')} parts={[[TODAY.switchesPerHour, t('次', '×')]]} />
      </div>
      <CategoryBar data={TODAY.cats} />
      <Legend data={TODAY.cats} />
    </section>
  )
}

function TimelineSection({ state }: { state: TodayState }) {
  const t = useT()
  const { effW } = useLayout()
  const select = state === 'select'
  const ctxMenu = state === 'context'
  return (
    <section className="q-section">
      <SectionHead
        title={t('时间轴', 'Timeline')}
        meta="08:45 – 17:15"
        actions={
          <div className="row g-s wrap q-compact">
            <Seg
              compact
              value={select ? 1 : 0}
              items={[
                { icon: <HandLeft20Regular />, label: effW > 560 ? t('平移', 'Pan') : undefined, title: t('平移', 'Pan') },
                { icon: <CursorClick20Regular />, label: effW > 560 ? t('选择', 'Select') : undefined, title: t('选择', 'Select') },
              ]}
            />
            <div className="q-btn-group">
              <Btn compact icon={<ZoomOut20Regular />} title={t('缩小', 'Zoom out')} />
              <Btn compact icon={<ZoomIn20Regular />} title={t('放大', 'Zoom in')} />
            </div>
            <Btn compact icon={<TextBulletListLtr20Regular />} after={<ChevronDown16Regular />} title={t('视图选项', 'View options')}>
              {effW > 560 ? t('视图', 'View') : undefined}
            </Btn>
          </div>
        }
      />
      <Timeline
        hoverIdx={state === 'hover' || ctxMenu ? 1 : undefined}
        tooltip={state === 'hover'}
        selection={select ? [10 * 60 + 20, 11 * 60 + 5] : undefined}
        menuAt={ctxMenu ? 1 : undefined}
        menu={
          ctxMenu ? (
            <Menu
              width={220}
              items={[
                { header: t('将这一段归类为', 'Categorize this segment as') },
                ...(['dev', 'study', 'comm', 'ent', 'sys'] as CatKey[]).map((k, i) => ({ label: t(CATS[k].zh, CATS[k].en), icon: <CatDot cat={k} size={10} />, check: k === 'dev', hover: i === 1 })),
                { sep: true },
                { label: t('其他…', 'Other…'), check: false },
              ]}
            />
          ) : undefined
        }
      />
      <div className="row g-l wrap t-caption c-2">
        <span className="row g-xs">
          <i className="q-cat is-idle" style={{ ['--c' as string]: 'var(--cat-8)', width: 16, height: 10, borderRadius: 2 }} />
          {t('空闲', 'Idle')}
        </span>
        <span className="row g-xs">
          <i className="q-tl__seg is-off" style={{ position: 'static', width: 16, height: 10, borderRadius: 2 }} />
          {t('锁屏 / 睡眠 / 核心未运行', 'Locked / asleep / core off')}
        </span>
        <span className="row g-xs">
          <i className="q-tl__seg is-gap" style={{ position: 'static', width: 16, height: 10, borderRadius: 2, padding: 0 }} />
          {t('无前台 / 已排除 / 采集缺口', 'No foreground / excluded / gap')}
        </span>
        <span className="row g-xs">
          <i style={{ width: 16, height: 2, background: 'var(--status-caution)', borderRadius: 1 }} />
          {t('时钟异常', 'Clock anomaly')}
        </span>
      </div>
      {select && (
        <div className="q-well row g-m wrap q-compact" style={{ padding: 'var(--space-s) var(--space-m)' }}>
          <div className="col" style={{ flex: '1 1 220px' }}>
            <span className="t-strong num">10:20 – 11:05 · {t('45 分', '45m')}</span>
            <span className="t-caption c-2">
              {t('开发 34 分 · 沟通 1 分 · 浏览 10 分', 'Development 34m · Communication 1m · Browsing 10m')}
            </span>
          </div>
          <div className="row g-xs">
            <Input compact value="10:20" width={64} mono label={t('开始', 'Start')} />
            <span className="c-2">–</span>
            <Input compact value="11:05" width={64} mono label={t('结束', 'End')} />
          </div>
          <Btn compact kind="subtle" icon={<Add20Regular />}>
            {t('添加范围', 'Add range')}
          </Btn>
          <Btn compact kind="primary" icon={<NoteEdit20Regular />}>
            {t('创建标注', 'Create annotation')}
          </Btn>
        </div>
      )}
    </section>
  )
}

function HourlySection() {
  const t = useT()
  const h = hourly()
  return (
    <section className="q-section">
      <SectionHead title={t('按小时', 'By hour')} />
      <StackedBars
        ariaLabel={t('每小时分类时长', 'Minutes per hour by category')}
        height={140}
        max={60}
        ticks={[
          { v: 0, label: '0' },
          { v: 30, label: '30' },
          { v: 60, label: t('60 分', '60m') },
        ]}
        bars={h.map((segs) => ({ segs }))}
        xlabels={h.map((_, i) => (i % 3 === 0 ? String(i).padStart(2, '0') : ''))}
      />
    </section>
  )
}

function RankCard({ tab = 0 }: { tab?: number }) {
  const t = useT()
  const { lang } = useEnv()
  const rows =
    tab === 0
      ? APPS.map((a) => ({ icon: <AppIcon app={a} />, name: a.name, sub: a.exe, min: a.min, split: a.split }))
      : tab === 1
        ? SITES.map((s) => ({ icon: <AppIcon app={{ short: s.name[0].toUpperCase(), bg: '#5C5C5C' }} />, name: s.name, sub: '', min: s.min, split: s.split }))
        : DOCS.map((d) => ({ icon: <AppIcon app={appByKey(d.app)} />, name: d.name, sub: appByKey(d.app).name, min: d.min, split: d.split }))
  const max = rows[0].min
  return (
    <Card list title={t('排行', 'Top items')} actions={<Seg compact value={tab} items={[t('应用', 'Apps'), t('网站', 'Sites'), t('文档', 'Documents')]} />}>
      <div className="q-list q-compact">
        {rows.map((r, i) => (
          <button key={i} className={cx('q-row is-interactive')}>
            {r.icon}
            <span className="row g-s grow" style={{ flex: '1 1 0' }}>
              <span className="ellipsis">{r.name}</span>
            </span>
            <RankBar split={r.split} max={max} />
            <span className="num c-2" style={{ minWidth: 0 }}>
              {fmtDur(r.min, lang)}
            </span>
          </button>
        ))}
      </div>
    </Card>
  )
}

function AwayCard() {
  const t = useT()
  const { effW } = useLayout()
  const rows = [
    ['15:12 – 15:32', t('20 分', '20m'), t('空闲', 'Idle')],
    ['12:08 – 12:52', t('44 分', '44m'), t('锁屏', 'Locked')],
  ]
  return (
    <Card list title={t('待标注的离开', 'Unlabeled time away')} desc={t('15 分钟以上、尚未标注的离开', 'Idle or locked for 15+ min, not yet labeled')}>
      <div className="q-list q-compact">
        {rows.map(([range, dur, kind], i) => (
          <div key={i} className="q-row wrap" style={{ rowGap: 4, paddingTop: 6, paddingBottom: 6 }}>
            <span className="col" style={{ flex: '1 1 120px' }}>
              <span className="num">{range}</span>
              <span className="t-caption c-2">
                {dur} · {kind}
              </span>
            </span>
            <span className="row g-xs wrap">
              <Btn compact>{t('休息', 'Break')}</Btn>
              <Btn compact>{t('会议', 'Meeting')}</Btn>
              {effW > 380 && <Btn compact>{t('阅读思考', 'Reading')}</Btn>}
              <Btn compact kind="subtle" icon={<MoreHorizontal20Regular />} title={t('更多：忽略、其他…', 'More: ignore, other…')} />
            </span>
          </div>
        ))}
      </div>
    </Card>
  )
}

function LowerCards() {
  const { effW } = useLayout()
  return (
    <div className={cx('q-cols', effW < 720 && 'is-stacked')}>
      <div style={{ flex: '3 1 0' }}>
        <RankCard />
      </div>
      <div style={{ flex: '2 1 0' }}>
        <AwayCard />
      </div>
    </div>
  )
}

function LoadingBody() {
  return (
    <>
      <Overview loading />
      <section className="q-section">
        <div className="row g-m">
          <Skel w={96} h={24} />
          <span className="grow" />
          <Skel w={180} h={24} />
        </div>
        <Skel h={28} />
        {[0, 1, 2, 3, 4].map((i) => (
          <div key={i} className="row g-m">
            <Skel w={132} h={12} />
            <Skel h={16} grow />
          </div>
        ))}
      </section>
      <section className="q-section">
        <Skel w={96} h={24} />
        <Skel h={140} />
      </section>
      <div className="q-cols">
        <Skel h={220} r={8} />
        <Skel h={220} r={8} />
      </div>
    </>
  )
}

/* ---------- Panels ---------- */
export function DetailPanel({ menu }: { menu?: boolean }) {
  const t = useT()
  const { lang } = useEnv()
  const app = appByKey('vscode')
  const segs = SEGMENTS.filter((s) => s.app === 'vscode' && s.state === 'active').slice(0, 4)
  return (
    <Panel
      icon={<AppIcon app={app} />}
      title="Visual Studio Code"
      subtitle={`code.exe · ${t('今天', 'today')} ${fmtDur(245, lang)}`}
      footer={
        <>
          <Anchor top flyout={menu ? <Menu width={220} items={[{ label: t('创建隐私规则…', 'Create privacy rule…'), icon: <ShieldLock20Regular /> }, { label: t('删除这款应用的数据…', 'Delete this app’s data…'), icon: <Delete20Regular /> }]} /> : undefined}>
            <Btn icon={<MoreHorizontal20Regular />} title={t('更多操作', 'More actions')} />
          </Anchor>
          <span className="spacer" />
          <Btn kind="primary" after={<ChevronDown16Regular />}>
            {t('归类为…', 'Categorize as…')}
          </Btn>
        </>
      }
    >
      <PanelSection title={t('近 7 天', 'Last 7 days')}>
        <MiniBars cat="dev" values={[0, 0, 0, 0, 0, 0, 245].map((v, i) => (i < 6 ? [210, 260, 0, 300, 120, 50][i] : v))} labels={t('二 三 四 五 六 日 一', 'Tu We Th Fr Sa Su Mo').split(' ')} todayIdx={6} />
      </PanelSection>
      <PanelSection title={t('片段', 'Segments')} actions={<span className="t-caption c-2">{t('共 9 段', '9 total')}</span>}>
        <div className="q-list q-compact" style={{ margin: '0 -12px' }}>
          {segs.map((s, i) => (
            <button key={i} className="q-row is-interactive" style={{ alignItems: 'flex-start', paddingTop: 6, paddingBottom: 6 }}>
              <span className="col grow">
                <span className="row g-s">
                  <span className="num">
                    {String(Math.floor(s.s / 60)).padStart(2, '0')}:{String(s.s % 60).padStart(2, '0')} – {String(Math.floor(s.e / 60)).padStart(2, '0')}:{String(s.e % 60).padStart(2, '0')}
                  </span>
                  <span className="c-2 num ml-auto">{fmtDur(s.e - s.s, lang)}</span>
                </span>
                <span className="t-caption c-2 ellipsis">{s.title ?? 'quartz'}</span>
                <span className="row g-xs t-caption c-3">
                  <CatDot cat={s.cat} /> {t('开发 · 规则', 'Development · rule')}
                </span>
              </span>
            </button>
          ))}
        </div>
        <span className="t-caption c-2">{t('间隔不足 1 分钟的相同片段已合并显示。', 'Identical segments less than 1 min apart are shown merged.')}</span>
      </PanelSection>
      <PanelSection title={t('常见标题', 'Common titles')}>
        {[
          ['timeline.rs — quartz', 96],
          ['main.rs — quartz', 58],
          ['quartz-rules.toml', 15],
        ].map(([n, m]) => (
          <div key={n} className="row g-m">
            <span className="ellipsis grow">{n}</span>
            <RankBar split={[[n === 'quartz-rules.toml' ? 'none' : 'dev', m as number]]} max={96} />
            <span className="num c-2" style={{ width: 48, textAlign: 'right' }}>
              {fmtDur(m as number, lang)}
            </span>
          </div>
        ))}
      </PanelSection>
      <PanelSection title={t('为什么归为“开发”', 'Why “Development”')}>
        <div className="q-well col g-s">
          <div className="row g-s wrap">
            <span className="t-strong">{t('VS Code 算开发', 'VS Code is development')}</span>
            <Chip tone="success">{t('生效', 'Active')}</Chip>
          </div>
          <span className="t-caption c-2">{t('内置分类 · 优先级 50', 'Built-in classification · priority 50')}</span>
          <code className="t-mono t-caption" style={{ overflowWrap: 'anywhere' }}>
            app.exe_name equals "code.exe"
          </code>
          <span className="t-caption c-2">{t('实际值：code.exe', 'Actual value: code.exe')}</span>
        </div>
        <span className="t-caption c-2">{t('未被遮蔽：没有其他规则命中。', 'Not shadowed: no other rule matched.')}</span>
      </PanelSection>
    </Panel>
  )
}

function AnnotationsPanel() {
  const t = useT()
  const items: { type: string; range: string; cat?: CatKey; label: string; note?: string }[] = [
    { type: t('离线活动', 'Offline'), range: '12:08 – 12:52', cat: 'comm', label: t('午饭和产品讨论', 'Lunch & product chat'), note: t('讨论了时间轴缩放方案', 'Discussed timeline zoom') },
    { type: t('分类覆盖', 'Override'), range: '12:52 – 13:20', cat: 'study', label: t('B站上的 Rust 讲座', 'Rust talk on Bilibili') },
    { type: t('备注', 'Note'), range: '16:27 – 16:37', label: t('换电脑重启', 'Rebooted laptop') },
  ]
  return (
    <Panel
      title={t('标注', 'Annotations')}
      subtitle={t('11月16日 · 3 条', 'Nov 16 · 3 items')}
      footer={
        <>
          <span className="spacer" />
          <Btn kind="primary" icon={<Add20Regular />}>
            {t('新建标注', 'New annotation')}
          </Btn>
        </>
      }
    >
      <div className="q-list" style={{ margin: '0 -12px' }}>
        {items.map((a, i) => (
          <button key={i} className="q-row is-interactive" style={{ alignItems: 'flex-start', paddingTop: 8, paddingBottom: 8 }}>
            <span className="col grow g-xxs">
              <span className="row g-s">
                <span className="num t-strong">{a.range}</span>
                <Chip>{a.type}</Chip>
              </span>
              <span className="ellipsis">{a.label}</span>
              {a.note && <span className="t-caption c-2 ellipsis">{a.note}</span>}
              {a.cat && (
                <span className="row">
                  <CatChip cat={a.cat} />
                </span>
              )}
            </span>
          </button>
        ))}
      </div>
    </Panel>
  )
}

export function CatPicker({ value, withNone = true }: { value: CatKey | null; withNone?: boolean }) {
  const t = useT()
  const keys: (CatKey | null)[] = [...(withNone ? [null] : []), 'dev', 'study', 'comm', 'ent', 'sys', 'browse', 'research']
  return (
    <div className="row wrap g-xs" role="radiogroup">
      {keys.map((k) => (
        <button key={k ?? 'x'} role="radio" aria-checked={value === k} className={cx('q-btn is-compact')} style={value === k ? { borderColor: 'var(--accent-fill)', boxShadow: 'inset 0 0 0 1px var(--accent-fill)' } : undefined}>
          {k ? <CatDot cat={k} size={10} /> : <i style={{ width: 10, height: 10, borderRadius: 2, border: '1px dashed var(--text-tertiary)' }} />}
          {k ? t(CATS[k].zh, CATS[k].en) : t('无', 'None')}
        </button>
      ))}
    </div>
  )
}

function AnnotateEditor() {
  const t = useT()
  return (
    <Panel
      back
      title={t('新建标注', 'New annotation')}
      subtitle={t('11月16日', 'Nov 16')}
      footer={
        <>
          <span className="spacer" />
          <Btn>{t('取消', 'Cancel')}</Btn>
          <Btn kind="primary">{t('保存', 'Save')}</Btn>
        </>
      }
    >
      <div className="q-form">
        <Field label={t('类型', 'Type')}>
          <Seg value={1} items={[t('分类覆盖', 'Override'), t('离线活动', 'Offline'), t('备注', 'Note')]} />
        </Field>
        <Field label={t('时间范围', 'Time range')} error={t('结束时间必须晚于开始时间。', 'End time must be later than start time.')}>
          <div className="row g-s">
            <Input value="15:12" mono width={88} label={t('开始', 'Start')} />
            <span className="c-2">–</span>
            <Input value="15:05" mono width={88} invalid active caret label={t('结束', 'End')} />
          </div>
        </Field>
        <Field label={t('分类', 'Category')}>
          <CatPicker value="study" />
        </Field>
        <Field label={t('标签', 'Label')}>
          <Input value={t('读论文', 'Reading papers')} suffix={<span className="t-caption c-3 num">{t('3 / 256', '14 / 256')}</span>} />
        </Field>
        <Field label={t('备注', 'Note')}>
          <TextArea placeholder={t('可选', 'Optional')} counter="0 / 4096" rows={3} />
        </Field>
      </div>
    </Panel>
  )
}

/* ---------- Screen ---------- */
export function TodayScreen({ state }: { state: TodayState }) {
  const t = useT()
  const past = state === 'emptyPast'
  const panel: ReactNode =
    state === 'detail' ? <DetailPanel /> : state === 'annotations' ? <AnnotationsPanel /> : state === 'annotate' ? <AnnotateEditor /> : undefined

  const meta: ReactNode = past ? (
    <span>{t('2026年11月12日 · 4 天前', 'Nov 12, 2026 · 4 days ago')}</span>
  ) : state === 'refreshing' ? (
    <span className="row g-s">
      <span>{t('2026年11月16日 周一', 'Monday, Nov 16, 2026')}</span>
      <span className="row g-xs c-2">
        · <Ring /> {t('正在更新…', 'Updating…')}
      </span>
    </span>
  ) : (
    <span>{t('2026年11月16日 周一', 'Monday, Nov 16, 2026')}</span>
  )

  const head = (
    <PageHead
      title={past ? t('11月12日 周四', 'Thu, Nov 12') : t('今天', 'Today')}
      meta={meta}
      actions={
        <>
          <DateNav past={past} calendar={state === 'calendar'} />
          <Btn icon={<NoteEdit20Regular />} state={state === 'annotations' ? 'pressed' : ''}>
            {t('标注', 'Annotations')}
            <span className="c-2 num">3</span>
          </Btn>
        </>
      }
    />
  )

  const banners =
    state === 'paused' ? (
      <InfoBar
        page
        sev="neutral"
        title={t('记录已暂停', 'Recording paused')}
        actions={
          <Btn icon={<Play20Regular />} compact>
            {t('恢复', 'Resume')}
          </Btn>
        }
      >
        {t('将于 15:30 自动恢复。暂停期间的时间不会出现在时间轴上。', 'Resumes automatically at 15:30. Paused time won’t appear on the timeline.')}
      </InfoBar>
    ) : state === 'writeFailed' ? (
      <InfoBar page sev="critical" title={t('记录写入失败', 'Couldn’t write records')}>
        {t('核心将重试保存。如果持续出现，请查看日志。', 'The core will retry. If this persists, check the logs.')}
      </InfoBar>
    ) : undefined

  let body: ReactNode
  if (state === 'loading') body = <LoadingBody />
  else if (state === 'empty')
    body = (
      <Empty
        icon={<Bed20Regular />}
        title={t('今天还没有活动记录', 'No activity recorded today')}
        desc={t('Quartz 正在记录。使用电脑一段时间后，这里会出现时间轴和统计。', 'Quartz is recording. Your timeline and stats will appear here as you use your PC.')}
        actions={
          <Chip tone="success" icon={<i style={{ width: 6, height: 6, borderRadius: 3, background: 'currentColor' }} />}>
            {t('正在记录', 'Recording')}
          </Chip>
        }
      />
    )
  else if (state === 'emptyPast')
    body = (
      <Empty
        icon={<CalendarLtr20Regular />}
        title={t('这一天没有活动记录', 'No activity on this day')}
        desc={t('电脑可能未开机，或 Quartz 没有运行。', 'Your PC may have been off, or Quartz wasn’t running.')}
        actions={
          <Btn kind="primary" icon={<ArrowUndo20Regular />}>
            {t('回到今天', 'Back to today')}
          </Btn>
        }
      />
    )
  else if (state === 'error')
    body = (
      <InfoBar
        sev="critical"
        title={t('无法加载这一天的数据', 'Couldn’t load this day')}
        actions={<Btn compact>{t('重试', 'Retry')}</Btn>}
      >
        {t('核心返回了无法识别的结果。', 'The core returned a result Quartz couldn’t read.')}{' '}
        <span className="t-mono t-caption c-2">invalid_response</span>
      </InfoBar>
    )
  else
    body = (
      <>
        <Overview />
        <TimelineSection state={state} />
        <HourlySection />
        <LowerCards />
      </>
    )

  return (
    <AppWindow nav="today" panel={panel}>
      <DashboardPage head={head} banners={banners}>
        {body}
      </DashboardPage>
    </AppWindow>
  )
}
