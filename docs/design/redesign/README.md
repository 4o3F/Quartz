# 界面重设计稿（2026-11-30）

本目录是 Figma Make 依据 [redesign-brief.md](../redesign-brief.md) 生成的完整 Web 设计稿（React + Vite），包括所有页面与状态、组件库、页面模板、令牌、托盘与通知，以及新 Logo“相位”。它是界面重做的**唯一视觉依据**：实现与设计稿不一致时，以设计稿为准；确需偏离时，在本文“实现偏离”一节记录原因。

原始导出为 `Quartz UI Redesign.zip`。归档时去掉了 `.figma/` 工具脚本（只保留 `vite.config.ts` 需要的 `site.json`），以及面向 Figma 内置代理的 `AGENTS.md` / `CLAUDE.md`。

## 查看与截图

```bash
cd docs/design/redesign
pnpm install
pnpm dev                            # 浏览器打开，左侧索引切换页面，顶栏切换主题、尺寸、文字大小、语言
pnpm build && node shoot.mjs ../../../target/redesign/shots/light light   # 全部 83 个状态 + 7 个文档页
node brand-export.mjs ../../..       # 重新生成标志 SVG 与 quartz.ico（设 BRAND_PREVIEW=路径.png 输出校样）
```

- 地址格式 `/?theme=light|dark|hc&size=s&ts=1.5&lang=en#页面/状态`；应用只在加载时读取 hash，所以每张截图都要整页导航。
- `shoot.mjs` 自带静态服务器（随机端口），使用 Playwright 下载的 Chromium（或环境变量 `CHROMIUM`），不打开任何桌面窗口。
- 截图输出到 `target/`（不入库）。

## 文件对照

| 设计稿 | 内容 | 实现落点 |
|---|---|---|
| `src/quartz/tokens.css` | 全部令牌（浅、深、高对比） | `quartz-ui/src/app/tokens.rs`、`metrics.rs` |
| `src/quartz/ui.tsx` | 基础组件：按钮、分段、标签页、chip、InfoBar、空状态、骨架、进度、统计块、输入、下拉、开关、字段、设置行、卡片、区块标题、页头、菜单、日历、对话框、KV | `app/widgets.rs`（按需拆分为 `app/widgets/*.rs`） |
| `src/quartz/shell.tsx` | 标题栏、侧边栏、三种页面模板、右侧面板、设置分组 | `app/shell/mod.rs`、`app/shell/nav.rs`、`app/widgets/layout.rs`、`quartz-ui/src/layout.rs` |
| `src/quartz/charts.tsx` | 分类条、图例、排行条、堆叠柱、折线、迷你柱、时间轴 | `app/shell/charts.rs`、`timeline.rs`、`ranking.rs`、`week.rs` |
| `src/quartz/brand.tsx` | 相位标志几何、托盘图标状态位 | 图标资源生成与 `platform/windows/tray/variants.rs` |
| `src/quartz/pages/*.tsx` | 每页每个状态 | `app/shell/*.rs` 对应页面 |
| `src/quartz/docs/notes.tsx` | 设计说明：核心规则、每页主操作、偏离原需求之处、新文案、可访问性 | 本文“设计规则” |
| `src/quartz/data.ts` | 样例数据 | `app/preview.rs` 预览场景 |

## 设计规则（摘自设计说明）

1. **一个“选中”语言**：侧边栏、子页标签、分段控件、列表行、树节点都用 3 × 16 px 强调色指示条表示选中。强调色只用于主按钮、选中、进度、链接，不用于数据。
2. **一个主操作**：每张卡片、面板、页头最多一个强调色按钮；其余依次降级为普通按钮（最多 1 个）和“更多”菜单。不可用的动作隐藏，或在菜单里禁用并附原因。
3. **图表不进卡片**：图表直接画在内容层；只有列表、表单和可操作对象放卡片。
4. **一个提示条**：加载失败、保存失败、冲突、暂停、历史缺失、待裁决入口都用 InfoBar，只按严重程度换图标与底色。
5. **不打分**：统计只给数值；红色只用于数据错误和系统故障。
6. **宽度靠测量**：列数、是否并排、是否只留图标，都按“内容宽度 ÷ 文字缩放”决定，不写死断点。
7. **时间不跳动**：剩余时间写明“打开页面时计算”；不做秒级倒计时和循环动画。
8. **Logo 在界面内永远单色**，跟随 `text.primary`；双色（紫晶）只用于应用图标、安装程序和网站。

## 实施计划

每个阶段单独提交，并在提交前审查。各阶段完成时都要做以下检查：
- `cargo fmt`；
- `cargo clippy --all-targets -- -D warnings`；
- 单线程测试；
- 离屏预览截图，并与设计稿逐状态对比。

