import type { ReactNode } from 'react'
import {
  Add20Regular,
  Desktop20Regular,
  Gavel20Regular,
  MoreHorizontal20Regular,
  PersonWalking20Regular,
  Play20Regular,
  Checkmark20Regular,
  CalendarClock20Regular,
  TargetArrow20Regular,
  Copy20Regular,
} from '@fluentui/react-icons'
import { useEnv, useLayout, useT } from '../ctx'
import { Anchor, Btn, Card, CatChip, Check, Chip, Dialog, Empty, Field, InfoBar, Input, KV, PageHead, Progress, Radio, Ring, Seg, Skel, Tabs, TextArea, cx } from '../ui'
import { AppWindow, DashboardPage, Panel, PanelSection } from '../shell'

type ChainState = 'idle' | 'reserved' | 'focus' | 'pending'
interface Chain {
  key: string
  name: [string, string]
  node: number
  gen: number
  where: 'pc' | 'away'
  task: [string, string]
  sign: [string, string]
  reserve?: [string, string]
  hier?: [string, string]
  pips?: [number, number]
  subchain?: number
}
const CHAINS: Record<string, Chain> = {
  deep: {
    key: 'deep',
    name: ['深度工作', 'Deep work'],
    node: 12,
    gen: 3,
    where: 'pc',
    task: ['固定 45 分钟', 'Fixed 45 min'],
    sign: ['戴上降噪耳机并打开计时', 'Put on noise-cancelling headphones and start the timer'],
    reserve: ['单级预约 15 分钟', 'Reserve 15 min'],
    hier: ['第 1 级 · 第 4 组 · 组内', 'Level 1 · group 4 ·'],
    pips: [2, 3],
    subchain: 4,
  },
  run: {
    key: 'run',
    name: ['晨跑', 'Morning run'],
    node: 5,
    gen: 1,
    where: 'away',
    task: ['开放式', 'Open-ended'],
    sign: ['换上跑鞋', 'Put on running shoes'],
    reserve: ['两级预约 · 每次 5 分钟', 'Two-stage reserve · 5 min each'],
    subchain: 2,
  },
  words: { key: 'words', name: ['背单词', 'Vocabulary'], node: 31, gen: 1, where: 'pc', task: ['固定 20 分钟', 'Fixed 20 min'], sign: ['打开单词本并把手机翻过来', 'Open the word list and flip the phone over'] },
}

