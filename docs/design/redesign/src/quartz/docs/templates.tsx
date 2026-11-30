import type { ReactNode } from 'react'
import { Doc, DocSection, Table } from './common'

const Box = ({ label, h, style, children, accent }: { label?: ReactNode; h?: number; style?: React.CSSProperties; children?: ReactNode; accent?: boolean }) => (
  <div
    className="col g-xs t-caption"
    style={{
      border: `1px ${accent ? 'solid' : 'dashed'} ${accent ? 'var(--accent-fill)' : 'var(--stroke-control-strong)'}`,
      borderRadius: 6,
      padding: 8,
      minHeight: h,
      color: 'var(--text-secondary)',
      background: accent ? 'var(--accent-fill-subtle)' : 'var(--fill-card)',
      minWidth: 0,
      ...style,
    }}
  >
    {label && <span>{label}</span>}
    {children}
  </div>
)

function Window({ children, side = 'expanded', panel }: { children: ReactNode; side?: 'expanded' | 'collapsed'; panel?: ReactNode }) {
  return (
    <div className="col" style={{ border: '1px solid var(--stroke-card)', borderRadius: 8, overflow: 'hidden', background: 'var(--bg-base)', height: 380 }}>
      <div className="row t-caption c-3" style={{ height: 22, padding: '0 10px', flex: 'none' }}>
        标题栏 32
      </div>
      <div className="row stretch grow" style={{ minHeight: 0 }}>
        <div className="col t-caption c-3" style={{ width: side === 'expanded' ? 110 : 26, padding: 6, gap: 6, flex: 'none' }}>
          {side === 'expanded' ? '侧边栏 240' : '48'}
        </div>
        <div className="row grow stretch" style={{ background: 'var(--fill-layer)', borderTopLeftRadius: 8, borderTop: '1px solid var(--stroke-card)', borderLeft: '1px solid var(--stroke-card)', minWidth: 0 }}>
          <div className="col grow" style={{ padding: '14px 16px', gap: 10, minWidth: 0 }}>
            {children}
          </div>
          {panel}
        </div>
      </div>
    </div>
  )
}

const Head = ({ tabs, action = '主操作' }: { tabs?: boolean; action?: string }) => (
  <div className="col g-xs">
    <div className="row g-s" style={{ alignItems: 'flex-end' }}>
      <div className="col grow">
        <span className="t-subtitle">页面标题</span>
        <span className="t-caption c-2">副信息（日期、范围、总计）</span>
      </div>
      <Box label="页头控件 · 次要" />
      <Box label={action} accent />
    </div>
    {tabs && (
      <div className="row g-m t-caption">
        <span style={{ borderBottom: '3px solid var(--accent-fill)', paddingBottom: 2 }}>子页 1</span>
        <span className="c-2">子页 2</span>
        <span className="c-2">子页 3</span>
      </div>
    )}
  </div>
)