| 阶段 | 范围 | 完成标准 |
|---|---|---|
| 0 | 归档设计稿、截图脚本、本计划 | 本目录可构建并截图 |
| 1 | **令牌与品牌**：令牌对齐 `tokens.css`（卡片间距 12、`accent.fill_pressed/disabled/subtle`、页边距 24/32、行高 40/32、侧栏 240、面板 360）；相位标志 SVG 母版；应用图标 `quartz.ico` 嵌入 exe；托盘图标改为相位标志＋左上／右下状态位（录制、暂停、隐私、错误 × 专注、预约、待裁决）；标题栏、连接页、故障页使用单色标志 | 令牌单元测试通过；托盘 8 种状态在浅、深任务栏下的离屏渲染与设计稿一致 |
| 2 | **组件层**：2a 为令牌、基础组件和 `components` 画廊；2b 为三种页面模板、右侧面板（360，头部＋底部操作栏）、列表行、侧边栏 240／48 及现有页面的外壳接入 | 2a 检查组件状态、主题、文字缩放和原页面兼容性，并逐状态对比离屏截图；2b 检查外壳切换后的页面功能 |
| 3 | **今天、本周**：概览统计＋分类条，时间轴头部三组控件＋状态图例，图表移出卡片，排行＋待标注并排，详情面板，标注编辑；本周两图上下对齐 | 今天 14 个、本周全部状态截图与设计稿一致 |
| 4 | **分类与规则**：标签页、规则集树＋详情主从、条件可读句子、编辑／导入在“从”区域内切换、分类拖动排序、未分类队列 | 规则 11 个状态一致 |
| 5 | **设置**：分组索引＋铺满的设置卡片、单项保存失败、确认对话框、热键录入、外部源与一次性密钥 | 设置 12 个状态一致 |
| 6 | **自控**：专注与复盘（待裁决 InfoBar、链卡片四种状态、新建链表单）、裁决面板（编号分区）、国策树（结算、熄灭、国策库）；补齐自控预览场景 | 专注 11、裁决 13、国策 8 个状态一致 |
| 7 | **系统界面**：连接中、8 种核心故障、托盘菜单、通知文案（按“新文案”表） | 状态截图一致；托盘与通知文案按 i18n 更新 |
| 8 | **收尾**：更新 07 UI、11 设计系统、ui-audit（标记已解决），清理死代码与未用 i18n 键 | 文档与实现一致 |

阶段 2a 已增加 `QUARTZ_PREVIEW_STATE=components`，使用原有预览窗口的离屏放置流程。画廊按 `docs/components.tsx` 的顺序排列，并补充 KV 示例。基础组件使用 `fluent.json` 的颜色和尺寸；应用字母图标的样例颜色来自 `data.ts`，保存在 `sample.*` 调色板项中。本次按要求未启动应用或预览窗口，离屏截图与逐状态视觉对比待执行。

`QUARTZ_PREVIEW_SCROLL_Y=<像素>` 指定预览主内容的初始纵向滚动位置，单位为逻辑像素，默认 `0`；正值向下滚动，超出内容范围时由 GPUI 限制到末尾。它同时作用于外壳主列和 `components` 画廊，没有主滚动容器的场景会忽略此值。可在 1280×800 下依次设置 `0`、`700`、`1400`，保留相邻屏幕的重叠区域。

阶段 2a 的代码检查使用 Windows Cargo：

- `cargo.exe fmt --all`。
- `cargo.exe clippy -j 1 --workspace --all-targets -- -D warnings`。
- `cargo.exe test -j 1 -p quartz-ui -- --test-threads=1`。

阶段 2b 已接入标题栏与 240／48 px 导航、三种页面模板及统一 360 px 右侧面板。`quartz-ui/src/layout.rs` 按 `ctx.tsx::computeLayout` 计算停靠和页面有效宽度：主区域保留至少 731 px 才停靠；必要时先收起导航；页面按 `min(1200, mainW) − 48` 除以文字缩放后的宽度，在 720 px 切换布局。今天、本周、自控使用仪表盘模板，规则集使用主从模板，设置使用表单模板。规则的文本编辑和粘贴导入仍在主从模板的详情区域内；外部源的创建、确认与一次性密钥使用模态 `dialog`。

`QUARTZ_PREVIEW_STATE=templates` 按 `docs/templates.tsx` 的顺序展示共同结构表、三种模板缩略图及右侧面板规格，支持原有主题、文字缩放和 `QUARTZ_PREVIEW_SCROLL_Y` 参数。本阶段按要求未启动应用或预览窗口，也未生成截图；页面与面板的视觉对比由离屏预览继续验收。

阶段 2b 的文件与设计映射：

