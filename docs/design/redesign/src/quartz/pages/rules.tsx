import type { ReactNode } from 'react'
import {
  Add20Regular,
  ArrowSync20Regular,
  ArrowUndo16Regular,
  ChevronDown16Regular,
  ChevronRight16Regular,
  ClipboardPaste20Regular,
  Copy20Regular,
  Edit16Regular,
  Eye20Regular,
  LockClosed20Regular,
  MoreHorizontal20Regular,
  ReOrderDotsVertical20Regular,
  Search20Regular,
  ArrowLeft20Regular,
  Archive20Regular,
} from '@fluentui/react-icons'
import { useLayout } from '../ctx'
import { CATS, PALETTE, fmtDur, type CatKey } from '../data'
import { AppIcon, Btn, Card, CatChip, Chip, Field, InfoBar, Input, PageHead, Progress, Seg, Skel, Tabs, cx } from '../ui'
import { AppWindow, MasterDetailPage, Panel } from '../shell'

export type RulesState = 'sets' | 'edit' | 'preview' | 'import' | 'loadFailed' | 'detailFailed' | 'conflict' | 'cats' | 'catEdit' | 'uncat' | 'uncatComputing'
export const RULES_STATES = [
  { id: 'sets', zh: '规则集' },
  { id: 'edit', zh: '编辑 · 校验失败' },
  { id: 'preview', zh: '编辑 · 预览最近 7 天' },
  { id: 'import', zh: '粘贴导入 · 将替换' },
  { id: 'conflict', zh: '规则集已更新（冲突）' },
  { id: 'loadFailed', zh: '加载失败' },
  { id: 'detailFailed', zh: '详情加载失败' },
  { id: 'cats', zh: '分类' },
  { id: 'catEdit', zh: '分类 · 编辑面板' },
  { id: 'uncat', zh: '未分类' },
  { id: 'uncatComputing', zh: '未分类 · 计算中' },
]

/* ---------- Ruleset tree ---------- */
interface TNode {
  name: string
  key: string
  kind: string
  depth: number
  chips?: ReactNode
  diff?: string
  open?: boolean
  leaf?: boolean
  muted?: boolean
  selected?: boolean
}
const NODES: TNode[] = [
  { name: '内置分类', key: 'builtin.classification', kind: '分类 · v1 · 12 条', depth: 0, open: true, chips: <Chip>内置</Chip> },
  { name: 'Study sites', key: 'user.study-sites', kind: '分类 · v3', depth: 1, leaf: true, selected: true, diff: '+2 ~1 −1' },
  { name: 'Weekend mode', key: 'user.weekend-mode', kind: '分类 · v1', depth: 1, leaf: true, muted: true, chips: <Chip tone="muted">已停用</Chip> },
  { name: '内置提取', key: 'builtin.extraction', kind: '提取 · v1', depth: 0, chips: <Chip>内置</Chip> },
  { name: '内置隐私', key: 'builtin.privacy', kind: '隐私 · v1', depth: 0, chips: <Chip>内置</Chip> },
]
function RulesetTree() {
  return (
    <Card list title="规则集" actions={<Btn compact icon={<ClipboardPaste20Regular />}>粘贴导入</Btn>}>
      <div className="q-list">
        {NODES.map((n) => (
          <button key={n.key} className={cx('q-tree-node', n.selected && 'is-selected', n.muted && 'is-muted')} style={{ paddingLeft: 4 + n.depth * 20, minHeight: 48, alignItems: 'flex-start', paddingTop: 6, paddingBottom: 6 }}>
            <span className="q-tree-toggle">{n.leaf ? null : n.open ? <ChevronDown16Regular /> : <ChevronRight16Regular />}</span>
            <span className="col grow">
              <span className="row g-s">
                <span className="ellipsis" style={{ color: n.muted ? 'var(--text-secondary)' : undefined }}>
                  {n.name}
                </span>
                {n.chips}
              </span>
              <span className="t-caption c-2 row g-s wrap">
                <span className="t-mono ellipsis">{n.key}</span>
              </span>
              <span className="t-caption c-3 row g-s">
                <span>{n.kind}</span>
                {n.diff && <span className="num">{n.diff}</span>}
              </span>
            </span>
          </button>
        ))}
      </div>
    </Card>
  )
}

