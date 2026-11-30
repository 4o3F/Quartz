import { Doc, DocSection, Table } from './common'
import { PhaseMark, TrayMark, type TrayBadge, type TrayBase } from '../brand'

function Strip({ bg, ink, mono, label }: { bg: string; ink: string; mono?: boolean; label: string }) {
  const rows: [string, TrayBase, TrayBadge][] = [
    ['正在记录', 'rec', 'none'],
    ['已暂停 · 空心轮廓', 'paused', 'none'],
    ['隐私模式 · 左上遮挡条', 'privacy', 'none'],
    ['异常 · 左上警告', 'error', 'none'],
    ['专注中 · 右下实心圆点', 'rec', 'focus'],
    ['预约中 · 右下空心圆环', 'rec', 'reserved'],
    ['待裁决 · 右下空心菱形', 'rec', 'pending'],
    ['隐私 + 待裁决', 'privacy', 'pending'],
  ]
  return (
    <div className="col g-s" style={{ background: bg, color: ink, borderRadius: 8, padding: 16, border: '1px solid var(--stroke-card)' }}>
      <span className="t-caption" style={{ opacity: 0.7 }}>
        {label}
      </span>
      {rows.map(([l, b, bd]) => (
        <div key={l} className="row g-l">
          <span className="t-caption" style={{ width: 150 }}>
            {l}
          </span>
          {[16, 20, 24, 32].map((s) => (
            <span key={s} style={{ width: 40, display: 'flex', alignItems: 'center' }}>
              <TrayMark size={s} base={b} badge={bd} ink={ink} mono={mono} />
            </span>
          ))}
        </div>
      ))}
      <div className="row g-l t-caption" style={{ opacity: 0.6 }}>
        <span style={{ width: 150 }} />
        {[16, 20, 24, 32].map((s) => (
          <span key={s} style={{ width: 40 }}>
            {s}px
          </span>
        ))}
      </div>
    </div>
  )
}

type MI = { t: string; gray?: boolean; sub?: string; sep?: boolean; def?: boolean; indent?: boolean; check?: boolean }
function NativeMenu({ title, items }: { title: string; items: MI[] }) {
  return (
    <div className="col g-s" style={{ flex: '1 1 340px', minWidth: 0 }}>
      <span className="t-caption c-3">{title}</span>
      <div className="q-flyout" style={{ fontFamily: 'var(--font-text)', padding: '4px' }}>
        {items.map((it, i) =>
          it.sep ? (
            <div key={i} className="q-menu-sep" />
          ) : (
            <div key={i} className="row g-m" style={{ minHeight: 28, padding: '4px 12px', paddingLeft: it.indent ? 28 : 12, color: it.gray ? 'var(--text-disabled)' : undefined, fontWeight: it.def ? 600 : undefined }}>
              <span className="grow ellipsis">{it.t}</span>
              {it.sub && <span className="t-caption c-3 ellipsis" style={{ maxWidth: 180 }}>{it.sub} ▸</span>}
            </div>
          ),
        )}
      </div>
    </div>
  )
}

const Toast = ({ title, body, buttons, attribution }: { title: string; body: string; buttons: string[]; attribution?: string }) => (
  <div className="col g-m" style={{ width: 364, background: 'var(--bg-flyout)', border: '1px solid var(--stroke-surface)', borderRadius: 8, padding: 16, boxShadow: 'var(--shadow-28)' }}>
    <div className="row g-s t-caption c-2">
      <PhaseMark size={16} c="var(--text-primary)" />
      Quartz
      {attribution && <span className="c-3">· {attribution}</span>}
    </div>
    <div className="col g-xxs">
      <span className="t-strong">{title}</span>
      <span className="c-2">{body}</span>
    </div>
    <div className="row g-s">
      {buttons.map((b) => (
        <span key={b} className="q-btn grow">
          {b}
        </span>
      ))}
    </div>
  </div>
)