| 文件（相对于 `crates/quartz-ui/src`，另行注明除外） | 设计与接入范围 |
|---|---|
| `app/widgets/layout.rs`、`app/widgets.rs`、`app/widgets/surfaces.rs` | `DashboardPage`、`MasterDetailPage`、`FormPage`、`SettingsGroup`、`Panel`、`PanelSection`；页头兼容副信息与描述插槽 |
| `layout.rs` | `ctx.tsx::computeLayout` 的停靠、导航和有效宽度规则；断点、停靠下限和文字缩放测试 |
| `app/shell/mod.rs`、`app/shell/nav.rs` | `AppWindow`、`Sidebar`、`NavItem`；主内容圆角、导航切换、待裁决角标和录制状态 |
| `app/shell/details.rs`、`live_details.rs`、`annotation_editor.rs`、`adjudicate_panel/render.rs`、`policy_tree.rs` | 详情、实时详情、标注列表与编辑、裁决、国策结算与熄灭接入统一面板；各文件均位于 `app/shell/` 下 |
| `app/shell/today.rs`、`week.rs`、`selfreg/render.rs`、`rules.rs`、`settings.rs` | 五个页面接入模板；窄布局主从切换与设置分组跳转；各文件均位于 `app/shell/` 下 |
| `app/shell/charts.rs`、`ranking.rs`、`live.rs`、`timeline.rs` | 图表使用同一有效宽度决策，更新测试外壳的初始字段；各文件均位于 `app/shell/` 下 |
| `app/shell/settings/selfreg.rs` | 设置分组标题移到 `SettingsGroup`；外部源创建、确认与一次性密钥接入已有 `dialog` |
| `app/icons.rs`、`../assets/icons/manifest.json`、8 个新增 SVG | 固定清单版本的 CalendarToday、CalendarWorkWeek、TargetArrow、TagMultiple，均提供 20 px Regular／Filled |
| `format/message.rs`、`crates/quartz-i18n/locales/{zh-CN,en}.yml`（仓库根目录） | “记录已暂停”导航文案 |
| `app/widgets/templates.rs`、`app/preview.rs`、`app/shell/preview.rs`、`scripts/preview-screenshots.ts`（仓库根目录） | `templates` 文档预览场景及既有预览入口 |

阶段 2b 验证通过：`cargo.exe fmt --all`；`cargo.exe clippy -j 1 --workspace --all-targets -- -D warnings`；`cargo.exe test -j 1 -p quartz-ui -- --test-threads=1`（364 项单元测试通过，0 项失败）。

## 实现偏离

（实施中继续填写：设计稿中依赖尚不存在的后端能力、GPUI 无法直接实现的效果，以及对应的处理方式。）

| 项 | 设计稿 | 实现 | 原因 |
|---|---|---|---|
| exe 图标 | 任务栏、开始菜单用无底板标志（按浅深主题切换 altform） | `quartz.ico` 用带底板的主图标（墨底双色） | 经典 Win32 exe 只有一套图标资源，不能按主题切换；墨底在浅、深任务栏上都可读。无底板资源留到有 MSIX 包时再出 |
| 16–32 px 位图 | 在像素网格上手工微调 | 由同一几何超采样抗锯齿生成（ico 由 `brand-export.mjs` 经 Chromium 渲染；托盘由 `tray_mark.rs` 运行时按系统小图标尺寸渲染） | 托盘要按 DPI 与任务栏主题动态生成；通道宽度仍按光学尺寸 1.8 / 1.2 / 0.8 |
| 托盘角标 | 左上、右下两个状态位可任意组合 | 已实现组合；旧实现中“暂停、隐私、异常时不显示自控角标”的限制已取消 | 两个状态位互不遮挡，设计稿明确列出“隐私 + 待裁决” |
| 故障诊断字段 | 展示退出码、迁移前后版本、数据库版本、会话名称与静态示例代码 | 显示现有故障类型代码、核心与界面实际版本、协议范围和真实备份路径 | 启动错误协议没有退出码、数据库版本或冲突会话字段；TODO：补齐诊断数据后增加对应行 |
| 数据库恢复命令 | `quartz db restore --from`，没有替换风险说明 | 保留现有可执行的 `quartz restore-backup --yes` 命令及恢复警告 | 继续使用当前命令行接口，并保留恢复会替换数据库的操作条件 |
| 托盘中的放弃与切换链 | 提供“放弃本次任务…”及切换热键链 | 首层显示当前链的现有动作，链子菜单显示全部链与当前链勾选 | 托盘现有命令不含放弃或修改热键链；本阶段保留动作行为，TODO：接入对应命令后补齐入口 |
| 通知后续动作 | “查看并判允许…”预选允许；判失败成功后发送静默重置通知 | 保留现有打开裁决面板和后台判失败行为，更新按钮文案 | 现有通知激活参数不区分正文与允许按钮，也没有重置通知发布路径；TODO：扩展激活与结果发布后接入 |
| 通知证据缺失 | 示例包含域名、发生分钟与持续时间 | 证据可用时读取实际域名或外部源名称；缺失时描述事件发生时的任务时长，或使用概括文案 | 删除的证据、非域名监视条件和已结束任务可能没有完整的事实字段 |
| 设置分组索引 | 整页滚动，左侧 180 px 分组索引使用 CSS sticky | 页头与设置组共同滚动，左侧索引随滚动偏移保持可见。有效宽度不足 720 px 时，索引改为顶部下拉菜单 | GPUI 没有 CSS sticky 定位，使用布局完成后的分组锚点定位，并补偿索引的滚动偏移 |
| 设置日期输入 | 可编辑的日期 Input | 等宽日期按钮打开现有日历，保留昨天上限、范围校验与每周首日设置 | 继续复用已实现的日期选择行为 |
| 设置保存失败详情 | 开机自启行显示注册表写入被拒绝 | 预览展示设计文案；实时请求在对应行显示通用保存失败 | 核心以 `internal` 返回自动启动和存储失败，响应没有注册表错误原因 |
| 设置版本与许可证 | 关于显示样例版本 0.9.2 | 实时及预览使用构建版本和核心响应，并增加 MIT / Apache-2.0 许可证行 | 保留当前版本信息，并完成本阶段要求的许可证行 |
| Today 应用图标 | 使用 VS Code、Edge、飞书、微信、Terminal 的应用图标 | 继续使用现有应用类型图标；颜色取主题令牌 | 当前应用模型仅携带应用类型，没有可供 UI 使用的应用图标资源 |
| Today 暂停恢复时间 | 暂停提示显示自动恢复时间 | 预览显示 15:30；实时状态显示暂停期间不记录的说明 | 当前状态快照没有暂停到期时间，不能向实时用户显示预览时间 |
| 详情更多操作 | 创建隐私规则、删除相关数据 | 收进更多菜单，显示禁用原因 | 当前详情动作没有隐私规则和数据删除接口；保留现有能力范围 |
| Today 预览汇总 | 概览、排行、逐段时间轴分别使用 `data.ts` 中的样例数组 | 预览分别提供汇总值和逐段值；实时页面继续使用核心查询结果 | 设计样例的总计与逐段相加结果不同，例如概览为 447 分钟，活动片段合计为 404 分钟 |
| Week 预览汇总 | 分类时长与专注、分心占比分别使用 `data.ts` 的样例值 | 预览单独提供两组值，分类顺序与设计一致；实时页面按核心分类汇总计算占比 | 设计中的占比与分类时长相加后计算的结果不同 |
| Week 纵轴 | 时长图上限 10 小时，标出 0、4、8 小时 | 预览使用相同刻度；实时数据超过 10 小时时，继续按已有模型扩展纵轴 | 保留长时间活动数据的完整显示 |
| 分类排序 | 拖动对象行的把手排序 | 把手随悬停显示；在“更多”菜单中使用上移、下移 | 当前分类模型只提供相邻上移、下移操作，尚未实现拖拽提交 |
| 规则文本格式 | 示例使用 `[ruleset]`、`name` 等展示字段 | 编辑与导入继续使用核心接受的 `format`、`[set]`、`id`、`label` 字段，保留 TOML 行号和诊断标记 | 必须让显示的文本可直接校验、预览、保存和导入，因此示例行数与设计稿有差异 |
| 停用条目条件 | 停用条目显示原条件 | 有条件快照时显示可读条件；只有目标时显示目标键名 | `RuleView::Own` 的停用指令可只包含目标，未提供原规则的条件快照 |
| Rules 应用图标 | 使用应用图标 | 使用已有应用类型图标 | 队列模型没有应用图标资源 |
| 未分类计算中 | 进度条下持续显示部分结果 | `progress` 预览提供固定部分结果；实时查询按现有接口在完成后显示结果 | 当前查询的进度事件只携带已计算天数和总天数，没有部分结果 |
| Rules 错误码 | 展示 `core_unavailable`、`ruleset_read_failed` | InfoBar 显示实际请求错误码，如 `connection_error`、`invalid_response` | 保留核心与连接层现有诊断信息 |