function ChainCard({ chain, state, startFlyout }: { chain: Chain; state: ChainState; startFlyout?: boolean }) {
  const t = useT()
  const T = (p: [string, string]) => t(p[0], p[1])
  const chip =
    state === 'focus' ? (
      <Chip tone="solid">{t('专注中', 'In focus')}</Chip>
    ) : state === 'reserved' ? (
      <Chip tone="accent">{t('预约中', 'Reserved')}</Chip>
    ) : state === 'pending' ? (
      <Chip tone="caution">{t('待裁决', 'Needs ruling')}</Chip>
    ) : (
      <Chip>{t('待开始', 'Ready')}</Chip>
    )

  let block: ReactNode
  let primary: ReactNode
  let secondary: ReactNode
  let menu: string[]
  if (state === 'idle') {
    block = (
      <div className="col g-xxs">
        <span className="t-caption c-2">{t('标志', 'Ritual')}</span>
        <span>“{T(chain.sign)}”</span>
      </div>
    )
    primary = (
      <Anchor top flyout={startFlyout ? <StartFlyout chain={chain} /> : undefined}>
        <Btn kind="primary" icon={<Play20Regular />} state={startFlyout ? 'pressed' : ''}>
          {t('开始任务', 'Start task')}
        </Btn>
      </Anchor>
    )
    secondary = chain.reserve ? <Btn icon={<CalendarClock20Regular />}>{t('预约', 'Reserve')}</Btn> : null
    menu = [t('编辑链', 'Edit chain')]
  } else if (state === 'reserved') {
    block = (
      <div className="col g-xxs">
        <span className="t-caption c-2">{t('预约阶段 1/2', 'Reservation stage 1/2')}</span>
        <span className="num">{t('截止 21:15 · 剩余 12 分钟', 'Due 21:15 · 12 min left')}</span>
        <span className="t-caption c-3">{t('打开页面时计算', 'As of when this page opened')}</span>
      </div>
    )
    primary = <Btn kind="primary">{t('发出即时信号', 'Send instant signal')}</Btn>
    secondary = <Btn icon={<Play20Regular />}>{t('开始任务', 'Start task')}</Btn>
    menu = [t('报告偏离…', 'Report a slip…'), t('编辑链', 'Edit chain')]
  } else if (state === 'focus') {
    const fixed = chain.where === 'pc'
    block = (
      <div className="col g-xs">
        <span>“{t('完成时间轴拖选交互', 'Finish timeline drag-select')}”</span>
        <span className="row g-s wrap t-caption c-2">
          <Chip>{t('突击', 'Assault')}</Chip>
          <span className="num">{fixed ? t('剩余 23 分钟 · 21:40 结束', '23 min left · ends 21:40') : t('已持续 18 分钟', 'Running for 18 min')}</span>
        </span>
        {fixed && <Progress value={49} />}
        <span className="t-caption c-3">{t('打开页面时计算', 'As of when this page opened')}</span>
      </div>
    )
    primary = fixed ? null : (
      <Btn kind="primary" icon={<Checkmark20Regular />}>
        {t('完成并记录节点', 'Complete & record node')}
      </Btn>
    )
    secondary = fixed ? <span className="t-caption c-2">{t('到时自动记录 #13', 'Records #13 automatically when time is up')}</span> : null
    menu = [t('报告偏离…', 'Report a slip…'), t('放弃本次任务…', 'Abandon this task…')]
  } else {
    block = (
      <div className="col g-xxs">
        <span className="t-caption c-2">{t('1 条待裁决', '1 item to rule on')}</span>
        <span className="num">{chain.key === 'deep' ? t('21:02 · 监视器 · bilibili.com 2 分 15 秒', '21:02 · Monitor · bilibili.com 2m 15s') : t('20:40 · 你的报告 · 中途停下接电话', '20:40 · Your report · stopped to take a call')}</span>
      </div>
    )
    // The page-level InfoBar already carries the accent "Open ruling…"; cards use a standard button.
    primary = <Btn icon={<Gavel20Regular />}>{t('裁决这条…', 'Rule on this…')}</Btn>
    secondary = null
    menu = [t('编辑链', 'Edit chain')]
  }

  return (
    <Card style={{ minWidth: 0 }}>
      <div className="row g-s">
        <span className="t-strong ellipsis">{T(chain.name)}</span>
        {chip}
        <span className="ml-auto">
          <Btn kind="subtle" compact icon={<MoreHorizontal20Regular />} title={menu.join(' / ')} />
        </span>
      </div>
      <div className="row base g-s wrap">
        <span className="t-title num">#{chain.node}</span>
        <span className="c-2">{t(`第 ${chain.gen} 代`, `Gen ${chain.gen}`)}</span>
        {chain.pips && (
          <span className="row g-s ml-auto t-caption c-2">
            {T(chain.hier!)}
            <span className="q-pips" aria-label={`${chain.pips[0]}/${chain.pips[1]}`}>
              {Array.from({ length: chain.pips[1] }).map((_, i) => (
                <i key={i} className={i < chain.pips![0] ? 'on' : ''} />
              ))}
            </span>
          </span>
        )}
      </div>
      <span className="row g-s wrap t-caption c-2">
        <span className="row g-xs">
          {chain.where === 'pc' ? <Desktop20Regular style={{ width: 14, height: 14 }} /> : <PersonWalking20Regular style={{ width: 14, height: 14 }} />}
          {chain.where === 'pc' ? t('电脑上', 'On PC') : t('离开电脑', 'Away from PC')}
        </span>
        <span>·</span>
        <span>{T(chain.task)}</span>
        {chain.reserve && (
          <>
            <span>·</span>
            <span>{T(chain.reserve)}</span>
          </>
        )}
        {chain.subchain && (
          <>
            <span>·</span>
            <span className="num">{t(`预约链 #${chain.subchain}`, `Reservation chain #${chain.subchain}`)}</span>
          </>
        )}
      </span>
      <div className="q-well">{block}</div>
      {(primary || secondary) && (
        <div className="row g-s wrap">
          {primary}
          {secondary}
        </div>
      )}
    </Card>
  )
}

