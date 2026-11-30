import type { ReactNode } from 'react'
import {
  Add20Regular,
  ArrowRight16Regular,
  Branch20Regular,
  CheckmarkCircle16Regular,
  ChevronDown16Regular,
  Circle16Regular,
  QuestionCircle16Regular,
  Lightbulb16Regular,
  TreeDeciduous20Regular,
} from '@fluentui/react-icons'
import { Btn, Card, Chip, Dialog, Empty, Field, InfoBar, Input, Radio, Seg, Select, TextArea, cx } from '../ui'
import { AppWindow, MasterDetailPage, Panel } from '../shell'
import { SelfHead } from './focus'

export type PolicyState = 'normal' | 'notLit' | 'empty' | 'settle' | 'settleEarly' | 'extinguish' | 'extinguishExpired' | 'form'
export const POLICY_STATES = [
  { id: 'normal', zh: '正常 · 今日已点亮' },
  { id: 'notLit', zh: '今日未点亮 · 可加入' },
  { id: 'settle', zh: '结算确认' },
  { id: 'settleEarly', zh: '提前结算' },
  { id: 'extinguish', zh: '熄灭确认' },
  { id: 'extinguishExpired', zh: '熄灭 · 预览过期' },
  { id: 'form', zh: '新建国策 · 自动检查' },
  { id: 'empty', zh: '空' },
]

const Today = ({ s }: { s: 'pending' | 'met' | 'suggest' | 'unknown' }) =>
  s === 'met' ? (
    <Chip icon={<CheckmarkCircle16Regular />}>今日满足</Chip>
  ) : s === 'suggest' ? (
    <Chip tone="accent" icon={<Lightbulb16Regular />}>
      建议满足 · 待确认
    </Chip>
  ) : s === 'unknown' ? (
    <Chip tone="muted" icon={<QuestionCircle16Regular />}>
      无法判断
    </Chip>
  ) : (
    <Chip tone="outline" icon={<Circle16Regular />}>
      今日待结算
    </Chip>
  )

const TREE = [
  { name: '23:30 前上床', meta: '被动 · 手动 · 累计 41 天', depth: 0, today: 'pending' as const, parent: true, selected: true },
  { name: '回家 15 分钟内洗澡', meta: '半被动 · 手动 · 累计 12 天', depth: 1, today: 'met' as const },
  { name: '工作时间不打开视频网站', meta: '被动 · 自动 · 累计 7 天', depth: 2, today: 'suggest' as const, newToday: true },
]

function PolicyTree() {
  return (
    <Card list title="已点亮" desc="3 个国策 · 新国策将挂在“23:30 前上床”下">
      <div className="q-list">
        {TREE.map((n) => (
          <button key={n.name} className={cx('q-tree-node', n.selected && 'is-selected')} style={{ paddingLeft: 4 + n.depth * 20, alignItems: 'flex-start', paddingTop: 6, paddingBottom: 6 }}>
            <span className="q-tree-toggle">{n.depth < 2 ? <ChevronDown16Regular /> : null}</span>
            <span className="col grow g-xxs">
              <span className="row g-s wrap">
                <span>{n.name}</span>
                {n.parent && <Chip icon={<Branch20Regular style={{ width: 12, height: 12 }} />}>父节点</Chip>}
                {n.newToday && <Chip tone="accent">今日点亮</Chip>}
              </span>
              <span className="t-caption c-2">{n.meta}</span>
              <span className="row">
                <Today s={n.today} />
              </span>
            </span>
          </button>
        ))}
      </div>
    </Card>
  )
}

function Library({ canJoin }: { canJoin: boolean }) {
  return (
    <Card list title="国策库" desc="未点亮或已熄灭的国策；累计天数会保留" actions={<Btn compact icon={<Add20Regular />}>新建国策</Btn>}>
      <div className="q-list">
        <div className="q-row" style={{ alignItems: 'flex-start', paddingTop: 8, paddingBottom: 8 }}>
          <span className="col grow">
            <span>每天阅读 20 分钟</span>
            <span className="t-caption c-2">主动 · 手动 · 累计 3 天</span>
          </span>
          <Btn compact kind={canJoin ? 'primary' : 'standard'} state={canJoin ? '' : 'disabled'} icon={<ArrowRight16Regular />}>
            加入树
          </Btn>
        </div>
        {!canJoin && <span className="t-caption c-2" style={{ padding: '0 12px 8px' }}>今日已点亮一个国策，明天可以再加入。</span>}
      </div>
    </Card>
  )
}