### 阶段 3a 对比图修正

Today 正常、选择范围、归类菜单和标注相关预览共用 `sample.rs` 的活动片段；概览、排行和选择摘要使用设计稿各自提供的汇总值。所有 Today 预览的页头标注数固定为 3。时间轴模式、缩放、页头标注和暂停恢复按钮使用固定版本 Fluent 图标，16 px NoteEdit 使用同版本 Edit 图标，16 px CursorClick 使用同版本 Cursor 图标。

选择条提供可编辑开始、结束时间，输入按当天时区校验并更新选择范围；无效时间不提交标注。当前标注模型只支持单个范围，因此省略设计稿中的“添加范围”按钮；创建标注继续复用已有编辑流程。

仍需补齐活跃片段的时钟异常标记、应用图标及详情规则说明排版。详情常见标题时长目前由样例片段计算，与设计稿的独立标题数组存在差异。

本轮没有启动应用、预览或截图工具，修改后的视觉效果尚未重新渲染验收。

本轮验证通过：`cargo.exe fmt --all`；`cargo.exe clippy -j 1 --workspace --all-targets -- -D warnings`；`cargo.exe test -j 1 -p quartz-ui -- --test-threads=1`（366 项通过）；`cargo.exe test -j 1 -p quartz-i18n -- --test-threads=1`（12 项通过）。

### 阶段 3b

本周页的分类柱状图和专注、分心折线图上下排列，使用相同的 44 px 纵轴宽度、七个日期位置及横轴标签，直接放在内容层。折线使用中性色、空心圆和空心方块，缺失记录处断开；未来日期显示虚线柱。加载状态使用进度条和骨架，空状态使用 `Empty`，错误状态使用 `InfoBar`。

标注列表使用时间范围、类型 Chip、标签、备注与分类 Chip，底部提供“新建标注”。编辑面板使用共享 `Field`、`Input` 和 `TextArea`，校验错误显示在对应字段下方；保留保存、重试、删除确认、时区重复时间选择和跨日端点只读逻辑。底部“取消”和“保存”使用标准密度，右侧对齐。