function StartFlyout({ chain }: { chain: Chain }) {
  const t = useT()
  return (
    <div className="q-flyout" style={{ width: 300, padding: 16, gap: 12 }} role="dialog">
      <span className="t-strong">{t(`开始“${chain.name[0]}” #${chain.node}`, `Start “${chain.name[1]}” #${chain.node}`)}</span>
      <Field label={t('目标声明（可选）', 'Goal (optional)')}>
        <Input active caret value={t('复习第 7 单元', 'Review unit 7')} />
      </Field>
      <div className="row g-s end">
        <Btn>{t('取消', 'Cancel')}</Btn>
        <Btn kind="primary">{t('开始', 'Start')}</Btn>
      </div>
    </div>
  )
}

function Review() {
  const t = useT()
  const rows: [ReactNode, string, string, string][] = [
    [<Chip>{t('完成节点', 'Node')}</Chip>, '19:12', t('深度工作 #11 · 45 分钟', 'Deep work #11 · 45 min'), t('计时', 'Timer')],
    [<Chip>{t('裁决记录', 'Ruling')}</Chip>, '17:40', t('判允许：查阅 MDN 文档属于任务内', 'Allowed: reading MDN docs is part of the task'), t('你', 'You')],
    [<Chip>{t('协议记录', 'Protocol')}</Chip>, '08:12', t('晨跑预约 · 第 1 阶段', 'Morning run reserved · stage 1'), t('手机 · 跑步检测', 'Phone · run detection')],
  ]
  return (
    <Card
      list
      title={t('当日复盘', 'Today’s review')}
      actions={
        <>
          <span className="t-caption c-2 num">{t('国策已结算 3/5', 'Policies settled 3/5')}</span>
          <Btn compact>{t('提前结算…', 'Settle early…')}</Btn>
        </>
      }
    >
      <div className="q-list q-compact">
        {rows.map(([chip, time, text, src], i) => (
          <div key={i} className="q-row is-interactive wrap" style={{ rowGap: 2 }}>
            <span className="num c-2" style={{ width: 44 }}>
              {time}
            </span>
            {chip}
            <span className="grow ellipsis" style={{ minWidth: 160 }}>
              {text}
            </span>
            <span className="t-caption c-3">{src}</span>
          </div>
        ))}
      </div>
    </Card>
  )
}

/* ---------- Chain form (one-step save) ---------- */
function ChainForm({ errors }: { errors?: boolean }) {
  const t = useT()
  return (
    <Panel
      title={t('新建链', 'New chain')}
      footer={
        <>
          <span className="spacer" />
          <Btn>{t('取消', 'Cancel')}</Btn>
          <Btn kind="primary">{t('保存链', 'Save chain')}</Btn>
        </>
      }
    >
      <div className="q-form">
        <span className="q-form-group-title t-strong">{t('基本', 'Basics')}</span>
        <Field label={t('名称', 'Name')} required>
          <Input value={t('深度工作', 'Deep work')} />
        </Field>
        <Field label={t('标志说明', 'Ritual')} required help={t('开始任务前的固定动作，也就是你的“神圣座位”', 'The fixed action that starts each task — your “sacred seat”')}>
          <TextArea value={t('戴上降噪耳机并打开计时', 'Put on noise-cancelling headphones and start the timer')} counter="11 / 200" rows={2} />
        </Field>
        <div className="divider" />
        <span className="q-form-group-title t-strong">{t('任务', 'Task')}</span>
        <Field label={t('任务类型', 'Task type')}>
          <Seg value={0} items={[t('固定时长', 'Fixed length'), t('开放式', 'Open-ended')]} />
        </Field>
        <Field label={t('时长', 'Length')} help={t('分钟，或“分:秒”', 'Minutes, or “min:sec”')} error={errors ? t('请输入正数时长；秒数须小于 60。', 'Enter a positive length; seconds must be under 60.') : undefined}>
          <Input value={errors ? '45:75' : '45'} width={120} invalid={errors} mono suffix={<span className="t-caption c-3">{t('分钟', 'min')}</span>} />
        </Field>
        <Field label={t('在哪里进行', 'Where')}>
          <Seg value={0} items={[t('电脑上', 'On PC'), t('离开电脑', 'Away from PC')]} />
        </Field>
        <Field label={t('默认单元类型标签', 'Default unit label')} help={t('可选', 'Optional')}>
          <Input value={t('突击', 'Assault')} />
        </Field>
        <Field label={t('层级元数', 'Hierarchy')} help={t('如 3,3：每 3 个单元成一组，每 3 组成更高一级。留空则不分层', 'e.g. 3,3 — 3 units per group, 3 groups per level. Leave empty for none')} error={errors ? t('每级元数须为正整数。', 'Each level must be a positive whole number.') : undefined}>
          <Input value={errors ? '3,0' : '3,3'} width={120} mono invalid={errors} />
        </Field>
        <div className="divider" />
        <span className="q-form-group-title t-strong">{t('预约', 'Reservation')}</span>
        <Field label={t('预约方式', 'Reservation')}>
          <Seg value={1} items={[t('不配置', 'None'), t('单级', 'One stage'), t('两级', 'Two stages')]} />
        </Field>
        <Field label={t('首阶段期限', 'Stage 1 deadline')} help={t('发出预约后，须在此时间内开始', 'Start within this time after reserving')}>
          <Input value="15" width={120} mono suffix={<span className="t-caption c-3">{t('分钟', 'min')}</span>} />
        </Field>
        <Field label={t('每次分钟数（可选）', 'Minutes per unit (optional)')} help={t('参数化预约：做 n 下动作就是 n × 此值分钟', 'Parameterized: n actions = n × this many minutes')}>
          <Input placeholder={t('不使用', 'Not used')} width={120} mono />
        </Field>
        <span className="t-caption c-2">{t('链与预约定义一起保存。', 'The chain and its reservation are saved together.')}</span>
      </div>
    </Panel>
  )
}