function PolicyDetail() {
  const hist = 'met met met unmet met met met met unknown met met met met none'.split(' ')
  return (
    <Card>
      <div className="row start g-m wrap">
        <div className="col grow g-xxs" style={{ minWidth: 200 }}>
          <span className="t-subtitle">23:30 前上床</span>
          <span className="row g-s wrap">
            <Chip>被动</Chip>
            <Chip>手动检查</Chip>
            <Chip icon={<Branch20Regular style={{ width: 12, height: 12 }} />}>父节点</Chip>
          </span>
        </div>
        <div className="row g-s">
          <Btn state="disabled" icon={<Branch20Regular />}>
            已设为父节点
          </Btn>
          <Btn>熄灭…</Btn>
        </div>
      </div>
      <span className="c-2">每天 23:30 前关灯上床。手机放在卧室外充电。</span>
      <div className="row wrap" style={{ gap: '8px 32px' }}>
        <span className="col">
          <span className="t-caption c-2">累计满足</span>
          <span className="row base g-xxs">
            <span className="t-title num">41</span>
            <span className="t-large c-2">天</span>
          </span>
        </span>
        <span className="col">
          <span className="t-caption c-2">点亮于</span>
          <span className="num">2026-09-28 · 根节点</span>
        </span>
        <span className="col">
          <span className="t-caption c-2">子节点</span>
          <span>2 个</span>
        </span>
      </div>
      <div className="col g-xs">
        <span className="t-caption c-2">最近 14 天</span>
        <span className="q-strip" aria-label="最近 14 天结算">
          {hist.map((h, i) => (
            <i key={i} className={h} />
          ))}
        </span>
        <span className="row g-m wrap t-caption c-2">
          <span className="row g-xs">
            <span className="q-strip">
              <i className="met" />
            </span>
            满足
          </span>
          <span className="row g-xs">
            <span className="q-strip">
              <i className="unmet" />
            </span>
            未满足
          </span>
          <span className="row g-xs">
            <span className="q-strip">
              <i className="unknown" />
            </span>
            无法判断
          </span>
          <span className="row g-xs">
            <span className="q-strip">
              <i className="none" />
            </span>
            待结算
          </span>
        </span>
      </div>
    </Card>
  )
}

function SettlePanel({ early }: { early?: boolean }) {
  const rows: { name: string; meta: string; val: number; suggest?: ReactNode }[] = [
    { name: '23:30 前上床', meta: '被动 · 手动', val: -1 },
    { name: '回家 15 分钟内洗澡', meta: '半被动 · 手动', val: 0 },
    {
      name: '工作时间不打开视频网站',
      meta: '被动 · 自动建议',
      val: 0,
      suggest: (
        <div className="col g-xxs">
          <span className="row">
            <Chip tone="accent" icon={<Lightbulb16Regular />}>
              建议结果：满足，等待你确认
            </Chip>
          </span>
          <span className="t-caption c-2">证据：命中活跃时长 0 分（09:00–18:00）</span>
        </div>
      ),
    },
    {
      name: '每天阅读 20 分钟',
      meta: '主动 · 自动建议',
      val: 2,
      suggest: (
        <div className="col g-xxs">
          <span className="row">
            <Chip tone="muted" icon={<QuestionCircle16Regular />}>
              建议结果：无法判断
            </Chip>
          </span>
          <span className="t-caption c-2">部分记录缺失或未覆盖评估窗口</span>
        </div>
      ),
    },
  ]
  return (
    <Panel
      title={early ? '提前结算今日' : '结算 11月15日'}
      subtitle={early ? '11月16日 · 4 个国策' : '昨日 · 4 个国策'}
      footer={
        <>
          <span className="spacer" />
          <Btn>稍后</Btn>
          <Btn kind="primary">确认结算</Btn>
        </>
      }
    >
      {early && <InfoBar sev="info">这是提前结算今日，之后仍可能发生新活动。</InfoBar>}
      {rows.map((r) => (
        <section key={r.name} className="col g-s">
          <span className="col">
            <span className="t-strong">{r.name}</span>
            <span className="t-caption c-2">{r.meta}</span>
          </span>
          {r.suggest}
          <Seg value={r.val} items={['满足', '未满足', '无法判断']} />
        </section>
      ))}
      <span className="t-caption c-2">“23:30 前上床”尚未选择结果。</span>
    </Panel>
  )
}