`today-annotations` 和 `annotation-editor` 使用设计稿中的三条标注及 15:12–15:05 的时间校验样例；`week`、`week-loading`、新增的 `week-empty`、`week-error` 使用周一开始的固定周。11 月 21 日为今天，周日为未来日期，周一为 7 小时 27 分，全周为 32 小时 3 分。英文和简体中文均提供新增文案。空闲片段及其图例用中性色斜线绘制，详情选中片段使用深色边框。

本阶段未启动应用或预览、未生成截图；浅色与深色的逐状态视觉对比待执行。

阶段 3b 验证通过：使用 Windows Cargo 执行 `cargo.exe fmt --all`；`cargo.exe clippy -j 1 --workspace --all-targets -- -D warnings`；`cargo.exe test -j 1 -p quartz-ui -- --test-threads=1`（366 项通过）；`cargo.exe test -j 1 -p quartz-i18n -- --test-threads=1`（12 项通过）。

### 阶段 4

分类与规则页使用下划线标签页，规则集标签提供图标重载按钮，规则集和分类标签分别提供新建主操作。规则集使用 340 px 树与详情主从布局，编辑和导入时树宽为 280 px，详情区域切换为带返回按钮的 TOML 编辑器。详情标题和条目分别放在卡片内，条件以可读句子显示，字段下划线提供原始字段提示。停用、删除与分类移动、归档操作收进“更多”菜单，保留原有确认与错误处理。

分类创建和编辑接入统一右侧面板，提供名称、带占用标记的色板、统计倾向及帮助文案，编辑面板底部左侧为归档，右侧为取消、保存。未分类队列使用对象行，隐藏应用汇总数量与时长并保留隐私说明；创建规则继续带入原有条件。本周分类图例与折线图例改为正文字号，未来日期柱通过路径绘制虚线边框。

预览场景与设计状态的对应如下；场景解析测试同时检查这些入口所属的页面。

| 设计状态 | 预览场景 |
|---|---|
| sets | `rules` |
| edit | `rule-editor` |
| preview | `rule-editor-preview` |
| import | `rule-import` |
| conflict | `rules-conflict` |
| loadFailed | `rules-load-failed` |
| detailFailed | `rules-detail-failed` |
| cats | `rules-categories` |
| catEdit | `rules-category-edit` |
| uncat | `unclassified` |
| uncatComputing | `progress` |

阶段 4 按要求未启动应用或预览、未生成截图。浅色、深色与文字缩放下的逐状态渲染对比待执行。

### 阶段 4 对比图修正

本轮逐张查看了 11 个规则页状态的设计与原生对比图，修正页头操作、内置规则集名称、树节点与条目 Chip、域名列表条件、编辑器高度与错误行定位、校验提示排版、分类对象行与独立归档卡片、分类编辑面板以及未分类工具栏。内置规则集名称随界面语言切换；同一字段的多个“任一精确匹配”合并显示为“属于 [值列表]”，保存时保留核心支持的条件结构。

规则编辑器保留 16 行的可见高度，诊断使用主题颜色绘制行背景与左侧标记，并滚动到首个错误。校验提示按标题及复制按钮、错误码与位置、消息正文排列。分类色板按 8 列排列，选中色使用外侧指示环；分类名称输入提供必填标记和焦点下划线。已隐藏应用按源记录汇总，预览的 3 个应用合计 12 分钟。

新建规则集在编辑和导入视图中保持可用，编辑器中的未保存内容继续通过离开确认处理；再次点击粘贴导入保留当前文本。本轮未启动应用或预览，修改后的画面待重新渲染核对。

本轮验证通过：使用 Windows Cargo 执行 `cargo.exe fmt --all`；`cargo.exe clippy -j 1 --workspace --all-targets -- -D warnings`；`cargo.exe test -j 1 -p quartz-ui -- --test-threads=1`（367 项通过）；`cargo.exe test -j 1 -p quartz-i18n -- --test-threads=1`（12 项通过）。图标清单沿用原有固定 Fluent 提交，补齐粘贴、归档与恢复的 16／20 px 资源。

### 阶段 5

设置页按常规、记录、自控协议、数据、浏览器和关于排列，每组使用 `SettingsGroup` 和铺满可用宽度的设置卡片。外部信号源位于自控协议的第三张卡片。行内使用 20 px 图标、标题与说明、开关状态标签、选择器和操作按钮；预热项与热键项缩进显示。左侧索引保留全部分组，选中项使用 3 × 16 px 指示条。备份列表支持展开与收起。

保存中的指示器跟随正在提交的项目，保存失败在该项目标题下显示图标和错误说明；页面加载失败显示可重试的 Critical InfoBar 和常规组骨架。缩短标题保留期和删除日期范围使用模态确认对话框。自控加载期间禁用开关，热键使用键帽，录入状态使用强调下划线，注册失败显示在对应热键下方。

添加外部源使用 shell 的侧面板布局，包含名称、允许的信号、多选链与国策、每分钟请求数以及权限说明。一次性密钥使用等宽字段和复制按钮，须勾选“我已把密钥保存到安全的位置”后才能关闭；下一把密钥会重新要求勾选。所有预览场景默认启用自控，并显示待裁决数量 2。数据页、浏览器状态与日志入口、关于的版本和许可证继续使用现有数据与操作回调。