export function TrayDoc() {
  const base: MI[] = [
    { t: '今天 5h12m · 专注 62% · 分心 18%', gray: true },
    { t: '开发 2h40m · 学习 1h05m · 沟通 48m · 娱乐 39m', gray: true, indent: true },
    { sep: true, t: '' },
  ]
  const tail: MI[] = [
    { sep: true, t: '' },
    { t: '打开 Quartz', def: true },
    { t: '把刚才的 25 分钟记为', sub: '休息 / 会议 / 阅读思考 / 忽略' },
    { t: '暂停记录', sub: '15 分钟 / 1 小时 / 直到明天' },
    { t: '隐私模式', sub: '15 分钟 / 1 小时 / 直到明天' },
    { t: '保持计时', sub: '30 分钟 / 1 小时' },
    { sep: true, t: '' },
    { t: '浏览器扩展：已连接 2 个', gray: true },
    { t: '设置…' },
    { t: '退出 Quartz' },
  ]
  const more = (cur: string): MI => ({ t: '自控', sub: `预约 / 开始 / 即时信号 / 链：${cur}` })
  return (
    <Doc>
      <div className="col g-xs">
        <h1 className="t-title" style={{ margin: 0 }}>
          托盘与通知
        </h1>
        <span className="c-2">只决定内容：托盘菜单是 Win32 原生菜单，通知是系统 toast，外观由 Windows 决定。下方的外观仅用于阅读内容。</span>
      </div>

      <DocSection title="托盘图标与自控角标" desc="相位标志沿 45° 对角排布，左上和右下两个角天然留空，正好成为两个状态位：左上 = 系统状态（隐私、异常），右下 = 自控状态（实心圆、空心环、空心菱形）。每个状态位都从标志上挖出 1 单位的切口，在任何任务栏底色上都可读；已暂停用空心轮廓而不只是变灰。">
        <div className="row wrap g-l start">
          <Strip bg="#F3F3F3" ink="#1A1A1A" label="浅色任务栏" />
          <Strip bg="#202020" ink="#FFFFFF" label="深色任务栏" />
          <Strip bg="#000000" ink="#FFFFFF" mono label="单色 / 高对比度" />
        </div>
      </DocSection>

      <DocSection title="悬停提示（≤ 127 字符）" desc="两行：今天概况 + 当前状态。自控进行中时第二行改为自控状态，因为那是用户最可能想确认的事。时间在悬停时计算，不实时跳动。">
        <div className="row wrap g-l">
          {[
            ['平时', 'Quartz · 今天 5h12m · 专注 62% · 分心 18%\n当前：Code · quartz，已 23 分钟'],
            ['专注中', 'Quartz · 今天 5h12m · 专注 62%\n深度工作 #12 专注中 · 剩 23 分钟'],
            ['待裁决', 'Quartz · 今天 5h12m · 专注 62%\n2 条记录待裁决 · 点击右键处理'],
            ['已暂停', 'Quartz · 记录已暂停，15:30 自动恢复\n今天 5h12m'],
          ].map(([k, v]) => (
            <div key={k} className="col g-xs" style={{ width: 300 }}>
              <span className="t-caption c-3">
                {k} · {v.length} 字符
              </span>
              <div className="q-tooltip is-small t-caption" style={{ whiteSpace: 'pre-line' }}>
                {v}
              </div>
            </div>
          ))}
        </div>
      </DocSection>

      <DocSection
        title="右键菜单"
        desc="首屏 = 今天一行 + 自控“下一步”（只列当前状态真正可做的 1–2 项）。其余自控动作收进“自控 ▸”子菜单；“最近 1 小时”删去（打开 Quartz 即可看到），把位置让给下一步。"
      >
        <div className="row wrap g-l start">
          <NativeMenu title="专注中（固定时长）" items={[...base, { t: '深度工作 #12 · 专注中 · 剩 23 分钟', gray: true }, { t: '主动报告偏离…' }, { t: '放弃本次任务…' }, more('深度工作'), ...tail]} />
          <NativeMenu title="有待裁决" items={[...base, { t: '待裁决 2 条…' }, { t: '深度工作 #12 · 待开始', gray: true }, { t: '开始任务' }, more('深度工作'), ...tail]} />
          <NativeMenu title="预约中（两级）" items={[...base, { t: '晨跑 · 预约阶段 1/2 · 截止 21:15', gray: true }, { t: '发出即时信号' }, { t: '开始任务' }, more('晨跑'), ...tail]} />
        </div>
        <Table
          head={['规则', '说明']}
          rows={[
            ['分区顺序', '今天 → 自控 → 打开与快速操作 → 状态与退出。'],
            ['自控状态行', '灰色信息行，菜单打开时计算剩余时间；不会实时更新。'],
            ['多链', '只显示热键链；其他链与切换放在“自控 ▸ 链：…”子菜单。'],
            ['自控关闭', '整个自控分区及其分隔线隐藏。'],
            ['已暂停', '“暂停记录 ▸”变为“恢复记录”（直接项），首行改为“记录已暂停 · 15:30 自动恢复”。'],
          ].map(([a, b]) => [<span className="t-strong">{a}</span>, <span className="c-2">{b}</span>])}
        />
      </DocSection>

      <DocSection title="Windows 通知" desc="秒数改为“分 秒”，标题带链名，正文陈述事实，不说教。">
        <div className="row wrap g-xl start">
          <div className="col g-s">
            <span className="t-caption c-3">疑似偏离 · 监视器</span>
            <Toast title="深度工作：有一项记录待裁决" body="第 31 分钟起打开了 bilibili.com，已持续 2 分 15 秒。" buttons={['判失败', '查看并判允许…']} />
          </div>
          <div className="col g-s">
            <span className="t-caption c-3">疑似偏离 · 外部源</span>
            <Toast title="晨跑：有一项记录待裁决" body="“手机 · 跑步检测”报告：任务在第 12 分钟中断。" buttons={['判失败', '查看并判允许…']} attribution="外部源" />
          </div>
        </div>
        <Table
          head={['按钮 / 区域', '行为']}
          rows={[
            ['判失败', '直接提交，不打开界面；成功后再发一条静默通知“深度工作将从 #1 重新开始”。'],
            ['查看并判允许…', '打开界面并定位到裁决面板，预选“判允许”。'],
            ['点正文', '打开裁决面板，不预选结果。'],
            ['原文对照', '“任务已进行 600 秒。请裁决这项记录。” → 改为具体发生了什么，去掉命令式的“请裁决”。'],
          ].map(([a, b]) => [<span className="t-strong">{a}</span>, <span className="c-2">{b}</span>])}
        />
      </DocSection>
    </Doc>
  )
}