/* ---------- Ruling panel ---------- */
export type RulingState = 'choose' | 'fail' | 'allow' | 'preview' | 'expired' | 'evLoading' | 'evPartial' | 'evDeleted' | 'submitting' | 'handled' | 'failed' | 'loadFailed' | 'brief'
export const RULING_STATES: { id: RulingState; zh: string }[] = [
  { id: 'choose', zh: '待选择' },
  { id: 'fail', zh: '判失败' },
  { id: 'allow', zh: '判允许 · 判例' },
  { id: 'preview', zh: '判允许 · 机器条件预览' },
  { id: 'expired', zh: '预览已过期' },
  { id: 'evLoading', zh: '证据加载中' },
  { id: 'evPartial', zh: '证据部分缺失' },
  { id: 'evDeleted', zh: '原始记录已删除' },
  { id: 'submitting', zh: '提交中' },
  { id: 'handled', zh: '已被处理' },
  { id: 'failed', zh: '操作未完成' },
  { id: 'loadFailed', zh: '加载失败' },
  { id: 'brief', zh: '复制情况说明' },
]

function Step({ n, title, children }: { n: number; title: string; children: ReactNode }) {
  return (
    <section className="q-panel-section">
      <div className="q-panel-section__title">
        <span className="col center" style={{ width: 20, height: 20, borderRadius: 10, border: '1px solid var(--stroke-control-strong)', alignItems: 'center', fontSize: 'calc(12px * var(--ts))' }}>
          {n}
        </span>
        <span className="t-strong grow">{title}</span>
      </div>
      {children}
    </section>
  )
}