| 设计状态 | 预览场景 |
|---|---|
| normal | `settings` |
| saving | `settings-saving` |
| itemFailed | `settings-item-failed` |
| shorten | `settings-shorten-confirm` |
| self | `settings-selfreg` |
| recording | `settings-hotkey-recording` |
| hotkeyFail | `settings-hotkey-failed` |
| addSource | `settings-add-source` |
| secret | `settings-source-secret` |
| data | `settings-data` |
| deleteRange | `settings-delete-confirm` |
| loadFailed | `settings-load-failed` |

`settings-resident-off`、`settings-browser`、`settings-about` 保留。预览脚本的场景清单同步增加上述入口。规则编辑器以最小滚动显示位置最早的完整错误行；分类编辑面板的归档按钮位于页脚最左侧，取消和保存位于右侧。

本阶段未启动应用或预览、未生成截图；浅色与深色的逐状态视觉核对待执行。

阶段 5 验证通过：使用 Windows Cargo 执行 `cargo.exe fmt --all`；`cargo.exe clippy -j 1 --workspace --all-targets -- -D warnings`；`cargo.exe test -j 1 -p quartz-ui -- --test-threads=1`（369 项通过）；`cargo.exe test -j 1 -p quartz-i18n -- --test-threads=1`（12 项通过）。新增测试覆盖预览中的自控启用、热键与外部源数据，以及密钥保存勾选的关闭条件和重置；现有消息目录测试校验全部中英文文案及参数。

### 阶段 5 对比图修正

页头与设置组使用同一个滚动容器，左侧保留六项分组索引。默认预览从滚动偏移零开始；自控和数据等场景在布局完成后定位到分组标题，索引保持可见。加载失败预览直接构造失败状态，显示 Critical InfoBar、重试按钮和四行骨架。外部源卡片位于启用开关和全局热键之后；展开箭头向上，收起箭头向下。

外部源信号复选框和密钥保存复选框左对齐，新增面板打开期间禁用卡片中的添加按钮。密钥说明按设计排入正文，并对 `quartz signal --secret-file` 使用等宽字体；来源状态行增加 12 px 钥匙图标。数据预览填入 2026-11-10 至 2026-11-14，删除入口使用标准按钮，确认对话框的危险按钮保留垃圾桶图标。规则编辑器显示完整错误行，首个错误位于第 16 行时保留前 16 行视口。

本轮查看已有对比图，未启动应用或预览、未生成截图。

阶段 5 对比图修正验证通过：使用 Windows Cargo 执行 `cargo.exe fmt --all`、`cargo.exe clippy -j 1 --workspace --all-targets -- -D warnings`、`cargo.exe test -j 1 -p quartz-ui -- --test-threads=1`（371 项通过）以及 `cargo.exe test -j 1 -p quartz-i18n -- --test-threads=1`（12 项通过）。新增回归检查覆盖加载失败预览不保留成功数据，以及第 16 行错误的最小滚动定位。

### 阶段 6a

自控的专注页使用 DashboardPage、链卡片、InfoBar 和两列网格。新建链与裁决使用 360 px Panel，保留开始、预约、即时信号、完成、报告偏离、放弃、编辑和裁决的现有请求入口。新增 11 个自控场景和 13 个裁决场景；预览提供深度工作、晨跑、背单词、预约定义、两条待裁决、判例和活动证据。预约和待裁决样例按 21:03 计算；专注倒计时样例按 21:17 计算，21:40 结束。

链表单分为基本、任务和预约，名称与标志为必填项，时长和层级校验显示在字段下方。裁决先选择结果，再由页脚确认；提交中显示等待指示，证据缺失、原始记录删除、保存失败、已处理和加载失败使用 InfoBar。离开确认与复制情况说明使用对话框。

| 项 | 设计稿 | 实现 | 原因 |
|---|---|---|---|
| 链与预约保存 | 一个保存按钮提交两份定义 | 依次提交链定义和预约定义；第二步失败时保留表单及已创建对象，允许重试 | 核心接口分别接收链和预约定义，没有跨对象事务 |
| 实时情况说明 | 自然语言描述任务经过与已有判例 | 保留现有规则格式、证据字段和判例导出；brief 预览提供设计稿中的文字 | 现有复制内容包含规则格式入口，需保留已有导出行为 |
| 实时事件摘要 | 任务进行到第几分钟、域名、持续时间及宽限期 | 展示当前可用的链名、域名和持续时间 | TODO：将事件摘要所需的任务起点、触发原因及宽限期接入面板模型 |

判例复用次数放在说明行，预约说明包含阶段、时长和预约链编号。链卡片按有效宽度 640 px 切换列数，更多操作使用卡片右上方的浮层。裁决证据使用分类 Chip，范围提供证据说明，机器条件预览样本使用三列排版，表单时长输入提供单位后缀。法槌图标来自图标清单记录的固定版本 Fluent 资源。

已查看已有浅色目标图和深色裁决图，并使用离屏预览检查运行稳定性；未生成截图。浅深色及窄窗口的视觉对比尚待核对。

