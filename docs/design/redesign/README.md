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
| `src/quartz/shell.tsx` | 标题栏、侧边栏、三种页面模板、右侧面板、设置分组 | `app/shell/{mod,nav,side_panel,shell_context,page_lifecycle,coordination}.rs`、`app/widgets/layout.rs`、`quartz-ui/src/layout.rs` |
| `src/quartz/charts.tsx` | 分类条、图例、排行条、堆叠柱、折线、迷你柱、时间轴 | `app/shell/charts.rs`、`app/shell/pages/today/{charts,timeline,ranking}.rs`、`app/shell/pages/week/view.rs` |
| `src/quartz/brand.tsx` | 相位标志几何、托盘图标状态位 | 图标资源生成与 `platform/windows/tray/variants.rs` |
| `src/quartz/pages/*.tsx` | 每页每个状态 | `app/shell/pages/{today,week,rules,categories,selfreg,settings}/` 对应页面及 `model/` 交互模型 |
| `src/quartz/docs/notes.tsx` | 设计说明：核心规则、每页主操作、偏离原需求之处、新文案、可访问性 | 本文“设计规则” |
| `src/quartz/data.ts` | 样例数据 | `app/preview.rs` 预览场景 |

页面间的日期、自控快照、规则变更与导航协调集中在 `app/shell/coordination.rs`，共享配置和导航状态分别由 `AppEnv`、`ShellNav` 持有。设置、规则编辑与标注编辑模型位于 `model/{settings,rule_editor,annotation_editor}/`，按拥有的子状态拆分；业务格式化位于 `format/{categories,rules,selfreg,settings,today}.rs`，通用格式化保留在 `Formatter`。结构细节见 [07 第 2.6 节](../07-ui.md#26-页面实体与交互模型)。

## 设计规则（摘自设计说明）

1. **一个“选中”语言**：侧边栏、子页标签、分段控件、列表行、树节点都用 3 × 16 px 强调色指示条表示选中。强调色只用于主按钮、选中、进度、链接，不用于数据。
2. **一个主操作**：每张卡片、面板、页头最多一个强调色按钮；其余依次降级为普通按钮（最多 1 个）和“更多”菜单。不可用的动作隐藏，或在菜单里禁用并附原因。
3. **图表不进卡片**：图表直接画在内容层；只有列表、表单和可操作对象放卡片。
4. **一个提示条**：加载失败、保存失败、冲突、暂停、历史缺失、待裁决入口都用 InfoBar，只按严重程度换图标与底色。
5. **不打分**：统计只给数值；红色只用于数据错误和系统故障。
6. **宽度靠测量**：列数、是否并排、是否只留图标，都按“内容宽度 ÷ 文字缩放”决定，不写死断点。
7. **时间不跳动**：剩余时间写明“打开页面时计算”；不做秒级倒计时和循环动画。
8. **Logo 在界面内和托盘里都用双色**（墨色加紫晶）；界面内用预渲染 PNG，托盘由 `tray_mark.rs` 绘制。

## 实施计划与状态

| 阶段 | 范围 | 完成标准 | 状态 |
|---|---|---|---|
| 0 | 归档设计稿、截图脚本与计划 | 设计稿可构建并截图 | 已完成，`6d85bcf` |
| 1 | 相位标志、exe 图标与托盘双状态位 | 品牌资源接入，托盘按主题与 DPI 绘制 | 已完成，`e0a68ce` |
| 2 | 2a 令牌、基础组件与画廊；2b 外壳、三种页面模板与统一面板 | 240/48 导航、360 面板、有效宽度布局与组件状态接入 | 已完成，2a `b74a743`，2b `14351cf` |
| 3 | 今天、本周、详情与标注 | 概览、时间轴、小时柱、周图与标注各状态接入 | 已完成，3a `931a187`，3b `78a56db` |
| 4 | 分类与规则 | 树与详情、编辑、导入、分类和未分类队列接入 | 已完成，`9e06553` |
| 5 | 设置 | 分组、保存失败、热键、外部源、密钥与数据确认接入 | 已完成，`ea0a2c4` |
| 6 | 专注与复盘、裁决、国策树 | 24 个专注／裁决与 8 个国策状态接入 | 已完成，6a `d07c68d`，6b `a68fe5c` |
| 7 | 连接与故障、托盘菜单、提示和通知 | 系统界面与双语事实文案接入 | 已完成，`c6e3899` |
| 8 | 文档、死代码、翻译与图标清理 | 文档匹配实现，清理后编译、测试与离屏运行通过 | 已完成，收尾提交 |

阶段 1–7 均已通过离屏预览逐状态对照浅色设计图，并在提交前修正。阶段 8 仅更新文档与删除未使用内容，不改变视觉；本次不生成截图。

启动故障详情按设计顺序显示实际退出码、失败迁移的起止版本、数据库版本与支持版本、冲突会话编号，并纳入“复制详细信息”。数据库兼容性依据 Diesel 迁移记录判断，因此版本行使用实际迁移标识，并补充 SQLite `user_version`；会话守卫提供编号，缺少名称时仅显示编号。诊断字段为可选字段，旧消息仍可读取。

裁决面板从现有待裁决查询读取任务所处分钟、触发对象、观察时长和链的宽限期，按设计生成中文或英文事件摘要。任务分钟依据观察起点或信号自带时间计算，第一分钟为 1；域名和前台观察时长截至事件报告时刻，并限制在当前任务内；外部源使用其报告的持续时间。缺少句子所需字段时保留原有链名、域名与时长文案。离屏预览与实时面板共用句式格式化函数。

## 预览场景

场景定义与解析位于 `crates/quartz-ui/src/app/preview.rs`。完整页面结构见 [07 界面](../07-ui.md)，组件目录见 [11 设计系统](../11-design-system.md)。

| 范围 | 预览入口 |
|---|---|
| 组件与模板 | `components`、`templates` |
| 今天与标注 | `today`、`today-*`、`annotation-editor` 等加载、空、暂停、选择、归类、详情与编辑状态 |
| 本周 | `week`、`week-loading`、`week-empty`、`week-error` |
| 规则与分类 | `rules`、`rule-editor`、`rule-editor-preview`、`rule-import`、`rules-conflict`、`rules-load-failed`、`rules-detail-failed`、`rules-categories`、`rules-category-edit`、`unclassified`、`progress` |
| 设置 | `settings`、`settings-saving`、`settings-item-failed`、`settings-shorten-confirm`、`settings-selfreg`、`settings-hotkey-recording`、`settings-hotkey-failed`、`settings-add-source`、`settings-source-secret`、`settings-data`、`settings-delete-confirm`、`settings-load-failed` |
| 专注与裁决 | `selfreg`、`selfreg-*` 与 `ruling-*`，共 24 个场景 |
| 国策 | `policy`、`policy-strengthen`、`policy-frozen`、`policy-group`、`policy-group-over`、`policy-group-create`、`policy-not-lit`、`policy-settle`、`policy-settle-early`、`policy-extinguish`、`policy-extinguish-expired`、`policy-form`、`policy-empty` |
| 连接与故障 | `connecting`、`core-starting`、八个设计故障、身份／握手／响应／界面附加故障，以及 `query-failed` |

`QUARTZ_PREVIEW_SCROLL_Y=<逻辑像素>` 设置初始纵向滚动位置，默认 0；它作用于主内容、组件和模板预览，超出范围时由滚动容器限制。其他参数支持主题、语言、窗口尺寸、文字缩放、Mica 回退与高对比度。

## 实现偏离

| 项 | 设计稿 | 实现 | 原因及待完成事项 |
|---|---|---|---|
| exe 图标 | 任务栏、开始菜单用无底板标志（按浅深主题切换 altform） | `quartz.ico` 用带底板的主图标（墨底双色） | 经典 Win32 exe 只有一套图标资源，不能按主题切换；墨底在浅、深任务栏上都可读。无底板资源留到有 MSIX 包时再出 |
| 16–32 px 位图 | 在像素网格上手工微调 | 由同一几何超采样抗锯齿生成（ico 由 `brand-export.mjs` 经 Chromium 渲染；托盘由 `tray_mark.rs` 运行时按系统小图标尺寸渲染） | 托盘要按 DPI 与任务栏主题动态生成；通道宽度仍按光学尺寸 1.8 / 1.2 / 0.8 |
| 数据库恢复命令 | `quartz db restore --from`，没有替换风险说明 | 保留现有可执行的 `quartz restore-backup --yes` 命令及恢复警告 | 继续使用当前命令行接口，并保留恢复会替换数据库的操作条件 |
| 托盘中的放弃与切换链 | 提供“放弃本次任务…”及切换热键链 | 有活动任务时显示放弃入口，原生确认后以 tray 来源提交 session_abandoned；“切换热键链”列出可用链并勾选已配置的链，选择通过 settings.set 保存 selfreg.hotkey_chain，同步设置与全局热键 | 已补齐；放弃请求沿用 UUID 幂等处理和版本检查，无活动任务时隐藏入口 |
| 通知后续动作 | “查看并判允许…”预选允许；判失败成功后发送静默重置通知 | 正文打开裁决面板且不预选，允许按钮通过独立激活参数预选“判允许”；任何来源成功提交 ChainReset 后发送“链名 已清零 / 下次从 #1 开始，第 N 代。”静默通知，保留通知启用检查与去重 | 未接入窗口对具体裁决项的前台聚焦状态，通知启用时始终发送重置通知 |
| 通知证据缺失 | 示例包含域名、发生分钟与持续时间 | 证据可用时读取实际域名或外部源名称；缺失时描述事件发生时的任务时长，或使用概括文案 | 删除的证据、非域名监视条件和已结束任务可能没有完整的事实字段 |
| 设置分组索引 | 整页滚动，左侧 180 px 分组索引使用 CSS sticky | 页头与设置组共同滚动，左侧索引随滚动偏移保持可见。有效宽度不足 720 px 时，索引改为顶部下拉菜单 | GPUI 没有 CSS sticky 定位，使用布局完成后的分组锚点定位，并补偿索引的滚动偏移 |
| 设置日期输入 | 可编辑的日期 Input | 等宽日期按钮打开现有日历，保留昨天上限、范围校验与每周首日设置 | 继续复用已实现的日期选择行为 |
| 设置保存失败详情 | 开机自启行显示注册表写入被拒绝 | 预览展示设计文案；实时请求在对应行显示通用保存失败 | 核心以 `internal` 返回自动启动和存储失败，响应没有注册表错误原因 |
| 设置版本与许可证 | 关于显示样例版本 0.9.2 | 实时及预览使用构建版本和核心响应，并增加 MIT / Apache-2.0 许可证行 | 保留当前版本信息，并完成本阶段要求的许可证行 |
| 应用图标 | 今天与未分类队列使用应用图标 | 时间轴泳道、排行、详情及未分类应用行按需显示真实应用图标；加载中或提取失败时显示原字形，预览保留占位图标 | 已补齐；`app.icon` 由独立的单工作线程读取应用路径、提取并缓存 32 px RGBA PNG，按路径与文件修改时间失效，磁盘缓存上限 16 MiB／2048 项，界面按应用 ID 复用会话内解码图片 |
| Today 暂停恢复时间 | 暂停提示显示自动恢复时间 | 预览显示 15:30；实时状态显示暂停期间不记录的说明 | 当前状态快照没有暂停到期时间，不能向实时用户显示预览时间 |
| 详情更多操作 | 创建隐私规则、删除相关数据 | 更多菜单打开隐私规则草稿，预填所选片段的应用或域名条件；确认后仅删除该对象在片段时间范围内的记录，并标记相关证据已删除 | 已补齐；数据删除仅允许已结束的逻辑日，其他日期显示禁用原因 |
| Today 预览汇总 | 概览、排行、逐段时间轴分别使用 `data.ts` 中的样例数组 | 预览分别提供汇总值和逐段值；实时页面继续使用核心查询结果 | 设计样例的总计与逐段相加结果不同，例如概览为 447 分钟，活动片段合计为 404 分钟 |
| Week 预览汇总 | 分类时长与专注、分心占比分别使用 `data.ts` 的样例值 | 预览单独提供两组值，分类顺序与设计一致；实时页面按核心分类汇总计算占比 | 设计中的占比与分类时长相加后计算的结果不同 |
| Week 纵轴 | 时长图上限 10 小时，标出 0、4、8 小时 | 预览使用相同刻度；实时数据超过 10 小时时，继续按已有模型扩展纵轴 | 保留长时间活动数据的完整显示 |
| 分类排序 | 拖动对象行的把手排序 | 从悬停把手拖动同级分类，行间显示插入线；放下后通过 `categories.reorder` 一次事务保存完整顺序；“更多”菜单保留上移、下移 | 已补齐；归档分类保持原位置，跨父级拖放和不完整目录不提交 |
| 规则文本格式 | 示例使用 `[ruleset]`、`name` 等展示字段 | 编辑与导入继续使用核心接受的 `format`、`[set]`、`id`、`label` 字段，保留 TOML 行号和诊断标记 | 必须让显示的文本可直接校验、预览、保存和导入，因此示例行数与设计稿有差异 |
| 停用条目条件 | 停用条目显示原条件 | 核心读取停用条目时，从基础定义和最近的父级覆盖补入条件快照；详情显示可读条件及“停用 · 由本规则集” | 已补齐；目标已删除时保留目标缺失状态 |
| 未分类计算中 | 进度条下持续显示部分结果 | 进度事件携带已完成天数、总天数及累计时长前 500 行；界面同时显示进度、说明和部分列表，完成后替换为最终结果；预览使用相同状态路径 | 已补齐；复用逐日聚合结果，进度快照按 250 毫秒节流并遵守单帧大小限制 |
| Rules 错误码 | 展示 `core_unavailable`、`ruleset_read_failed` | InfoBar 显示实际请求错误码，如 `connection_error`、`invalid_response` | 保留核心与连接层现有诊断信息 |
| 链与预约保存 | 一个保存按钮提交两份定义 | 保存链通过 `focus.save_chain` 在同一事务内创建或更新链与预约；取消已有预约也在该事务中归档；单个请求 UUID 对应同一回执 | 已补齐；任一对象校验失败时全部回滚 |
| 实时情况说明 | 自然语言描述任务经过与已有判例 | 保留现有规则格式、证据字段和判例导出；brief 预览提供设计稿中的文字 | 现有复制内容包含规则格式入口，需保留已有导出行为 |
| 冻结、强化与分组 | 任务要求保留这些标记和操作 | 已接入强化、冻结、国策组容错、成员失败与重新点亮及组熄灭预览 | 无 |
| 编辑与选择根节点 | 设计中的详情没有独立编辑或根节点按钮 | 点击详情标题或国策库名称进入编辑；树节点右键菜单提供编辑、选择父节点和根节点操作 | 保留现有操作入口，同时保持常态布局与设计一致 |
| 说明字数 | 样例固定显示 `19 / 500` | 按说明实际字符数计算，中文样例为 `23 / 500` | 输入变化和中英文切换后保持计数准确 |
| 今日未点亮样例 | `notLit` 复用的静态树仍含“今日点亮”标记 | 该场景隐藏今日点亮标记，启用国策库的“加入树” | 按任务中“今日未点亮”的状态定义展示 |
| 时间轴多范围标注 | 可添加多个不相交范围后提交 | 一次编辑并保存一个范围 | 当前标注编辑模型只处理单个范围 |

## 验证

当前实现使用 Windows Cargo 执行以下检查，核心测试按修改模块筛选，并采用单线程运行：

```bash
cargo.exe fmt --all
cargo.exe clippy -j 1 --workspace --all-targets -- -D warnings
cargo.exe check -j 1 -p quartz-ui --target-dir target/windows
cargo.exe check -j 1 -p quartz --target-dir target/windows
cargo.exe test -j 1 -p quartz-ui -- --test-threads=1
cargo.exe test -j 1 -p quartz-i18n -- --test-threads=1
cargo.exe test -j 1 -p quartz-protocol -- --test-threads=1
cargo.exe test -p quartz-core app_icons --target-dir target/windows -- --test-threads=1
cargo.exe test -p quartz app_icon --target-dir target/windows -- --test-threads=1
cargo.exe test -j 1 -p quartz-data store::tests -- --test-threads=1
cargo.exe test -j 1 -p quartz-data store::raw::tests -- --test-threads=1
cargo.exe test -j 1 -p quartz-data store::selfreg::notice::tests -- --test-threads=1
cargo.exe test -j 1 -p quartz-core ipc::selfreg::tests -- --test-threads=1
cargo.exe test -j 1 -p quartz platform::windows::instance::tests -- --test-threads=1
cargo.exe test -j 1 -p quartz conflicting_session_reaches_the_startup_report -- --test-threads=1
cargo.exe test -j 1 -p quartz toast_embedding_startup_failure_reports_without_launching_error_ui -- --test-threads=1
cargo.exe test -j 1 -p quartz startup_diagnostics_round_trip_through_the_ui_command_line -- --test-threads=1
cargo.exe test -j 1 -p quartz parses_every_command_and_key_flags -- --test-threads=1
cargo.exe test -j 1 -p quartz invalid_arguments_fail_with_exit_code_two -- --test-threads=1
cargo.exe test -j 1 -p quartz help_and_version_are_structured_clap_results -- --test-threads=1
cargo.exe build -j 1 -p quartz-ui --example preview --target-dir target/windows
deno.exe run -A scripts/preview-smoke.ts
deno.exe run -A scripts/preview-smoke.ts today today-details today-app-details today-websites today-hover today-full-day unclassified
```

默认功能编译与 Clippy 无警告，391 项界面测试、12 项翻译测试、71 项协议测试及 7 项应用图标核心定向测试通过。图标测试覆盖独立只读连接、路径与修改时间缓存键、缓存命中和失效、最近访问清理、损坏缓存修复、合成 RGBA 图片的 PNG 往返、真实 Shell 提取，以及假提取器的 IPC 往返和请求并发；界面测试覆盖加载中及无图标时的字形回退。预览构建、51 个默认离屏场景及 7 个今天与未分类相关场景通过，`git diff --check` 通过。`scripts/preview-smoke.ts` 默认检查 51 个离屏场景，每个运行八秒并检查存活及标准错误；可传入场景名定向运行。离屏预览使用模拟数据，不打开可见窗口，不访问用户 Quartz 数据目录。

死代码核查使用 `cargo.exe rustc -j 1 -p quartz-ui --lib --target-dir target/windows -- -W dead_code -W unused`，并检索 `pub(crate)` 项、图标宏和翻译键的调用。阶段 8 删除未调用的 `Link::policy_archive`、未读取的 `PoliciesPage::review` 和两处过期的模块级死代码警告压制；删除 115 个无引用翻译键（两种语言共 464 行），旧 Tag／Minus 图标的 6 个 SVG（18 行）、清单条目（42 行）及注册与测试引用（3 行）。Rust 源码共删除 10 行，清理合计删除 534 行。动态翻译键、预览与测试使用的组件保留。