/* ---------- Readable conditions ---------- */
const Cond = ({ field, label, op, value }: { field: string; label: string; op: string; value: string }) => (
  <span className="row g-xs wrap" style={{ rowGap: 2 }}>
    <span title={field} style={{ borderBottom: '1px dotted var(--text-tertiary)' }}>
      {label}
    </span>
    <span className="c-2">{op}</span>
    <code className="t-mono t-caption" style={{ padding: '0 4px', borderRadius: 4, background: 'var(--fill-subtle-hover)' }}>
      {value}
    </code>
  </span>
)

interface Entry {
  name: string
  match: string
  conds: ReactNode
  target: CatKey
  status: ReactNode
  prio: number
  src: string
  muted?: boolean
}
const ENTRIES: Entry[] = [
  { name: 'Reference docs', match: '全部满足', conds: <Cond field="web.domain domain_suffix" label="网站域名" op="以…结尾" value="docs.example" />, target: 'study', status: <Chip tone="accent">新增</Chip>, prio: 60, src: 'user.study-sites' },
  { name: 'Notes workspace', match: '全部满足', conds: <Cond field="app.exe_name equals" label="应用程序" op="等于" value="obsidian.exe" />, target: 'study', status: <Chip>覆盖 · 内置 Notes apps</Chip>, prio: 55, src: 'user.study-sites' },
  {
    name: 'Study video portals',
    match: '任一满足',
    conds: (
      <span className="col g-xxs">
        <Cond field="web.domain domain_suffix" label="网站域名" op="以…结尾" value="coursera.org" />
        <Cond field="web.domain domain_suffix" label="网站域名" op="以…结尾" value="edx.org" />
      </span>
    ),
    target: 'study',
    status: <Chip tone="accent">新增</Chip>,
    prio: 50,
    src: 'user.study-sites',
  },
  { name: 'Video sites', match: '全部满足', conds: <Cond field="web.domain in" label="网站域名" op="属于" value="[bilibili.com, youtube.com]" />, target: 'ent', status: <Chip tone="muted">停用 · 由本规则集</Chip>, prio: 40, src: 'builtin.classification', muted: true },
]

function RulesetDetail() {
  const { effW } = useLayout()
  return (
    <>
      <Card>
        <div className="row start g-m wrap">
          <div className="col grow g-xxs" style={{ minWidth: 200 }}>
            <div className="row g-s wrap">
              <span className="t-subtitle">Study sites</span>
              <Chip tone="success">生效</Chip>
            </div>
            <span className="t-mono t-caption c-2">user.study-sites</span>
          </div>
          <div className="row g-s">
            <Btn icon={<Edit16Regular />}>编辑</Btn>
            <Btn icon={<MoreHorizontal20Regular />} title="更多：停用、删除" />
          </div>
        </div>
        <div className="row wrap" style={{ gap: '8px 32px' }}>
          {[
            ['来源', '用户'],
            ['类型', '分类'],
            ['版本', 'v3'],
            ['父规则集', 'builtin.classification'],
            ['相对父级', '+2 新增 · ~1 覆盖 · −1 停用'],
          ].map(([k, v]) => (
            <span key={k} className="col">
              <span className="t-caption c-2">{k}</span>
              <span className={k === '父规则集' ? 't-mono t-caption' : ''} style={k === '父规则集' ? { lineHeight: 'calc(20px * var(--ts))' } : undefined}>
                {v}
              </span>
            </span>
          ))}
        </div>
      </Card>
      <Card list title="条目" desc="按优先级从高到低；同一活动只取最高优先级的命中">
        <div className="q-list">
          {ENTRIES.map((e) => (
            <div key={e.name} className="q-row is-interactive" style={{ alignItems: 'flex-start', paddingTop: 10, paddingBottom: 10, flexWrap: effW < 640 ? 'wrap' : undefined, opacity: e.muted ? 0.7 : 1 }}>
              <span className="col g-xs grow" style={{ minWidth: 220 }}>
                <span className="row g-s wrap">
                  <span className="t-strong">{e.name}</span>
                  {e.status}
                </span>
                <span className="row start g-s t-body">
                  <span className="t-caption c-3 none" style={{ paddingTop: 2 }}>
                    {e.match}
                  </span>
                  {e.conds}
                </span>
              </span>
              <span className="col g-xs" style={{ alignItems: effW < 640 ? 'flex-start' : 'flex-end' }}>
                <span className="row g-s">
                  <span className="c-3 t-caption">→</span>
                  <CatChip cat={e.target} />
                </span>
                <span className="t-caption c-2 num nowrap">
                  优先级 {e.prio} · <span className="t-mono">{e.src}</span>
                </span>
              </span>
            </div>
          ))}
        </div>
      </Card>
    </>
  )
}