阶段 6a 验证通过：使用 Windows Cargo 执行 `cargo.exe fmt --all`、`cargo.exe clippy -j 1 --workspace --all-targets -- -D warnings`、`cargo.exe test -j 1 -p quartz-ui -- --test-threads=1`（374 项通过）和 `cargo.exe test -j 1 -p quartz-i18n -- --test-threads=1`（12 项通过）。新增测试覆盖全部 24 个场景名、链与预约定义的关联、待裁决目标与代次一致性，以及四种卡片状态的预览数据。

专注卡片按标题、节点与层级、元数据、四种活动状态、开始浮层和更多菜单拆分构建，各区域返回 `AnyElement`。Windows 调试构建的 `render_focus_cards` 栈帧从 443,856 字节降到 46,432 字节，单张卡片入口为 25,048 字节。原函数在空状态判断前也会分配完整栈帧，与外层渲染调用叠加后耗尽预览主线程的 1 MiB 栈；本次保留该栈大小。

运行检查使用 `cargo.exe build -j 1 -p quartz-ui --example preview --target-dir target/windows` 和 `deno.exe run -A scripts/preview-smoke.ts`。脚本逐一运行 24 个自控和裁决场景，固定使用离屏模式，不生成截图，并检查进程存活 8 秒且标准错误输出为空；24/24 场景均通过。传入场景名可单独复测。

InfoBar 的标题和正文使用同一个 `StyledText` 段落，标题单独设置半粗字重，续行从段落左侧开始。裁决选项的说明在卡片宽度内换行，分类 Chip 按内容宽度显示。复制说明使用自动随内容增高的普通多行文本框，打开时聚焦末尾空行；开始浮层聚焦目标输入框。复制、更多和开始任务使用对应的 Copy、Ellipsis、Play 图标，自控卡片的分钟数使用完整单位。

### 阶段 6b

国策树复用专注页的自控页头和双标签，主操作为“结算…”或“提前结算…”。主内容按 `policy.tsx` 使用 380 px 左栏和国策详情；左栏包含已点亮列表及国策库，显示父节点、今日点亮和检查结果 Chip，选中条为 3 × 16 px。“加入树”保留每日限制，禁用时显示原因。详情显示说明、累计满足天数、子节点数量、点亮日期和最近 14 天的记录。实时数据通过 `policy_history` 增量分页读取；同一天采用最后一次确认结果，历史不完整时将缺失日期显示为无法判断。

结算与新建、编辑国策使用 360 px Panel。结算先逐项选择结果，再确认提交；保留手动、自动、自动建议和提前结算的请求语义。多项结算依次使用前一项返回的状态版本，部分失败后保留选择并跳过已成功提交的项目。熄灭使用居中 Dialog，显示受影响的国策、累计天数和有效期；界面预览在 5 分钟后失效，过期后改为“重新预览”。

自动检查字段从已有的 `policy_check` 规则中选择，选项显示“条目名 · 规则集名称 v版本”，下方只读显示完整规则名和版本。规则树协议新增该规则类型，核心读取和分类与规则页同步支持读取；从国策表单新建检查规则时保留国策草稿，返回自控页后刷新选项。原有国策定义校验及保存接口继续使用。通用 `rules.preview` 仍拒绝 `policy_check` 类型；这类规则可校验和保存，结算建议通过现有 `policy.evaluate` 获取。

新增 `policy`、`policy-not-lit`、`policy-settle`、`policy-settle-early`、`policy-extinguish`、`policy-extinguish-expired`、`policy-form`、`policy-empty` 八个预览场景，并加入 `scripts/preview-smoke.ts`。列表、详情、结算行、表单字段及对话框分开构建，通过 `AnyElement` 连接，保持调试构建的渲染栈帧较小。新增文案提供简体中文与英文。

| 项 | 设计稿或任务要求 | 实现 | 原因及待完成事项 |
|---|---|---|---|
| 冻结、强化与分组 | 任务要求保留这些标记和操作 | 显示点亮状态、父子关系、国策类型和检查方式 | 协议缺少冻结、强化与分组状态及操作；TODO：补齐协议后接入 |
| 编辑与选择根节点 | 设计中的详情没有独立编辑或根节点按钮 | 点击详情标题或国策库名称进入编辑；树节点右键菜单提供编辑、选择父节点和根节点操作 | 保留现有操作入口，同时保持常态布局与设计一致 |
| 说明字数 | 样例固定显示 `19 / 500` | 按说明实际字符数计算，中文样例为 `23 / 500` | 输入变化和中英文切换后保持计数准确 |
| 今日未点亮样例 | `notLit` 复用的静态树仍含“今日点亮”标记 | 该场景隐藏今日点亮标记，启用国策库的“加入树” | 按任务中“今日未点亮”的状态定义展示 |

本阶段仅使用离屏预览检查运行稳定性，没有打开可见窗口或生成截图。浅深色与窄窗口的视觉一致性仍待图像对比验收。

