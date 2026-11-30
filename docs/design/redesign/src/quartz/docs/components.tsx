import type { ReactNode } from 'react'
import {
  Add20Regular,
  CalendarLtr20Regular,
  CalendarToday20Filled,
  CalendarWorkWeek20Regular,
  ChevronDown16Regular,
  Copy20Regular,
  Edit16Regular,
  MoreHorizontal20Regular,
  Navigation20Regular,
  ReOrderDotsVertical20Regular,
  Search20Regular,
  Settings20Regular,
  TargetArrow20Regular,
  Keyboard20Regular,
  ChevronRight16Regular,
  ChevronDown16Filled,
  Bed20Regular,
} from '@fluentui/react-icons'
import { Doc, DocSection, Board, Spec } from './common'
import {
  AppIcon,
  Btn,
  Calendar,
  Card,
  CatChip,
  Check,
  Chip,
  Empty,
  Field,
  InfoBar,
  Input,
  Kbd,
  Menu,
  PageHead,
  Progress,
  Radio,
  Ring,
  SectionHead,
  Seg,
  Select,
  Setting,
  Skel,
  Stat,
  Tabs,
  TextArea,
  Toggle,
  CatDot,
  type Forced,
} from '../ui'
import { CategoryBar, Legend, LineChart, MiniBars, RankBar, SegTooltip, StackedBars, Timeline } from '../charts'
import { APPS, SEGMENTS, TODAY, WEEK, fmtDur, hourly, type CatKey } from '../data'

const STATES: [Forced, string][] = [
  ['', '默认'],
  ['hover', '悬停'],
  ['pressed', '按下'],
  ['focus', '聚焦'],
  ['disabled', '禁用'],
]

const Grid = ({ cols, rows }: { cols: string[]; rows: [string, (s: Forced, i: number) => ReactNode][] }) => (
  <div className="col g-s" style={{ overflowX: 'hidden' }}>
    <div className="row g-m t-caption c-3">
      <span style={{ width: 120, flex: 'none' }} />
      {cols.map((c) => (
        <span key={c} className="grow">
          {c}
        </span>
      ))}
    </div>
    {rows.map(([label, f]) => (
      <div key={label} className="row g-m" style={{ minHeight: 40 }}>
        <span className="t-caption c-2" style={{ width: 120, flex: 'none' }}>
          {label}
        </span>
        {STATES.slice(0, cols.length).map(([s], i) => (
          <span key={i} className="grow row">
            {f(s, i)}
          </span>
        ))}
      </div>
    ))}
  </div>
)