export function RulingPanel({ state }: { state: RulingState }) {
  const t = useT()
  const outcome = state === 'fail' || state === 'submitting' ? 'fail' : ['allow', 'preview', 'expired'].includes(state) ? 'allow' : null
  const machine = state === 'preview' || state === 'expired'
  if (state === 'loadFailed' || state === 'handled')
    return (
      <Panel title={t('裁决', 'Ruling')} subtitle={t('深度工作', 'Deep work')} footer={<><span className="spacer" /><Btn>{t('关闭', 'Close')}</Btn>{state === 'loadFailed' && <Btn kind="primary">{t('重试', 'Retry')}</Btn>}</>}>
        {state === 'loadFailed' ? (
          <InfoBar sev="critical" title={t('无法加载这条待裁决', 'Couldn’t load this item')}>
            {t('请在核心可用时重试。', 'Try again when the core is available.')}
          </InfoBar>
        ) : (
          <InfoBar sev="neutral" title={t('无需再裁决', 'Nothing to rule on')}>
            {t('此事项已处理，或属于之前的链代次。', 'This item was already handled, or belongs to an earlier chain generation.')}
          </InfoBar>
        )}
      </Panel>
    )
  const footer = (
    <>
      <Btn kind="subtle" icon={<Copy20Regular />}>
        {t('复制情况说明…', 'Copy summary…')}
      </Btn>
      <span className="spacer" />
      {outcome === 'fail' ? (
        <Btn kind="primary" loading={state === 'submitting'}>
          {state === 'submitting' ? t('正在保存裁决…', 'Saving ruling…') : t('确认判失败', 'Confirm: not allowed')}
        </Btn>
      ) : outcome === 'allow' ? (
        <Btn kind="primary" state={state === 'expired' ? 'disabled' : ''}>
          {t('保存判例并允许', 'Save precedent & allow')}
        </Btn>
      ) : (
        <Btn kind="primary" state="disabled">
          {t('选择裁决结果', 'Choose an outcome')}
        </Btn>
      )}
    </>
  )
  return (
    <Panel title={t('裁决 · 深度工作', 'Ruling · Deep work')} subtitle={t('第 3 代 · 当前 #12 · 21:02 · 监视器', 'Gen 3 · now #12 · 21:02 · Monitor')} footer={footer}>
      {state === 'failed' && (
        <InfoBar sev="critical" title={t('操作未完成', 'Didn’t go through')}>
          {t('请核对当前状态后重试。', 'Check the current state and try again.')}
        </InfoBar>
      )}
      <Step n={1} title={t('发生了什么', 'What happened')}>
        <span>{t('“深度工作”进行到第 31 分钟时，打开了 bilibili.com，持续 2 分 15 秒，超过 15 秒宽限期。', 'At minute 31 of “Deep work”, bilibili.com was open for 2m 15s — past the 15-second grace period.')}</span>
      </Step>
      <Step n={2} title={t('证据', 'Evidence')}>
        {state === 'evLoading' ? (
          <div className="col g-s" role="status">
            <span className="row g-s c-2">
              <Ring /> {t('正在加载证据…', 'Loading evidence…')}
            </span>
            <Skel h={14} w="70%" />
            <Skel h={14} w="50%" />
          </div>
        ) : state === 'evDeleted' ? (
          <InfoBar sev="neutral">{t('关联的原始活动记录已删除，仍可完成文字裁决。', 'The original activity records were deleted. You can still rule with a written precedent.')}</InfoBar>
        ) : (
          <>
            {state === 'evPartial' && <InfoBar sev="caution">{t('部分证据缺失，此事项暂不能附加机器条件。', 'Some evidence is missing, so machine conditions can’t be attached.')}</InfoBar>}
            <div className="q-well">
              <KV
                rows={[
                  [t('应用', 'App'), 'Microsoft Edge'],
                  [t('标题', 'Title'), state === 'evPartial' ? <span className="c-2">{t('标题不可用，已隐藏标题级范围', 'Title unavailable; title-level scope hidden')}</span> : '【中字】Rust 异步运行时原理 - 哔哩哔哩'],
                  [t('域名', 'Domain'), 'bilibili.com'],
                  [t('分类', 'Category'), <CatChip cat="ent" />],
                  [t('持续', 'Duration'), t('2 分 15 秒', '2m 15s')],
                ]}
              />
            </div>
          </>
        )}
      </Step>
      <Step n={3} title={t('裁决', 'Ruling')}>
        <div className="col g-s" role="radiogroup">
          <button className={cx('q-choice', outcome === 'fail' && 'is-on')} role="radio" aria-checked={outcome === 'fail'}>
            <span className={cx('q-radio', outcome === 'fail' && 'is-on')} style={{ padding: 0, minHeight: 0 }}>
              <span className="q-radio__dot" style={{ marginTop: 0 }} />
            </span>
            <span className="col">
              <span className="t-strong">{t('判失败', 'Not allowed')}</span>
              <span className="t-caption c-2">{t('当前链将从 #1 重新开始，进入第 4 代。', 'This chain restarts from #1 as generation 4.')}</span>
            </span>
          </button>
          <button className={cx('q-choice', outcome === 'allow' && 'is-on')} role="radio" aria-checked={outcome === 'allow'}>
            <span className={cx('q-radio', outcome === 'allow' && 'is-on')} style={{ padding: 0, minHeight: 0 }}>
              <span className="q-radio__dot" style={{ marginTop: 0 }} />
            </span>
            <span className="col">
              <span className="t-strong">{t('判允许', 'Allowed')}</span>
              <span className="t-caption c-2">{t('写下判例。本代次内同类情况今后都允许（下必为例）。', 'Write a precedent. The same thing stays allowed for the rest of this generation.')}</span>
            </span>
          </button>
        </div>
      </Step>
      {outcome === 'allow' && (
        <Step n={4} title={t('判例', 'Precedent')}>
          <div className="col">
            <Radio desc={t('已复用 4 次', 'Reused 4 times')}>{t('查阅 MDN 文档属于任务内', 'Reading MDN docs is part of the task')}</Radio>
            <Radio desc={t('已复用 1 次', 'Reused once')}>{t('与导师的飞书沟通属于任务内', 'Messaging my advisor on Feishu is part of the task')}</Radio>
            <Radio on>{t('新写一条', 'Write a new one')}</Radio>
          </div>
          <TextArea value={t('观看与当前任务直接相关的技术讲解视频属于任务内', 'Watching a technical talk directly about the current task is part of the task')} counter="27 / 2000" rows={2} active={!machine} />
          <Check on={machine} desc={t('以后同类情况自动放行，不再产生待裁决', 'Auto-allow matching activity from now on')}>
            {t('附加机器条件', 'Attach a machine condition')}
          </Check>
          {machine && (
            <div className="col g-m" style={{ paddingLeft: 28 }}>
              <div className="col">
                <span className="t-caption c-2">{t('范围（越往下越宽）', 'Scope (wider further down)')}</span>
                <Radio on desc="【中字】Rust 异步运行时原理">{t('1 这个标题', '1 This title')}</Radio>
                <Radio desc={t('同一视频页', 'Same video page')}>{t('2 这个文档', '2 This document')}</Radio>
                <Radio desc="bilibili.com">{t('3 这个网站', '3 This site')}</Radio>
                <Radio desc="Microsoft Edge">{t('4 这个应用', '4 This app')}</Radio>
                <Radio desc={t('娱乐', 'Entertainment')}>{t('5 这个分类', '5 This category')}</Radio>
              </div>
              <div className="row g-m wrap">
                <Field label={t('连续上限', 'Max continuous')}>
                  <Input value="20" width={88} mono suffix={<span className="t-caption c-3">{t('分', 'min')}</span>} />
                </Field>
                <Field label={t('累计上限', 'Max total')}>
                  <Input placeholder={t('不限', 'None')} width={88} mono suffix={<span className="t-caption c-3">{t('分', 'min')}</span>} />
                </Field>
              </div>
              {state === 'expired' ? (
                <InfoBar sev="caution" actions={<Btn compact>{t('重新预览', 'Preview again')}</Btn>}>
                  {t('预览已过期，请重新预览后保存。', 'The preview expired. Preview again before saving.')}
                </InfoBar>
              ) : (
                <div className="q-well col g-s">
                  <span className="t-strong">{t('过去 30 天将放行 14 段，累计 3 小时 20 分', 'In the last 30 days this allows 14 segments, 3h 20m total')}</span>
                  <span className="t-caption c-2">{t('被时长上限截断：40 分', 'Trimmed by the time limit: 40m')}</span>
                  <div className="col g-xxs t-caption">
                    {[
                      ['11-14 20:31', 'Rust 异步运行时原理（上）', t('18 分', '18m')],
                      ['11-12 21:05', 'Tokio 调度器源码导读', t('20 分', '20m')],
                      ['11-09 22:10', 'Rust 异步运行时原理（下）', t('16 分', '16m')],
                    ].map(([d, n, m]) => (
                      <span key={d} className="row g-s">
                        <span className="num c-2">{d}</span>
                        <span className="ellipsis grow">{n}</span>
                        <span className="num c-2">{m}</span>
                      </span>
                    ))}
                  </div>
                  <span className="t-caption c-2">{t('包括条件未明确提及的应用或域名：2 段来自 Microsoft Edge 以外的浏览器。', 'Includes apps or domains the condition doesn’t name explicitly: 2 segments from browsers other than Edge.')}</span>
                </div>
              )}
            </div>
          )}
        </Step>
      )}
    </Panel>
  )
}

