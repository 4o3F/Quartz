import { CalendarLtr20Regular, ChevronDown16Regular, ChevronLeft20Regular, ChevronRight20Regular, DataBarVertical20Regular } from '@fluentui/react-icons'
import { useT } from '../ctx'
import { WEEK, type CatKey } from '../data'
import { Btn, Empty, InfoBar, PageHead, Progress, SectionHead, Skel } from '../ui'
import { Legend, LineChart, LineLegend, StackedBars } from '../charts'
import { AppWindow, DashboardPage } from '../shell'

export type WeekState = 'normal' | 'loading' | 'empty' | 'error'
export const WEEK_STATES = [
  { id: 'normal', zh: '正常' },
  { id: 'loading', zh: '加载 · 4/6 天' },
  { id: 'empty', zh: '空' },
  { id: 'error', zh: '错误' },
]

const ORDER: CatKey[] = ['dev', 'study', 'comm', 'ent', 'browse', 'none']

export function WeekScreen({ state }: { state: WeekState }) {
  const t = useT()
  const total = WEEK.reduce((a, d) => a + (d.hours ?? 0), 0) * 60
  const totals = ORDER.map((k) => [k, WEEK.reduce((a, d) => a + (d.cats[k] ?? 0), 0) * 60] as [CatKey, number]).filter(([, v]) => v > 0)
  const xlabels = WEEK.map((d) => (
    <span className="col" style={{ alignItems: 'center' }}>
      <span style={{ color: d.date === '11/21' ? 'var(--text-primary)' : undefined }}>{d.zh}</span>
      <span>{d.date}</span>
    </span>
  ))
  const head = (
    <PageHead
      title="本周"
      meta={
        state === 'loading' ? (
          <span>11月16日 – 11月22日 · 正在计算…</span>
        ) : state === 'empty' ? (
          <span>11月9日 – 11月15日 · 无记录</span>
        ) : (
          <span className="num">
            11月16日 – 11月22日 · 共 {Math.floor(total / 60)} 小时 {Math.round(total % 60)} 分
          </span>
        )
      }
      actions={
        <div className="row g-s wrap">
          <div className="row g-xs">
            <Btn kind="subtle" icon={<ChevronLeft20Regular />} title="上一周" />
            <Btn icon={<CalendarLtr20Regular />} after={<ChevronDown16Regular />}>
              {state === 'empty' ? '11月9日 – 11月15日' : '11月16日 – 11月22日'}
            </Btn>
            <Btn kind="subtle" icon={<ChevronRight20Regular />} title="下一周" state={state === 'empty' ? '' : 'disabled'} />
          </div>
          <Btn state={state === 'empty' ? '' : 'disabled'}>本周</Btn>
        </div>
      }
    />
  )
  let body
  if (state === 'loading')
    body = (
      <>
        <div className="col g-xs" role="status">
          <div className="row between t-caption c-2">
            <span>正在计算 4/6 天</span>
            <span className="num">67%</span>
          </div>
          <Progress value={67} />
        </div>
        <section className="q-section">
          <Skel w={160} h={24} />
          <Skel h={200} />
          <div className="row g-l">
            <Skel w={90} />
            <Skel w={90} />
            <Skel w={90} />
          </div>
        </section>
        <section className="q-section">
          <Skel w={200} h={24} />
          <Skel h={160} />
        </section>
      </>
    )
  else if (state === 'empty')
    body = <Empty icon={<DataBarVertical20Regular />} title="这一周没有活动记录" desc="电脑可能未开机，或 Quartz 没有运行。" actions={<Btn kind="primary">回到本周</Btn>} />
  else if (state === 'error')
    body = (
      <InfoBar sev="critical" title="无法加载本周数据" actions={<Btn compact>重试</Btn>}>
        核心未在 2 秒内返回结果。 <span className="t-mono t-caption c-2">timeout</span>
      </InfoBar>
    )
  else
    body = (
      <>
        <section className="q-section">
          <SectionHead title="每日分类时长" />
          <StackedBars
            ariaLabel="每日分类时长"
            height={200}
            max={10}
            maxBar={56}
            ticks={[
              { v: 0, label: '0' },
              { v: 4, label: '4' },
              { v: 8, label: '8 小时' },
            ]}
            bars={WEEK.map((d) => ({ segs: ORDER.filter((k) => d.cats[k]).map((k) => [k, d.cats[k]!] as [CatKey, number]), future: d.hours === null }))}
            xlabels={xlabels}
          />
          <Legend data={totals} />
          <span className="t-caption c-3">周三无记录 · 周日为未来日期（虚线占位）</span>
        </section>
        <section className="q-section">
          <SectionHead title="每日专注与分心占比" />
          <LineLegend
            items={[
              { name: '专注占比', marker: 'circle' },
              { name: '分心占比', marker: 'square', dashed: true },
            ]}
          />
          <LineChart
            series={[
              { name: '专注占比', values: WEEK.map((d) => d.focus), marker: 'circle' },
              { name: '分心占比', values: WEEK.map((d) => d.distract), marker: 'square', dashed: true },
            ]}
            xlabels={xlabels}
          />
          <span className="t-caption c-3">没有记录的日子折线断开，不按 0 连接。</span>
        </section>
      </>
    )
  return (
    <AppWindow nav="week">
      <DashboardPage head={head}>{body}</DashboardPage>
    </AppWindow>
  )
}
