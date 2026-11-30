import { Doc, DocSection, Table } from './common'
import { CATS, type CatKey } from '../data'

const COLORS: [string, string, string, string][] = [
  ['text.primary', '#000000E4', '#FFFFFF', '正文、标题'],
  ['text.secondary', '#0000009E', '#FFFFFFC5', '说明'],
  ['text.tertiary', '#00000072', '#FFFFFF87', '占位、坐标轴'],
  ['text.disabled', '#0000005C', '#FFFFFF5D', '禁用'],
  ['text.on_accent', '#FFFFFF', '#000000', '强调色按钮上的文字'],
  ['fill.control', '#FFFFFFB3', '#FFFFFF0F', '按钮、输入框'],
  ['fill.control_hover', '#F9F9F980', '#FFFFFF15', '控件悬停'],
  ['fill.control_pressed', '#F9F9F94D', '#FFFFFF08', '控件按下'],
  ['fill.subtle_hover', '#00000009', '#FFFFFF0F', '列表行、无边框按钮悬停'],
  ['fill.layer', '#FFFFFF80', '#3A3A3A4C', 'Mica 之上的内容层'],
  ['fill.card', '#FFFFFFB3', '#FFFFFF0D', '卡片'],
  ['fill.card_secondary', '#F6F6F680', '#FFFFFF08', '卡片内次级区、分段控件槽、InfoBar（信息）'],
  ['fill.smoke', '#0000004D', '#0000004D', '对话框遮罩'],
  ['bg.base', '#F3F3F3', '#202020', '窗口底色 / Mica 模拟'],
  ['bg.flyout', '#FFFFFF', '#2C2C2C', '菜单、下拉、tooltip、浮层面板、对话框'],
  ['stroke.control', '#0000000F', '#FFFFFF12', '控件边框；骨架块填充'],
  ['stroke.control_strong', '#00000029', '#FFFFFF18', '输入框底边、空闲斜纹、进度轨道'],
  ['stroke.card', '#0000000F', '#00000019', '卡片边框'],
  ['stroke.divider', '#0000000F', '#FFFFFF15', '分隔线、图表网格线'],
  ['stroke.surface', '#75757566', '#75757566', '弹出层边框'],
  ['status.success / _bg', '#0F7B0F / #DFF6DD', '#6CCB5F / #393D1B', '成功'],
  ['status.caution / _bg', '#9D5D00 / #FFF4CE', '#FCE100 / #433519', '警告、待裁决'],
  ['status.critical / _bg', '#C42B1C / #FDE7E9', '#FF99A4 / #442726', '仅数据错误与系统故障'],
  ['status.neutral', '#00000072', '#FFFFFF8B', '中性状态、未分类'],
  ['accent.fill', '#005FB8', '#60CDFF', '主按钮、选中指示条、进度'],
  ['accent.text', '#003E92', '#99EBFF', '链接、可点击统计'],
]
const ADDED: [string, string, string, string][] = [
  ['accent.fill_pressed', '#005FB8CC', '#60CDFFCC', '主按钮按下（WinUI AccentFillColorTertiary 的近似）。原表只有 hover。'],
  ['accent.fill_disabled', '#00000037', '#FFFFFF28', '主按钮禁用（WinUI AccentFillColorDisabled）。原表缺失，否则禁用主按钮无从着色。'],
  ['accent.fill_subtle', '#005FB81A', '#60CDFF1F', '“强调”chip、时间轴选中范围底色。只用于选中/状态，不用于数据。'],
]

const sw = (v: string) => (
  <span className="row g-s">
    <i style={{ width: 20, height: 20, borderRadius: 4, background: v, border: '1px solid var(--stroke-control)', flex: 'none' }} />
  </span>
)
const cssVar = (tok: string) => `--${tok.split(' ')[0].replace('.', '-').replace(/_/g, '-')}`