/* ---------- Screen ---------- */
export type FocusState = 'normal' | 'cards' | 'start' | 'empty' | 'form' | 'formError' | 'loading' | 'loadFailed' | 'conflict' | 'missing' | 'leave'
export const FOCUS_STATES: { id: FocusState; zh: string }[] = [
  { id: 'normal', zh: '正常 · 2 条待裁决' },
  { id: 'cards', zh: '链卡片四种状态' },
  { id: 'start', zh: '开始任务（目标声明）' },
  { id: 'form', zh: '新建链' },
  { id: 'formError', zh: '新建链 · 校验错误' },
  { id: 'leave', zh: '离开时有未保存改动' },
  { id: 'empty', zh: '空' },
  { id: 'loading', zh: '加载中' },
  { id: 'loadFailed', zh: '加载失败' },
  { id: 'conflict', zh: '版本冲突' },
  { id: 'missing', zh: '历史部分缺失' },
]

export function SelfHead({ tab, actions }: { tab: number; actions?: ReactNode }) {
  const t = useT()
  return <PageHead title={t('自控', 'Self-control')} meta={<span>{t('记录约定，由你裁决', 'Your commitments, your rulings')}</span>} actions={actions} tabs={<Tabs items={[t('专注与复盘', 'Focus & review'), t('国策树', 'Policy tree')]} value={tab} />} />
}