function PolicyForm() {
  return (
    <Panel
      title="新建国策"
      footer={
        <>
          <span className="spacer" />
          <Btn>取消</Btn>
          <Btn kind="primary">保存到国策库</Btn>
        </>
      }
    >
      <div className="q-form">
        <Field label="名称" required>
          <Input value="工作时间不打开视频网站" />
        </Field>
        <Field label="说明">
          <TextArea value="工作日 9:00–18:00 不打开视频网站。" counter="19 / 500" rows={2} />
        </Field>
        <Field label="类型" help="被动：不做某事；主动：去做某事">
          <Seg value={0} items={['被动', '半被动', '主动']} />
        </Field>
        <Field label="检查方式">
          <div className="col">
            <Radio desc="每日结算时由你确认">手动</Radio>
            <Radio desc="结算时按电脑记录自动判断">自动</Radio>
            <Radio on desc="给出建议结果和证据，由你确认">自动建议</Radio>
          </div>
        </Field>
        <Field label="依据的规则" help="从已有规则中选择“命中即不满足”的条件">
          <Select value="Study video portals · Study sites v3" width="100%" />
        </Field>
        <div className="q-well col g-xxs t-caption">
          <span className="c-2">将记录为</span>
          <span className="t-mono">user.study-sites/study-video-portals · v3</span>
          <span className="c-2">规则升级到新版本时会提示你确认是否跟随。</span>
        </div>
        <span className="row">
          <Btn kind="link" compact>
            在“分类与规则”中新建规则…
          </Btn>
        </span>
      </div>
    </Panel>
  )
}

export function PolicyScreen({ state }: { state: PolicyState }) {
  const lit = state !== 'notLit'
  const head = <SelfHead tab={1} actions={<Btn kind="primary">{state === 'settleEarly' ? '提前结算…' : '结算…'}</Btn>} />
  const banners =
    state === 'empty' ? undefined : lit ? (
      <InfoBar page sev="neutral" title="今日已点亮一个国策">
        “工作时间不打开视频网站”。明天可以再从国策库加入一个。
      </InfoBar>
    ) : (
      <InfoBar page sev="info" title="今天还可以点亮一个国策">
        从国策库加入，它会挂在当前父节点“23:30 前上床”下。
      </InfoBar>
    )
  const dialog =
    state === 'extinguish' || state === 'extinguishExpired' ? (
      <Dialog
        title="确认熄灭国策"
        actions={
          <>
            <Btn>取消</Btn>
            {state === 'extinguishExpired' ? <Btn kind="primary">重新预览</Btn> : <Btn kind="primary">熄灭 2 个国策</Btn>}
          </>
        }
      >
        <span className="c-2">以下国策将移回国策库，累计满足天数保留，之后可以重新加入树。</span>
        <div className="q-well col g-xs">
          <span className="row g-s">
            <TreeDeciduous20Regular />
            <span className="grow">回家 15 分钟内洗澡</span>
            <span className="t-caption c-2 num">12 天</span>
          </span>
          <span className="row g-s" style={{ paddingLeft: 28 }}>
            <span className="grow">工作时间不打开视频网站</span>
            <span className="t-caption c-2 num">7 天</span>
          </span>
        </div>
        {state === 'extinguishExpired' ? <InfoBar sev="caution">预览已过期，树在此期间有变化。请重新预览。</InfoBar> : <span className="t-caption c-3">预览生成于 21:14，5 分钟内有效。</span>}
      </Dialog>
    ) : undefined
  const panel = state === 'settle' || state === 'settleEarly' ? <SettlePanel early={state === 'settleEarly'} /> : state === 'form' ? <PolicyForm /> : undefined
  return (
    <AppWindow nav="self" panel={panel} dialog={dialog}>
      {state === 'empty' ? (
        <div className="q-page">
          {head}
          <div className="col" style={{ gap: 'var(--card-gap)' }}>
            <Card>
              <Empty compact icon={<TreeDeciduous20Regular />} title="暂无已点亮国策" desc="请从国策库加入。每天最多点亮一个，熄灭时累计天数保留。" />
            </Card>
            <Library canJoin />
          </div>
        </div>
      ) : (
        <MasterDetailPage head={head} banners={banners} masterW={380} master={<><PolicyTree /><Library canJoin={!lit} /></>} detail={<PolicyDetail />} />
      )}
    </AppWindow>
  )
}