export function ComponentsDoc() {
  return (
    <Doc>
      <div className="col g-xs">
        <h1 className="t-title" style={{ margin: 0 }}>
          组件库
        </h1>
        <span className="c-2">20 个首批组件。所有状态用静态类名（is-hover / is-pressed / is-focus / is-disabled）画出，便于逐一对照实现。用顶部开关查看深色、高对比度与文字缩放。</span>
      </div>

      <DocSection title="1 · 页面头部 & 20 · 导航">
        <Board>
          <PageHead
            title="分类与规则"
            meta={<span>副信息 · 11月10日 – 11月16日</span>}
            actions={
              <>
                <Btn>次要</Btn>
                <Btn kind="primary" icon={<Add20Regular />}>
                  新建规则集
                </Btn>
              </>
            }
            tabs={<Tabs items={['规则集', '分类', '未分类']} value={0} counts={[undefined, undefined, 4]} />}
          />
          <div className="row g-xxl wrap start">
            <div className="col g-xxs" style={{ width: 240 }}>
              <span className="t-caption c-3">侧边栏 240 · 项高 36</span>
              <button className="q-nav-item">
                <Navigation20Regular />
              </button>
              <button className="q-nav-item is-selected">
                <CalendarToday20Filled />
                今天（选中，Filled 图标）
              </button>
              <button className="q-nav-item is-hover">
                <CalendarWorkWeek20Regular />
                本周（悬停）
              </button>
              <button className="q-nav-item">
                <TargetArrow20Regular />
                自控
                <span className="q-nav-badge num">2</span>
              </button>
              <button className="q-nav-item is-focus">
                <Settings20Regular />
                设置（聚焦）
              </button>
            </div>
            <div className="col g-xxs q-sidebar is-collapsed" style={{ padding: 0 }}>
              <span className="t-caption c-3">48</span>
              <button className="q-nav-item">
                <Navigation20Regular />
              </button>
              <button className="q-nav-item is-selected">
                <CalendarToday20Filled />
              </button>
              <button className="q-nav-item">
                <TargetArrow20Regular />
                <span className="q-nav-badge num">2</span>
              </button>
            </div>
          </div>
        </Board>
      </DocSection>

      <DocSection title="2 · 区块标题 & 3 · 卡片">
        <Board>
          <SectionHead title="时间轴" meta="08:45 – 17:15" desc="可选说明 caption" actions={<span className="q-compact row g-s"><Seg compact value={0} items={['平移', '选择']} /><Btn compact kind="link">文字按钮</Btn></span>} />
          <div className="row g-m wrap stretch">
            <Card title="普通卡片" desc="静止无阴影" style={{ flex: '1 1 200px' }}>
              <span className="c-2">fill.card + 1 px stroke.card</span>
            </Card>
            <Card title="可点击 · 悬停" clickable state="hover" style={{ flex: '1 1 200px' }}>
              <span className="c-2">悬停时 shadow.8</span>
            </Card>
            <Card title="选中" selected style={{ flex: '1 1 200px' }}>
              <span className="c-2">2 px 强调色描边（1 px 边框 + 1 px 内阴影）</span>
            </Card>
          </div>
        </Board>
      </DocSection>

      <DocSection title="4 · 按钮" desc="危险按钮只出现在确认对话框中；判失败、熄灭不用危险样式。">
        <Board>
          <Grid
            cols={STATES.map((s) => s[1])}
            rows={[
              ['主按钮', (s) => <Btn kind="primary" state={s}>开始任务</Btn>],
              ['普通', (s) => <Btn state={s}>预约</Btn>],
              ['无边框 subtle', (s) => <Btn kind="subtle" state={s} icon={<Copy20Regular />}>复制</Btn>],
              ['仅图标', (s) => <Btn kind="subtle" state={s} icon={<MoreHorizontal20Regular />} title="更多" />],
              ['危险确认', (s) => <Btn kind="danger" state={s}>删除 5 天记录</Btn>],
              ['紧凑 24', (s) => <span className="q-compact row g-xs"><Btn compact state={s}>休息</Btn><Btn compact kind="primary" state={s}>创建</Btn></span>],
            ]}
          />
          <Spec label="带进度（加载）">
            <Btn kind="primary" loading>
              正在启动核心…
            </Btn>
            <Btn loading>正在保存…</Btn>
            <Btn compact loading>
              预览中
            </Btn>
          </Spec>
        </Board>
      </DocSection>

      <DocSection title="5 · 分段控件 & 子页标签">
        <Board>
          <div className="row wrap g-xxl">
            <Spec label="2 项 · 标准">
              <Seg value={0} items={['固定时长', '开放式']} />
            </Spec>
            <Spec label="3 项 · 悬停第 2 项">
              <Seg value={0} items={['应用', '网站', '文档']} hoverIdx={1} />
            </Spec>
            <Spec label="4 项 · 紧凑">
              <Seg compact value={2} items={['日', '周', '月', '年']} />
            </Spec>
            <Spec label="聚焦 / 禁用">
              <Seg value={0} items={['专注', '中性', '分心']} state="focus" />
              <Seg value={1} items={['满足', '未满足']} state="disabled" />
            </Spec>
          </div>
        </Board>
      </DocSection>

      <DocSection title="6 · 输入 & 7 · 表单字段">
        <Board>
          <Grid
            cols={['默认', '悬停', '输入中', '错误', '禁用']}
            rows={[
              ['单行文本', (_, i) => <Input width={150} value={i === 0 ? '' : '深度工作'} placeholder="名称" state={i === 1 ? 'hover' : ''} active={i === 2} caret={i === 2} invalid={i === 3} disabled={i === 4} />],
              ['数字', (_, i) => <Input width={110} value="45" mono suffix={<span className="t-caption c-3">分钟</span>} active={i === 2} invalid={i === 3} disabled={i === 4} state={i === 1 ? 'hover' : ''} />],
              ['时间 HH:MM', (_, i) => <Input width={80} value={i === 3 ? '25:10' : '15:12'} mono active={i === 2} invalid={i === 3} disabled={i === 4} state={i === 1 ? 'hover' : ''} />],
              ['紧凑', (_, i) => <Input compact width={150} icon={<Search20Regular />} placeholder="搜索" active={i === 2} invalid={i === 3} disabled={i === 4} state={i === 1 ? 'hover' : ''} />],
            ]}
          />
          <div className="row wrap g-xxl start">
            <Spec label="日期按钮（打开日历）">
              <Btn icon={<CalendarLtr20Regular />} after={<ChevronDown16Regular />}>
                11月16日 周一
              </Btn>
            </Spec>
            <Spec label="下拉选择 · 默认 / 悬停 / 禁用">
              <Select value="跟随系统" />
              <Select value="24 小时" state="hover" />
              <Select value="周一" state="disabled" />
            </Spec>
          </div>
          <div className="row wrap g-xxl start">
            <Spec label="开关 · 关 / 开 / 悬停 / 按下 / 禁用 / 保存中">
              <Toggle />
              <Toggle on />
              <Toggle on state="hover" />
              <Toggle state="pressed" />
              <Toggle on state="disabled" />
              <Toggle on busy />
            </Spec>
          </div>
          <div className="row wrap g-xxl start">
            <Spec label="复选框">
              <Check>未选</Check>
              <Check on>已选</Check>
              <Check state="hover">悬停</Check>
              <Check on state="disabled">禁用</Check>
            </Spec>
            <Spec label="单选组">
              <Radio>手动</Radio>
              <Radio on>自动建议</Radio>
              <Radio state="disabled">禁用</Radio>
            </Spec>
          </div>
          <div className="row wrap g-xxl start">
            <Spec label="热键录入 · 显示 / 录入中">
              <Kbd keys="Ctrl+Alt+Shift+S" />
              <div className="q-input is-active" style={{ width: 220 }}>
                <Keyboard20Regular />
                <span className="c-2">请按热键，Esc 取消</span>
              </div>
            </Spec>
          </div>
          <div className="row wrap g-xl start">
            <div style={{ flex: '1 1 280px' }}>
              <Field label="备注" help="多行文本带字数计数">
                <TextArea value="讨论了时间轴缩放方案" counter="10 / 4096" rows={2} />
              </Field>
            </div>
            <div style={{ flex: '1 1 280px' }} className="col g-l">
              <Field label="名称" required help="帮助文字 caption / secondary">
                <Input value="Study sites" />
              </Field>
              <Field label="时间范围" error="结束时间必须晚于开始时间。">
                <Input value="15:05" mono invalid width={100} />
              </Field>
            </div>
          </div>
          <Spec label="等宽代码编辑区 · 行号 + 错误行标记（13/20 Cascadia Mono）">
            <div className="q-code" style={{ width: '100%', maxWidth: 560 }}>
              {[
                ['14', 'when = ['],
                ['15', '  { field = "web.domain", op = "domain_suffix", value = "docs.example" },'],
                ['16', '  { field = "web.domian", op = "equals", value = "x" },', 1],
                ['17', ']'],
              ].map(([n, l, e]) => (
                <div key={n as string} className={`q-code__line ${e ? 'is-error' : ''}`}>
                  <span className="q-code__gutter">{n}</span>
                  <span className="q-code__text">{l}</span>
                </div>
              ))}
            </div>
          </Spec>
        </Board>
      </DocSection>

      <DocSection title="8 · 设置行">
        <div className="q-settings-group">
          <Setting icon={<Settings20Regular />} title="开机自启" desc="登录后在后台开始记录" control={<Toggle on />} />
          <Setting icon={<Settings20Regular />} title="界面常驻" desc="可展开的子设置" control={<Toggle />} expander expanded />
          <div className="q-setting-sub">
            <Setting title="关闭常驻后的界面预热" control={<Toggle on />} />
          </div>
          <Setting icon={<Settings20Regular />} title="单项保存失败" error="无法保存：注册表写入被拒绝。请重试。" control={<Toggle />} />
        </div>
      </DocSection>

      <DocSection title="9 · 列表行（一种组件，三种变体）" desc="文字一律从卡片边缘 16 px 起；名称列省略号，数值列按内容宽度。">
        <Board>
          <div className="row wrap g-l start">
            <div className="col g-s" style={{ flex: '1 1 340px' }}>
              <span className="t-caption c-3">排行行 · 紧凑 32 · 默认 / 悬停 / 按下 / 聚焦</span>
              <Card list>
                <div className="q-list q-compact">
                  {APPS.slice(0, 4).map((a, i) => (
                    <button key={a.key} className={`q-row is-interactive ${['', 'is-hover', 'is-pressed', 'is-focus'][i]}`}>
                      <AppIcon app={a} />
                      <span className="grow ellipsis">{a.name}</span>
                      <RankBar split={a.split} max={245} />
                      <span className="num c-2">{fmtDur(a.min)}</span>
                    </button>
                  ))}
                </div>
              </Card>
            </div>
            <div className="col g-s" style={{ flex: '1 1 340px' }}>
              <span className="t-caption c-3">对象行 · 标准 40 · 悬停才出现行内操作 / 选中</span>
              <Card list>
                <div className="q-list">
                  {(['dev', 'study', 'research'] as CatKey[]).map((k, i) => (
                    <div key={k} className={`q-row is-interactive ${i === 1 ? 'is-hover' : ''} ${i === 2 ? 'is-selected' : ''}`}>
                      <span className="q-row__handle row">
                        <ReOrderDotsVertical20Regular />
                      </span>
                      <CatDot cat={k} size={16} />
                      <span className="col grow">
                        <span>{['开发', '学习', 'Research'][i]}</span>
                      </span>
                      <Chip tone={i === 2 ? 'accent' : 'neutral'}>{i === 2 ? '用户' : '内置'}</Chip>
                      <span className="q-row__actions">
                        <span className="q-row__hover">
                          <Btn compact kind="subtle" icon={<Edit16Regular />} title="编辑" />
                        </span>
                        <Btn compact kind="subtle" icon={<MoreHorizontal20Regular />} title="更多" />
                      </span>
                    </div>
                  ))}
                </div>
              </Card>
            </div>
            <div className="col g-s" style={{ flex: '1 1 340px' }}>
              <span className="t-caption c-3">队列行 · 名称 / 时长 / 主操作</span>
              <Card list>
                <div className="q-list q-compact">
                  <div className="q-row">
                    <AppIcon app={{ short: 'N', bg: '#37352F' }} />
                    <span className="col grow">
                      <span>Notion</span>
                      <span className="t-caption c-2 t-mono">notion.exe</span>
                    </span>
                    <span className="num c-2">1 小时 20 分</span>
                    <Btn compact>创建规则…</Btn>
                  </div>
                  <div className="q-row is-disabled">
                    <span style={{ width: 20 }} />
                    <span className="grow">已隐藏应用 · 不可操作</span>
                    <span className="num">12 分</span>
                  </div>
                </div>
              </Card>
            </div>
          </div>
        </Board>
      </DocSection>

      <DocSection title="10 · 树节点 & 11 · 状态标签">
        <Board>
          <div className="row wrap g-xxl start">
            <div className="col" style={{ width: 340 }}>
              {[
                [0, '内置分类', true, ''],
                [1, 'Study sites', false, 'is-selected'],
                [1, 'Weekend mode', false, 'is-hover'],
                [0, '内置隐私', false, 'is-focus'],
              ].map(([d, n, open, cls]) => (
                <button key={n as string} className={`q-tree-node ${cls}`} style={{ paddingLeft: 4 + (d as number) * 20 }}>
                  <span className="q-tree-toggle">{d === 0 ? open ? <ChevronDown16Filled /> : <ChevronRight16Regular /> : null}</span>
                  <span className="grow ellipsis">{n}</span>
                  {n === 'Weekend mode' ? <Chip tone="muted">已停用</Chip> : d === 0 ? <Chip>内置</Chip> : <span className="t-caption c-3 num">+2 ~1 −1</span>}
                  <span className="t-caption c-3 num">{d === 0 ? 12 : 3}</span>
                </button>
              ))}
            </div>
            <div className="col g-m">
              <div className="row wrap g-s">
                <Chip>中性 · 内置</Chip>
                <Chip tone="accent">强调 · 新增</Chip>
                <Chip tone="solid">专注中</Chip>
                <Chip tone="success">成功 · 生效</Chip>
                <Chip tone="caution">警告 · 待裁决</Chip>
                <Chip tone="critical">错误 · 注册失败（仅系统）</Chip>
                <Chip tone="muted">已停用</Chip>
                <Chip tone="outline">已被覆盖</Chip>
              </div>
              <div className="row wrap g-s">
                <CatChip cat="dev" />
                <CatChip cat="comm" />
                <CatChip cat="ent" />
                <CatChip cat="none" />
              </div>
            </div>
          </div>
        </Board>
      </DocSection>

      <DocSection title="12 · 提示条 InfoBar" desc="全站唯一的状态提示组件。行内：圆角 4；页面级：圆角 8、宽度等于内容宽度。">
        <Board>
          <InfoBar sev="info" title="待裁决：2 条" actions={<Btn compact kind="primary">打开裁决…</Btn>}>最近一条 21:02 · 监视器</InfoBar>
          <InfoBar sev="neutral" title="记录已暂停" actions={<Btn compact>恢复</Btn>} closable>将于 15:30 自动恢复。</InfoBar>
          <InfoBar sev="success" title="已导入" closable>Study sites v4 已生效。</InfoBar>
          <InfoBar sev="caution" title="规则集已更新" actions={<Btn compact>重新加载</Btn>}>Study sites 在别处被修改。</InfoBar>
          <InfoBar sev="critical" page title="无法加载这一天的数据" actions={<Btn compact>重试</Btn>}>核心返回了无法识别的结果。 <span className="t-mono t-caption">invalid_response</span></InfoBar>
        </Board>
      </DocSection>

      <DocSection title="13 · 空状态 & 14 · 加载骨架 & 15 · 统计数字块">
        <Board>
          <div className="row wrap g-xl start">
            <div style={{ flex: '1 1 300px' }}>
              <Card>
                <Empty compact icon={<Bed20Regular />} title="今天还没有活动记录" desc="Quartz 正在记录。" actions={<Btn kind="primary">主操作（可选）</Btn>} />
              </Card>
            </div>
            <div style={{ flex: '1 1 300px' }} className="q-card">
              <span className="t-caption c-3">静态灰块，不闪烁，保持最终几何</span>
              <Skel w={120} h={14} />
              <Skel w={160} h={32} />
              <div className="row g-m">
                <Skel w={20} h={20} />
                <Skel h={12} grow />
                <Skel w={48} h={12} />
              </div>
              <div className="row g-m">
                <Skel w={20} h={20} />
                <Skel h={12} grow />
                <Skel w={48} h={12} />
              </div>
            </div>
            <div style={{ flex: '1 1 300px' }} className="col g-m">
              <Stat label="活跃时长" parts={[[7, '小时'], [27, '分']]} />
              <Stat label="未分类" parts={[[15, '分']]} clickable />
              <Stat label="未分类（悬停）" parts={[[15, '分']]} clickable state="hover" />
            </div>
          </div>
        </Board>
      </DocSection>

      <DocSection title="16 · 图表" desc="绘图区直接放在内容层上；相邻色块留 1 px 间隙；专注 / 分心折线用中性墨色 + 线型区分，不用评价色。">
        <Board>
          <div className="col g-s">
            <span className="t-caption c-3">横向 100% 分类占比条 + 图例</span>
            <CategoryBar data={TODAY.cats} />
            <Legend data={TODAY.cats} />
          </div>
          <div className="row wrap g-xl start">
            <div style={{ flex: '1 1 380px' }} className="col g-s">
              <span className="t-caption c-3">堆叠柱 · 按小时</span>
              <StackedBars ariaLabel="按小时" height={100} max={60} ticks={[{ v: 0, label: '0' }, { v: 60, label: '60' }]} bars={hourly().slice(6, 20).map((segs) => ({ segs }))} xlabels={Array.from({ length: 14 }, (_, i) => ((i + 6) % 3 === 0 ? String(i + 6) : ''))} />
            </div>
            <div style={{ flex: '1 1 380px' }} className="col g-s">
              <span className="t-caption c-3">折线 · 专注（实线圆点）/ 分心（虚线方点），无数据断开</span>
              <LineChart height={100} series={[{ name: '专注', values: WEEK.map((d) => d.focus), marker: 'circle' }, { name: '分心', values: WEEK.map((d) => d.distract), marker: 'square', dashed: true }]} xlabels={WEEK.map((d) => d.zh)} />
            </div>
          </div>
          <div className="row wrap g-xl start">
            <div style={{ width: 300 }} className="col g-s">
              <span className="t-caption c-3">7 天小柱图（详情面板）</span>
              <MiniBars cat="dev" values={[210, 260, 0, 300, 120, 50, 245]} labels={'二 三 四 五 六 日 一'.split(' ')} todayIdx={6} />
            </div>
            <div style={{ width: 300 }} className="col g-s">
              <span className="t-caption c-3">进度条 3 px</span>
              <Progress value={67} />
              <span className="t-caption c-2">正在计算 4/6 天</span>
              <span className="row g-s t-caption c-2">
                <Ring /> 进度环（静态弧）
              </span>
            </div>
          </div>
        </Board>
      </DocSection>

      <DocSection title="17 · 时间轴" desc="分类主轨 28 px + 应用泳道 16 px；活跃实心、空闲斜纹、锁屏浅灰、缺口中性灰带文字、窄片段固定 3 px 标记、时钟异常顶部 2 px 警告色；选择模式有两个可拖动端点。">
        <Board>
          <Timeline hoverIdx={1} selection={[14 * 60, 14 * 60 + 50]} />
          <div className="row g-l wrap start">
            <SegTooltip seg={SEGMENTS[1]} />
          </div>
        </Board>
      </DocSection>

      <DocSection title="18 · 浮层 & 19 · 对话框">
        <Board>
          <div className="row wrap g-xl start">
            <Menu
              width={240}
              items={[
                { header: '将这一段归类为' },
                { label: '开发', icon: <CatDot cat="dev" size={10} />, check: true },
                { label: '学习', icon: <CatDot cat="study" size={10} />, check: false, hover: true },
                { label: '沟通', icon: <CatDot cat="comm" size={10} />, check: false },
                { sep: true },
                { label: '其他…', check: false },
                { label: '不可用项', check: false, disabled: true, hint: '原因' },
              ]}
            />
            <div className="q-tooltip is-small t-caption">tooltip · 12/16 · 圆角 4 · shadow.16</div>
            <Calendar />
            <div className="q-dialog" style={{ maxWidth: 400 }}>
              <div className="q-dialog__body">
                <span className="t-subtitle">确认熄灭国策</span>
                <span className="c-2">以下国策将移回国策库，累计满足天数保留。</span>
              </div>
              <div className="q-dialog__foot">
                <Btn>取消</Btn>
                <Btn kind="primary">熄灭 2 个国策</Btn>
              </div>
            </div>
          </div>
        </Board>
      </DocSection>
    </Doc>
  )
}