export function TokensDoc() {
  const cats: CatKey[] = ['dev', 'study', 'comm', 'ent', 'sys', 'browse', 'research', 'none']
  return (
    <Doc>
      <div className="col g-xs">
        <h1 className="t-title" style={{ margin: 0 }}>
          设计令牌
        </h1>
        <span className="c-2">全部令牌在 src/quartz/tokens.css 中以 CSS 变量定义（text.primary → --text-primary）。切换顶部主题可查看当前主题下的色块。</span>
      </div>

      <DocSection title="颜色" desc="沿用原令牌值，未修改。色块显示当前主题的实际值。">
        <Table
          head={['令牌 / CSS 变量', '当前', '亮色', '暗色', '用途']}
          rows={COLORS.map(([k, l, d, u]) => [
            <span className="col">
              <span>{k}</span>
              <span className="t-mono t-caption c-3">{cssVar(k)}</span>
            </span>,
            sw(`var(${cssVar(k)})`),
            <span className="t-mono t-caption">{l}</span>,
            <span className="t-mono t-caption">{d}</span>,
            <span className="t-caption c-2">{u}</span>,
          ])}
        />
      </DocSection>

      <DocSection title="新增令牌（3 个）" desc="只为补全状态而新增，没有改动任何已有值。">
        <Table
          head={['令牌', '当前', '亮色', '暗色', '理由']}
          rows={ADDED.map(([k, l, d, u]) => [
            <span className="col">
              <span>{k}</span>
              <span className="t-mono t-caption c-3">{cssVar(k)}</span>
            </span>,
            sw(`var(${cssVar(k)})`),
            <span className="t-mono t-caption">{l}</span>,
            <span className="t-mono t-caption">{d}</span>,
            <span className="t-caption c-2">{u}</span>,
          ])}
        />
      </DocSection>

      <DocSection title="分类色" desc="按 Carbon 14 色顺序分配。高对比度主题下分类色全部变为系统文字色，改用图案区分（实心、斜纹、竖纹、圆点、横纹、交叉网格）；未分类为灰色描边。">
        <div className="row wrap g-l">
          {cats.map((k) => (
            <div key={k} className="col g-s" style={{ width: 120 }}>
              <i className="q-cat" data-pat={CATS[k].pat} style={{ ['--c' as string]: CATS[k].color, height: 48, borderRadius: 4, display: 'block' }} />
              <span>{CATS[k].zh}</span>
              <span className="t-mono t-caption c-3">{CATS[k].color.replace('var(', '').replace(')', '')}</span>
            </div>
          ))}
          <div className="col g-s" style={{ width: 120 }}>
            <i className="q-cat is-idle" data-pat={1} style={{ ['--c' as string]: 'var(--cat-8)', height: 48, borderRadius: 4, display: 'block' }} />
            <span>空闲（开发）</span>
            <span className="t-caption c-3">分类色 40% + 45° 斜纹</span>
          </div>
        </div>
        <div className="row wrap g-xs">
          {Array.from({ length: 14 }).map((_, i) => (
            <span key={i} className="col g-xxs" style={{ width: 64 }}>
              <i style={{ height: 24, borderRadius: 4, background: `var(--cat-${i + 1})` }} />
              <span className="t-caption c-3 num">cat.{i + 1}</span>
            </span>
          ))}
        </div>
      </DocSection>

      <DocSection title="字号阶梯" desc="不使用更大的字号与粗体；强调只用 Semibold。数字一律 tnum。">
        <div className="col g-m">
          {[
            ['type.title', 't-title', '28/36 Semibold · 页面标题、主统计数值', '今天 7 小时 27 分'],
            ['type.subtitle', 't-subtitle', '20/28 Semibold · 区块标题、面板标题', '时间轴'],
            ['type.body_large', 't-large', '18/24 Regular · 统计数值的单位', '小时'],
            ['type.body_strong', 't-strong', '14/20 Semibold · 卡片标题、列表主名称', 'Visual Studio Code'],
            ['type.body', 't-body', '14/20 Regular · 正文、列表、表单', '戴上降噪耳机并打开计时'],
            ['type.caption', 't-caption', '12/16 Regular · 坐标轴、辅助说明、chip', '08:45 – 17:15'],
          ].map(([k, c, d, s]) => (
            <div key={k} className="row g-l" style={{ alignItems: 'baseline' }}>
              <span className="t-mono t-caption c-3" style={{ width: 160 }}>
                {k}
              </span>
              <span className={c} style={{ width: 300 }}>
                {s}
              </span>
              <span className="t-caption c-2">{d}</span>
            </div>
          ))}
        </div>
      </DocSection>

      <DocSection title="间距与节奏" desc="4 px 网格。下表的“节奏令牌”在全站统一，模板只引用它们。">
        <div className="row wrap g-xl" style={{ alignItems: 'flex-end' }}>
          {[
            ['xxs', 2],
            ['xs', 4],
            ['s', 8],
            ['m', 12],
            ['l', 16],
            ['xl', 20],
            ['xxl', 24],
            ['xxxl', 32],
          ].map(([k, v]) => (
            <span key={k} className="col g-xs" style={{ alignItems: 'center' }}>
              <i style={{ width: v as number, height: v as number, background: 'var(--accent-fill)', borderRadius: 1 }} />
              <span className="t-mono t-caption">--space-{k}</span>
              <span className="t-caption c-3">{v}</span>
            </span>
          ))}
        </div>
        <Table
          head={['节奏令牌', '值', '说明']}
          rows={[
            ['--page-margin-x', '24（space.xxl）', '页面左右边距'],
            ['--page-margin-top', '32（space.xxxl）', '标题栏下沿到页面标题'],
            ['--section-gap', '24（space.xxl）', '页头、提示条、区块之间'],
            ['--card-padding', '16（space.l）', '卡片内边距；列表卡片的行文字也对齐到 16'],
            ['--card-gap', '12（space.m）  ← 调整', '卡片之间。原值 8 在 Mica 上让 1 px 边框挤成一条粗线；改为与卡片内元素间距一致的 12，全站只剩一个“近”间距'],
            ['--card-inner-gap', '12（space.m）', '卡片内元素之间、区块标题到内容'],
          ].map((r) => r.map((c, i) => (i === 0 ? <span className="t-mono t-caption">{c}</span> : <span className={i === 2 ? 't-caption c-2' : ''}>{c}</span>)))}
        />
      </DocSection>

      <DocSection title="圆角、密度、阴影">
        <div className="row wrap g-xxl">
          {[
            ['控件 4', 4],
            ['卡片 / 浮层 8', 8],
            ['时间轴窄色块 2', 2],
          ].map(([l, r]) => (
            <span key={l} className="col g-s">
              <i style={{ width: 80, height: 48, borderRadius: r as number, background: 'var(--fill-card)', border: '1px solid var(--stroke-control-strong)' }} />
              <span className="t-caption c-2">{l}</span>
            </span>
          ))}
          <span className="col g-s">
            <span className="row g-s" style={{ alignItems: 'flex-end' }}>
              <i style={{ width: 80, height: 32, borderRadius: 4, border: '1px dashed var(--text-tertiary)' }} />
              <i style={{ width: 80, height: 24, borderRadius: 4, border: '1px dashed var(--text-tertiary)' }} />
            </span>
            <span className="t-caption c-2">控件 标准 32 / 紧凑 24 · 行 标准 40 / 紧凑 32</span>
          </span>
        </div>
        <div className="row wrap g-xxl" style={{ padding: '16px 0' }}>
          {['2', '8', '16', '28', '64'].map((s) => (
            <span key={s} className="col g-s" style={{ alignItems: 'center' }}>
              <i style={{ width: 96, height: 64, borderRadius: 8, background: 'var(--bg-flyout)', boxShadow: `var(--shadow-${s})` }} />
              <span className="t-mono t-caption">--shadow-{s}</span>
            </span>
          ))}
        </div>
        <span className="t-caption c-2">动效：悬停颜色 83 ms（--motion-hover）；弹出层淡入 167 ms（--motion-fade）；侧栏滑入 250 ms（--motion-slide）。系统“减少动画”时全部为 0。进度环为静态 270° 弧，不旋转。</span>
      </DocSection>
    </Doc>
  )
}