/* ---------- Editor view (in the detail pane) ---------- */
const TOML: [string, ('err' | '')?][] = [
  ['# quartz-rules/1'],
  ['[ruleset]'],
  ['key = "user.study-sites"'],
  ['name = "Study sites"'],
  ['kind = "classification"'],
  ['parent = "builtin.classification"'],
  [''],
  ['[[rule]]'],
  ['name = "Reference docs"'],
  ['category = "learning"'],
  ['priority = 60'],
  ['when = ['],
  ['  { field = "web.domain", op = "domain_suffix", value = "docs.example" },'],
  [']'],
  [''],
  ['  { field = "web.domian", op = "equals", value = "x" },', 'err'],
]
function highlight(line: string, err?: boolean) {
  if (line.startsWith('#')) return <span className="tk-com">{line}</span>
  const parts = line.split(/("[^"]*")/g)
  return parts.map((p, i) =>
    p.startsWith('"') ? (
      <span key={i} className={cx('tk-str', err && p === '"web.domian"' && 'tk-err')}>
        {p}
      </span>
    ) : (
      <span key={i}>{p.replace(/^(\s*)([a-z_]+)( =)/, '$1$2$3').split(/^(\s*[a-z_]+)(?= =)/).map((q, j) => (j === 1 ? <span key={j} className="tk-key">{q}</span> : q))}</span>
    ),
  )
}
function CodeEditor({ errorLine }: { errorLine?: boolean }) {
  return (
    <div className="q-code is-active" role="textbox" aria-multiline aria-label="规则文本">
      {TOML.filter((l) => errorLine || l[1] !== 'err').map(([l, e], i) => (
        <div key={i} className={cx('q-code__line', e === 'err' && 'is-error')}>
          <span className="q-code__gutter num">{e === 'err' ? 16 : i + 1}</span>
          <span className="q-code__text">{highlight(l, e === 'err')}</span>
        </div>
      ))}
    </div>
  )
}

function EditorView({ mode }: { mode: 'edit' | 'preview' | 'import' }) {
  const title = mode === 'import' ? '粘贴导入规则集' : '编辑 Study sites'
  return (
    <Card>
      <div className="row g-s wrap">
        <Btn kind="subtle" icon={<ArrowLeft20Regular />} title="返回详情" />
        <div className="col grow">
          <span className="t-subtitle">{title}</span>
          <span className="t-caption c-2">
            格式 <span className="t-mono">quartz-rules/1</span>（TOML）
          </span>
        </div>
      </div>
      {mode === 'import' && (
        <InfoBar sev="caution" title="将替换已有规则集">
          <span className="t-mono">user.study-sites</span>（当前 v3）将被替换为导入的 v4。
        </InfoBar>
      )}
      <CodeEditor errorLine={mode === 'edit'} />
      {mode === 'edit' && (
        <InfoBar sev="critical" title="校验失败 · 1 个错误" actions={<Btn compact icon={<Copy20Regular />}>复制全部</Btn>}>
          <span className="col g-xxs" style={{ marginTop: 4 }}>
            <span className="t-mono t-caption">E-RULE-FIELD · 第 16 行，第 13 列 · rule[0].when[0].field</span>
            <span>字段未知：web.domian。是否想写 web.domain？</span>
          </span>
        </InfoBar>
      )}
      {mode === 'preview' && <PreviewResult />}
      <div className="divider" />
      <div className="row g-s wrap end">
        <Btn>取消</Btn>
        <Btn icon={<Eye20Regular />} state={mode === 'edit' ? 'disabled' : ''}>
          {mode === 'import' ? '预览' : '预览最近 7 天'}
        </Btn>
        <Btn kind="primary" state={mode === 'edit' ? 'disabled' : ''}>
          {mode === 'import' ? '导入' : '保存'}
        </Btn>
      </div>
      {mode === 'edit' && <span className="t-caption c-2" style={{ textAlign: 'right' }}>修正错误后才能预览和保存。</span>}
    </Card>
  )
}

function PreviewResult() {
  return (
    <div className="q-well col g-m">
      <div className="row g-s">
        <span className="t-strong grow">预览 · 11月10日 – 11月16日</span>
        <span className="t-caption c-3">规则未保存，结果仅供参考</span>
      </div>
      <div className="row wrap" style={{ gap: '8px 32px' }}>
        {[
          ['活跃时长', '41 小时 12 分 → 41 小时 12 分'],
          ['文档变更', '23 个'],
          ['额外隐藏', '0 个'],
        ].map(([k, v]) => (
          <span key={k} className="col">
            <span className="t-caption c-2">{k}</span>
            <span className="num">{v}</span>
          </span>
        ))}
      </div>
      <div className="col g-xs">
        <span className="t-caption c-2">按分类</span>
        {[
          ['study', '1 小时 → 1 小时 30 分', '+30 分'],
          ['ent', '3 小时 10 分 → 2 小时 40 分', '−30 分'],
        ].map(([k, v, d]) => (
          <div key={k} className="row g-m">
            <CatChip cat={k as CatKey} />
            <span className="num grow">{v}</span>
            <span className="num c-2">{d}</span>
          </div>
        ))}
      </div>
      <div className="col g-xs">
        <span className="t-caption c-2">每条规则的命中</span>
        {[
          ['Reference docs', 41],
          ['Notes workspace', 12],
          ['Study video portals', 3],
        ].map(([n, c]) => (
          <div key={n} className="row g-m">
            <span className="grow">{n}</span>
            <span className="num c-2">{c} 段</span>
          </div>
        ))}
      </div>
    </div>
  )
}

/* ---------- Categories ---------- */
function CategoriesList() {
  const keys: CatKey[] = ['dev', 'study', 'comm', 'ent', 'sys', 'browse', 'research']
  const tend = { focus: '专注', neutral: '中性', distract: '分心' }
  return (
    <>
      <Card list title="分类" desc="拖动排序；顺序决定选择器与图例中的顺序">
        <div className="q-list">
          {keys.map((k, i) => {
            const c = CATS[k]
            return (
              <div key={k} className={cx('q-row is-interactive', i === 1 && 'is-hover', k === 'research' && 'is-selected')}>
                <span className="q-row__handle row">
                  <ReOrderDotsVertical20Regular />
                </span>
                <i className="q-swatch q-cat" data-pat={c.pat} style={{ ['--c' as string]: c.color }} />
                <span className="grow ellipsis">{c.zh}</span>
                <span className="t-caption c-2" style={{ width: 40 }}>
                  {tend[c.tendency]}
                </span>
                <span style={{ width: 40 }}>{c.builtin ? <Chip>内置</Chip> : <Chip tone="accent">用户</Chip>}</span>
                <span className="q-row__actions">
                  <span className="q-row__hover">
                    <Btn compact kind="subtle" icon={<Edit16Regular />} title="编辑" />
                  </span>
                  <Btn compact kind="subtle" icon={<MoreHorizontal20Regular />} title="更多：上移、下移、归档" />
                </span>
              </div>
            )
          })}
        </div>
      </Card>
      <Card list>
        <button className="q-row is-interactive" style={{ minHeight: 48, paddingLeft: 16 }}>
          <ChevronDown16Regular />
          <span className="col grow">
            <span>已归档 · 1</span>
            <span className="t-caption c-2">已归档分类保留历史记录与已有规则引用，但不会出现在新选择器中</span>
          </span>
        </button>
        <div className="q-list" style={{ padding: '0 4px 4px' }}>
          <div className="q-row">
            <span style={{ width: 16 }} />
            <i className="q-swatch q-cat" data-pat={3} style={{ ['--c' as string]: CATS.legacy.color, opacity: 0.6 }} />
            <span className="grow c-2">Legacy Archive</span>
            <Btn compact icon={<ArrowUndo16Regular />}>
              恢复
            </Btn>
          </div>
        </div>
      </Card>
    </>
  )
}

function CategoryPanel() {
  const used = [8, 1, 3, 13, 10, 2, 9]
  return (
    <Panel
      title="编辑分类"
      subtitle="Research · 用户分类"
      footer={
        <>
          <Btn icon={<Archive20Regular />}>归档</Btn>
          <span className="spacer" />
          <Btn>取消</Btn>
          <Btn kind="primary">保存</Btn>
        </>
      }
    >
      <div className="q-form">
        <Field label="名称" required>
          <Input value="Research" active caret />
        </Field>
        <Field label="颜色" help="带点的颜色已被其他分类使用，仍可选择">
          <div className="row wrap g-xs" role="radiogroup">
            {PALETTE.map((c, i) => (
              <button key={c} role="radio" aria-checked={i === 13} aria-label={`色板 ${i + 1}`} className="col center" style={{ width: 32, height: 32, borderRadius: 4, alignItems: 'center', boxShadow: i === 13 ? '0 0 0 2px var(--accent-fill)' : undefined, border: '2px solid var(--bg-flyout)', background: c }}>
                {used.includes(i + 1) && <i style={{ width: 6, height: 6, borderRadius: 3, background: 'var(--bg-flyout)' }} />}
              </button>
            ))}
            <button role="radio" aria-label="中性" className="col center" style={{ width: 32, height: 32, borderRadius: 4, alignItems: 'center', border: '2px solid var(--bg-flyout)', background: 'var(--cat-neutral)' }} />
          </div>
        </Field>
        <Field label="统计倾向" help="只影响“专注占比 / 分心占比”的计算，不代表好坏">
          <Seg value={0} items={['专注', '中性', '分心']} />
        </Field>
      </div>
    </Panel>
  )
}

/* ---------- Uncategorized ---------- */
function UncatList({ computing }: { computing?: boolean }) {
  const rows = [
    { name: 'Notion', exe: 'notion.exe', min: 80, short: 'N', bg: '#37352F' },
    { name: 'Figma', exe: 'figma.exe', min: 55, short: 'F', bg: '#A259FF' },
    { name: 'PotPlayer', exe: 'PotPlayerMini64.exe', min: 40, short: '▶', bg: '#C9A100' },
    { name: '7-Zip', exe: '7zFM.exe', min: 6, short: '7z', bg: '#5C5C5C' },
  ]
  return (
    <>
      <div className="row g-s wrap q-compact">
        <span className="c-2 grow nowrap">11月10日 – 11月16日 · 最近 7 天</span>
        <Seg compact value={0} items={['按应用', '按文档']} />
        <Input compact icon={<Search20Regular />} placeholder="搜索名称或 exe" width={220} />
      </div>
      {computing && (
        <div className="col g-xs" role="status">
          <div className="row between t-caption c-2">
            <span>正在计算 120/365 天 · 已显示部分结果</span>
            <span className="num">33%</span>
          </div>
          <Progress value={33} />
        </div>
      )}
      <Card list>
        <div className="q-list">
          {rows.map((r) => (
            <div key={r.exe} className="q-row is-interactive">
              <AppIcon app={r} />
              <span className="col grow">
                <span className="ellipsis">{r.name}</span>
                <span className="t-caption c-2 t-mono ellipsis">{r.exe}</span>
              </span>
              <span className="num c-2">{fmtDur(r.min)}</span>
              <Btn compact>创建规则…</Btn>
            </div>
          ))}
          <div className="q-row" style={{ color: 'var(--text-secondary)' }}>
            <span style={{ width: 20 }} className="row center">
              <LockClosed20Regular />
            </span>
            <span className="col grow">
              <span>已隐藏应用 · 3 个</span>
              <span className="t-caption">受隐私规则保护，不显示名称，也不能据此创建规则</span>
            </span>
            <span className="num">12 分</span>
          </div>
        </div>
      </Card>
    </>
  )
}

export function RulesScreen({ state }: { state: RulesState }) {
  const tab = ['cats', 'catEdit'].includes(state) ? 1 : ['uncat', 'uncatComputing'].includes(state) ? 2 : 0
  const actions =
    tab === 0 ? (
      <>
        <Btn kind="subtle" icon={<ArrowSync20Regular />} title="重新加载规则" />
        <Btn kind="primary" icon={<Add20Regular />}>
          新建规则集
        </Btn>
      </>
    ) : tab === 1 ? (
      <Btn kind="primary" icon={<Add20Regular />}>
        新建分类
      </Btn>
    ) : undefined
  const head = <PageHead title="分类与规则" actions={actions} tabs={<Tabs items={['规则集', '分类', '未分类']} value={tab} />} />
  const banners =
    state === 'conflict' ? (
      <InfoBar page sev="caution" title="规则集已更新" actions={<Btn compact>重新加载</Btn>}>
        Study sites 在别处被修改（现为 v4）。重新加载后再编辑，你的未保存文本会保留在剪贴板。
      </InfoBar>
    ) : state === 'loadFailed' ? (
      <InfoBar page sev="critical" title="无法加载规则集" actions={<Btn compact>重试</Btn>}>
        请在核心可用时重试。 <span className="t-mono t-caption c-2">core_unavailable</span>
      </InfoBar>
    ) : undefined

  let page: ReactNode
  if (tab === 1)
    page = (
      <div className="q-page">
        {head}
        <div className="col" style={{ gap: 'var(--card-gap)' }}>
          <CategoriesList />
        </div>
      </div>
    )
  else if (tab === 2)
    page = (
      <div className="q-page">
        {head}
        <div className="col" style={{ gap: 'var(--card-gap)' }}>
          <UncatList computing={state === 'uncatComputing'} />
        </div>
      </div>
    )
  else if (state === 'loadFailed')
    page = (
      <MasterDetailPage
        head={head}
        banners={banners}
        master={
          <Card>
            {[0, 1, 2, 3].map((i) => (
              <Skel key={i} h={36} />
            ))}
          </Card>
        }
        detail={<Card><Skel w={180} h={28} /><Skel h={14} w="60%" /><Skel h={120} /></Card>}
      />
    )
  else {
    const editing = state === 'edit' || state === 'preview' || state === 'import'
    page = (
      <MasterDetailPage
        head={head}
        banners={banners}
        masterW={editing ? 280 : 340}
        compactShow={editing ? 'detail' : 'master'}
        master={<RulesetTree />}
        detail={
          state === 'detailFailed' ? (
            <InfoBar sev="critical" title="无法加载 Study sites 的详情" actions={<Btn compact>重试</Btn>}>
              列表仍可使用。 <span className="t-mono t-caption c-2">ruleset_read_failed</span>
            </InfoBar>
          ) : editing ? (
            <EditorView mode={state as 'edit' | 'preview' | 'import'} />
          ) : (
            <RulesetDetail />
          )
        }
      />
    )
  }
  return (
    <AppWindow nav="rules" panel={state === 'catEdit' ? <CategoryPanel /> : undefined}>
      {page}
    </AppWindow>
  )
}