export function FocusScreen({ state, ruling }: { state: FocusState; ruling?: RulingState }) {
  const t = useT()
  const { effW } = useLayout()
  useEnv()
  const twoCol = effW >= 640
  const head = (
    <SelfHead
      tab={0}
      actions={
        <Btn icon={<Add20Regular />} state={state === 'form' || state === 'formError' ? 'pressed' : ''}>
          {t('新建链', 'New chain')}
        </Btn>
      }
    />
  )
  const pendingBar = (
    <InfoBar
      page
      sev="info"
      icon={<Gavel20Regular />}
      title={t('待裁决：2 条', 'To rule on: 2')}
      actions={
        <Btn kind="primary" compact>
          {t('打开裁决…', 'Open ruling…')}
        </Btn>
      }
    >
      {t('最近一条 21:02 · 监视器 · 深度工作', 'Latest 21:02 · Monitor · Deep work')}
    </InfoBar>
  )
  let banners: ReactNode = state === 'normal' || state === 'start' || state === 'form' || state === 'formError' || state === 'leave' || ruling ? pendingBar : undefined
  if (state === 'loadFailed')
    banners = (
      <InfoBar page sev="critical" title={t('加载或保存失败', 'Couldn’t load or save')} actions={<Btn compact>{t('重试', 'Retry')}</Btn>}>
        {t('请在核心可用时重试。', 'Try again when the core is available.')}
      </InfoBar>
    )
  if (state === 'conflict')
    banners = (
      <InfoBar page sev="caution" title={t('状态已更新', 'State changed')} actions={<Btn compact>{t('查看最新状态', 'Show latest')}</Btn>}>
        {t('请查看刷新后的状态再操作。', 'Review the refreshed state before continuing.')}
      </InfoBar>
    )
  if (state === 'missing')
    banners = (
      <InfoBar page sev="caution" title={t('部分历史已删除', 'Some history was deleted')}>
        {t('请处理保留的待裁决事项，或新建链继续；缺失节点不会补算。', 'Handle the remaining items, or start a new chain. Missing nodes won’t be recalculated.')}
      </InfoBar>
    )

  const cardStates: [Chain, ChainState][] =
    state === 'cards'
      ? [
          [CHAINS.deep, 'focus'],
          [CHAINS.run, 'reserved'],
          [CHAINS.words, 'idle'],
          [{ ...CHAINS.run, name: ['晨跑', 'Morning run'] }, 'pending'],
        ]
      : [
          [CHAINS.deep, 'pending'],
          [CHAINS.run, 'pending'],
          [CHAINS.words, 'idle'],
        ]

  let body: ReactNode
  if (state === 'loading')
    body = (
      <div className="row wrap" style={{ gap: 'var(--card-gap)' }}>
        {[0, 1, 2].map((i) => (
          <div key={i} className="q-card" style={{ flex: twoCol ? '0 1 calc(50% - 6px)' : '1 1 100%' }}>
            <Skel w={120} h={16} />
            <Skel w={80} h={32} />
            <Skel w="70%" h={12} />
            <Skel h={56} />
            <Skel w={110} h={32} />
          </div>
        ))}
      </div>
    )
  else if (state === 'empty')
    body = (
      <Empty
        icon={<TargetArrow20Regular />}
        title={t('暂无链', 'No chains yet')}
        desc={t('创建一条链后开始。每完成一次任务记一个节点。', 'Create a chain to begin. Each completed task adds a node.')}
        actions={
          <Btn kind="primary" icon={<Add20Regular />}>
            {t('新建链', 'New chain')}
          </Btn>
        }
      />
    )
  else
    body = (
      <>
        <section className="q-section">
          <div className="row wrap" style={{ gap: 'var(--card-gap)', alignItems: 'stretch' }}>
            {cardStates.map(([c, s], i) => (
              <div key={i} className="col" style={{ flex: twoCol ? '0 1 calc(50% - 6px)' : '1 1 100%', minWidth: 0 }}>
                <ChainCard chain={c} state={s} startFlyout={state === 'start' && c.key === 'words'} />
              </div>
            ))}
          </div>
        </section>
        {state !== 'loadFailed' && <Review />}
      </>
    )

  const panel = ruling ? <RulingPanel state={ruling === 'brief' ? 'allow' : ruling} /> : state === 'form' || state === 'formError' ? <ChainForm errors={state === 'formError'} /> : undefined
  const dialog =
    state === 'leave' ? (
      <Dialog
        title={t('放弃未保存的更改？', 'Discard unsaved changes?')}
        actions={
          <>
            <Btn>{t('放弃更改', 'Discard')}</Btn>
            <Btn kind="primary">{t('继续编辑', 'Keep editing')}</Btn>
          </>
        }
      >
        <span className="c-2">{t('“深度工作”的定义有改动尚未保存。', 'Changes to “Deep work” haven’t been saved.')}</span>
      </Dialog>
    ) : ruling === 'brief' ? (
      <Dialog
        width={560}
        title={t('复制情况说明', 'Copy summary')}
        actions={
          <>
            <Btn>{t('取消', 'Cancel')}</Btn>
            <Btn kind="primary" icon={<Copy20Regular />}>
              {t('复制', 'Copy')}
            </Btn>
          </>
        }
      >
        <span className="c-2">{t('纯文本，可在复制前编辑。不会发送到任何地方。', 'Plain text you can edit before copying. Nothing is sent anywhere.')}</span>
        <div className="q-input is-textarea is-active t-mono t-caption" style={{ whiteSpace: 'pre-wrap', lineHeight: 'calc(18px * var(--ts))' }}>
          {t(
            '我在用“链式时延协议”自我约束。\n链：深度工作（电脑上，固定 45 分钟），第 3 代，当前 #12。\n21:02，任务进行到第 31 分钟时，我打开了 bilibili.com 上的视频“【中字】Rust 异步运行时原理”，持续 2 分 15 秒。\n本代次已有判例：\n- 查阅 MDN 文档属于任务内（已复用 4 次）\n- 与导师的飞书沟通属于任务内（已复用 1 次）\n\n我的需求：',
            'I use a “chain delay protocol” to hold myself to commitments.\nChain: Deep work (on PC, fixed 45 min), generation 3, now #12.\nAt 21:02, 31 minutes in, I opened a video on bilibili.com, “Rust async runtime internals”, for 2m 15s.\nPrecedents this generation:\n- Reading MDN docs is part of the task (reused 4×)\n- Messaging my advisor on Feishu is part of the task (reused 1×)\n\nWhat I need:',
          )}
          <span className="q-caret" />
        </div>
      </Dialog>
    ) : undefined

  return (
    <AppWindow nav="self" panel={panel} dialog={dialog}>
      <DashboardPage head={head} banners={banners}>
        {body}
      </DashboardPage>
    </AppWindow>
  )
}