export function TemplatesDoc() {
  return (
    <Doc>
      <div className="col g-xs">
        <h1 className="t-title" style={{ margin: 0 }}>
          页面模板
        </h1>
        <span className="c-2">三种模板共用同一个页头、同一个提示条位置、同一套间距令牌。差别只在内容区的排布。</span>
      </div>

      <DocSection title="共同结构（三种模板都一样）">
        <Table
          head={['部位', '规则']}
          rows={[
            ['内容宽度', '最大 1200 px，超出居中；左右边距 24；顶部 32；底部 32。'],
            ['页头', '左：页面标题（type.title）+ 副信息（body / secondary）。右：页头控件，最右是本页唯一的主操作（如有）。窄窗口下右侧整体换到标题下方，不缩小。'],
            ['子页标签', '在页头内、标题行下方。选中项文字变为 primary，底部 3×16 强调色指示条——与侧边栏、分段控件同一个“选中”语言。'],
            ['页面提示条', '固定在页头之下、第一个区块之上，宽度等于内容宽度。多条时按严重程度纵向排列，间距 8。所有状态提示都只用 InfoBar。'],
            ['区块', '区块之间 24。区块标题 type.subtitle，可带副信息（secondary）与右侧控件。图表区块不放在卡片里，直接画在内容层上；列表、表单、可操作对象放在卡片里。'],
            ['卡片', '卡片之间 12，内边距 16，内部元素之间 12。卡片标题 body_strong；只有一个视觉上突出的主操作。'],
            ['加载', '首次加载：在内容位置画静态骨架，保持最终几何；页头照常显示。刷新：保留内容，超过 300 ms 在副信息里显示进度环 + “正在更新…”。'],
            ['空', '空状态组件放在第一个区块的位置，水平居中；有且只有一个主操作。'],
            ['错误', '页面级（整页无法加载）：错误 InfoBar 放在提示条位置；局部（某区块失败）：错误 InfoBar 替换该区块内容。都带“重试”。'],
          ].map(([a, b]) => [<span className="t-strong">{a}</span>, <span className="c-2">{b}</span>])}
        />
      </DocSection>

      <DocSection title="A · 仪表盘" desc="今天、本周、自控 · 专注与复盘。顶部是日期 / 范围导航（在页头右侧）；纵向区块流；点开对象时打开右侧面板。">
        <div className="row g-l wrap">
          <div style={{ flex: '2 1 520px' }}>
            <Window>
              <Head action="（可无）" />
              <Box label="页面提示条（InfoBar，可选）" />
              <Box label="区块 · 概览（统计数字 6/3/2/1 列 + 分类占比条）" h={50} />
              <Box label="区块 · 图表（直接在内容层上，不加卡片）" h={70} />
              <div className="row g-s">
                <Box label="卡片 · 列表" h={60} style={{ flex: 3 }} />
                <Box label="卡片 · 队列" h={60} style={{ flex: 2 }} />
              </div>
            </Window>
          </div>
          <div style={{ flex: '1 1 300px' }} className="col g-s c-2">
            <span>· 双栏卡片在内容有效宽度 ≥ 720 px 时左右并排（3 : 2），否则上下堆叠。</span>
            <span>· 统计数字只允许 6、3、2、1 列，不出现 5 + 1 的孤立格。</span>
            <span>· 有效宽度 = 内容宽度 ÷ 文字缩放，200% 文字时会自动按窄窗口排。</span>
          </div>
        </div>
      </DocSection>

      <DocSection title="B · 主从" desc="分类与规则（规则集、分类、未分类）、自控 · 国策树。左侧列表或树，右侧详情或编辑视图。">
        <div className="row g-l wrap">
          <div style={{ flex: '2 1 520px' }}>
            <Window>
              <Head tabs action="新建…" />
              <div className="row g-s grow" style={{ alignItems: 'stretch' }}>
                <Box label="主：列表 / 树卡片（固定 280–380）" style={{ width: 150, flex: 'none' }}>
                  <Box label="选中项（3×16 指示条）" accent />
                </Box>
                <Box label="从：详情卡片 → 切换为编辑视图（带返回）" style={{ flex: 1 }} />
              </div>
            </Window>
          </div>
          <div style={{ flex: '1 1 300px' }} className="col g-s c-2">
            <span>· 有效宽度 &lt; 720 px：只显示一栏。默认显示“主”，选中后显示“从”，“从”顶部带返回按钮（二级视图）。</span>
            <span>· 规则文本编辑、粘贴导入在“从”区域内进行（编辑视图），不放进 360 px 面板——TOML 需要至少约 72 列。</span>
            <span>· 只有编辑一个对象的少量字段时（新建分类、国策定义）才用右侧面板。</span>
          </div>
        </div>
      </DocSection>

      <DocSection title="C · 表单" desc="设置。左侧分组索引，右侧分组卡片铺满剩余宽度。">
        <div className="row g-l wrap">
          <div style={{ flex: '2 1 520px' }}>
            <Window>
              <Head action="（无）" />
              <div className="row g-m grow" style={{ alignItems: 'flex-start' }}>
                <div className="col g-xs" style={{ width: 90, flex: 'none' }}>
                  <Box label="分组索引 180" accent />
                  <Box label="常规" />
                  <Box label="记录" />
                </div>
                <div className="col g-s grow">
                  <span className="t-strong">分组标题（subtitle）</span>
                  <Box label="设置组卡片：多个设置行，行间 1 px 分隔线；子设置缩进并用次级底色" h={90} />
                  <span className="t-strong">分组标题</span>
                  <Box h={50} />
                </div>
              </div>
            </Window>
          </div>
          <div style={{ flex: '1 1 300px' }} className="col g-s c-2">
            <span>· 设置行铺满内容宽度（最大 1200 − 180 − 24），控件靠右，不再出现右侧大片空白。</span>
            <span>· 有效宽度 &lt; 720 px：分组索引变为顶部的“跳转到”下拉。</span>
            <span>· 一组相关设置是一张卡片，而不是一行一张卡片。</span>
          </div>
        </div>
      </DocSection>

      <DocSection title="右侧面板（唯一规格）" desc="今天的详情、标注列表 / 编辑、新建分类、添加外部源、新建链、裁决、结算、国策定义共用。">
        <div className="row g-l wrap">
          <div style={{ flex: '2 1 520px' }}>
            <Window
              side="collapsed"
              panel={
                <div className="col" style={{ width: 170, borderLeft: '1px solid var(--stroke-divider)', flex: 'none' }}>
                  <div className="row g-xs t-caption" style={{ padding: 8 }}>
                    <span className="grow">
                      <span className="t-strong">标题</span>
                      <br />
                      <span className="c-2">副标题</span>
                    </span>
                    <span>✕</span>
                  </div>
                  <Box label="可滚动内容（分段：小标题 body_strong）" style={{ margin: '0 8px', flex: 1 }} />
                  <div className="row g-xs t-caption" style={{ padding: 8, borderTop: '1px solid var(--stroke-divider)' }}>
                    <Box label="更多" />
                    <span className="grow" />
                    <Box label="主按钮" accent />
                  </div>
                </div>
              }
            >
              <Head />
              <Box label="页面内容（主区域 ≥ 731 px）" h={160} />
            </Window>
          </div>
          <div style={{ flex: '1 1 300px' }}>
            <Table
              head={['项', '规则']}
              rows={[
                ['宽度', '360 px；左侧 1 px 分隔线'],
                ['头部', '标题（subtitle）、可选副标题（caption）、关闭。二级视图左侧加返回。'],
                ['底部', '固定操作栏：次要动作靠左（“更多”、复制等），取消 + 主按钮靠右，主按钮在最右。'],
                ['并排', '窗口 ≥ 1008：主区域放得下 731 px 就并排；放不下先把侧边栏收成 48，仍不够就改浮层。1280 宽打开面板时侧边栏会收起。'],
                ['浮层', '窗口 < 1008：bg.flyout + stroke.surface + shadow.28，贴右边全高。点外部或 Esc 关闭；有未保存改动先弹确认。'],
                ['焦点', '打开后焦点进入面板标题；关闭后回到触发元素。'],
              ].map(([a, b]) => [<span className="t-strong">{a}</span>, <span className="t-caption c-2">{b}</span>])}
            />
          </div>
        </div>
        <span className="c-2">对话框只用于不可逆或需要阻断的确认：删除数据、缩短保留期、熄灭国策、轮换密钥、显示一次性密钥、放弃未保存更改。</span>
      </DocSection>
    </Doc>
  )
}