阶段 6b 验证通过：Windows Cargo 执行 `cargo.exe fmt --all`、`cargo.exe clippy -j 1 --workspace --all-targets -- -D warnings`、`cargo.exe test -j 1 -p quartz-ui -- --test-threads=1`（379 项通过）和 `cargo.exe test -j 1 -p quartz-i18n -- --test-threads=1`（12 项通过）。额外执行 `cargo.exe test -j 1 -p quartz --features quartz-ui/preview rules::read::tests -- --test-threads=1`，8 项通过，覆盖国策检查规则的类型读取、名称、规则标识与版本。新增界面测试覆盖八个场景解析、国策树关联和累计天数、五分钟失效边界、结算重试跳过已完成项目，以及逐日历史采用最后一次确认结果。

最终源码使用 `cargo.exe build -j 1 -p quartz-ui --example preview --target-dir target/windows` 构建，再运行 `deno.exe run -A scripts/preview-smoke.ts`；32/32 个场景通过，包括八个国策场景和原有 24 个专注、裁决场景。每个场景均在离屏模式运行 8 秒，标准错误输出为空，没有发生 panic 或栈溢出。`git diff --check` 通过。

预览状态字段、任务样例时钟、专用文案和样例展示按 `preview` 功能开关编译。生产界面使用实际模型数据处理冲突、加载、焦点和时间显示。结算建议 Chip 与树节点共用图标构造，满足建议在文字前显示 Lightbulb，无法判断在文字前显示 Question Circle。

默认功能验证通过：`cargo.exe check -j 1 -p quartz-ui --target-dir target/windows`、`cargo.exe check -j 1 -p quartz-ui --all-targets --target-dir target/windows`、`cargo.exe check -j 1 -p quartz --target-dir target/windows`。三个检查均无编译错误或警告。

### 阶段 7

连接页在无侧栏外壳中居中显示 48 px 单色相位标志、32 px 进度环和连接文案。故障页使用 560 px 卡片、24 px 内边距、48 px 圆形图标底板、20 px Filled 状态图标、状态 Chip、标题、说明及单个强调色主操作；详细信息按钮位于分隔线之后，只有迁移失败默认展开。展开区域使用等宽键值、恢复命令块和复制按钮，保留启动核心、重试、退出与复制动作。没有独立设计的身份校验、握手拒绝、无效响应和界面不可用场景复用该布局及原有文案。InfoBar 错误代码紧跟消息正文，使用等宽 Caption 字体。

原生托盘菜单按“今天 → 自控 → 打开与快速操作 → 状态与退出”排列。今天行包含时长、专注和分心比例，分类摘要缩进显示；首层只显示当前链和可执行动作，其余链放在自控子菜单，当前链带勾选。暂停时使用直接的恢复记录菜单项，隐私与保持计时的活动状态带勾选；打开 Quartz 保留默认项。悬停提示使用两行，包含今天概况和当前活动；自控活动占用第二行，暂停时显示自动恢复时间和今天时长。输出按完整 UTF-16 字符截断，为 Windows 的 128 单元缓冲区保留终止符。

通知标题包含链名；监视器的域名证据按发生分钟、域名和“分 秒”持续时间生成正文，外部源记录使用来源名称和发生分钟。事实在数据库线程读取后随状态发布，已删除的证据不进入通知。通知 XML 继续使用原有激活参数、后台判失败、前台打开与去重行为。新增文案均提供简体中文和英文。

`scripts/preview-smoke.ts` 增加连接、八个设计故障、四个附加故障及 `query-failed`。`core-starting` 是现有 `core-not-running-starting` 场景的别名。托盘相位标志及状态槽继续使用已有 `tray_mark.rs` 实现。

本阶段仅查看已有目标图，不生成截图。运行验证使用离屏预览；不启动可见窗口、真实托盘或系统通知，不访问用户的 Quartz 数据目录。

阶段 7 代码检查通过：Windows Cargo 执行 `cargo.exe fmt --all`、`cargo.exe clippy -j 1 --workspace --all-targets -- -D warnings`、`cargo.exe check -j 1 -p quartz-ui --target-dir target/windows` 和 `cargo.exe check -j 1 -p quartz --target-dir target/windows`。两个检查均使用默认功能。`cargo.exe test -j 1 -p quartz-ui -- --test-threads=1` 的 379 项测试通过，`cargo.exe test -j 1 -p quartz-i18n -- --test-threads=1` 的 12 项测试通过。

核心测试分别执行 `cargo.exe test -j 1 -p quartz <过滤器> -- --test-threads=1`，过滤器为 `toast`、`tray_tooltip`、`tray_summary`、`selfreg_menu`、`summary_menu`、`timed_menu`、`tray::icon::tests` 和 `store::selfreg::notice`，共 42 项通过。测试覆盖通知激活与去重、双语事实文案、两行提示与 UTF-16 长度、菜单顺序与勾选、证据删除和通知时间边界；通知注册与发送使用测试替身，证据读取使用内存数据库。

预览构建与运行通过：`cargo.exe build -j 1 -p quartz-ui --example preview --target-dir target/windows`，随后执行 `deno.exe run -A scripts/preview-smoke.ts`，46/46 个离屏场景通过。每个场景均存活 8 秒且标准错误输出为空，没有 panic 或栈溢出。`git diff --check` 通过。
