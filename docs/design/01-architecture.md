# 01 总体架构

本文记录 Quartz 的进程与线程模型、职责边界、单实例与界面生命周期、crate 依赖规则和核心工程决策；具体常量、CLI 参数细节与内部装配以代码（`crates/quartz/src/`、`crates/quartz-core/src/`、`crates/quartz-data/src/`）为准，资源指标目标见 [08-resources.md](08-resources.md)。

## 1. 进程模型

```text
quartz.exe（windows 子系统，核心与界面共用）
├─ 核心模式（默认，常驻）
│  ├─ 主线程：Win32 消息循环、托盘、WinEvent hook、会话与电源通知
│  ├─ 采集线程：应用身份解析 → 隐私策略 → 计时状态机 → 写入队列
│  ├─ 数据库线程：SQLite 单写者；独立查询通道与只读连接处理读取
│  └─ I/O 线程：tokio current-thread，命名管道服务
└─ 界面模式（`ui` 子命令，默认常驻，可配置）
   └─ GPUI：连接核心 → 无窗口等待或查询与渲染；常驻模式关窗时隐藏并复用窗口，按需模式销毁窗口并退出进程

quartz-host.exe（console 子系统，M5，由浏览器启动，不链接 GPUI）
└─ 浏览器 stdio ⇄ 长度与格式校验 ⇄ 命名管道

quartz-mcp.exe（console 子系统，由 MCP 客户端按需启动，不链接 GPUI）
└─ MCP stdio ⇄ 工具参数校验与字段投影 ⇄ 命名管道（mcp 角色）
```

进程数上限：1 个核心 + 最多 1 个界面进程 + 每个已连接浏览器 profile 1 个 host + 每个客户端启动的 MCP 服务实例 1 个 MCP 进程。核心不拉起 MCP 进程；每个 MCP 实例使用一条核心连接，与其他客户端共用最多 8 个管道槽位。

| 模式 | 负责 | 不做 |
|---|---|---|
| 核心 | 采集、隐私策略、存储、分类与查询、托盘、管道服务、拉起界面 | 不初始化 GPU、字体系统或任何 GPUI 类型 |
| 界面 | 展示、交互、规则编辑、标注；所有数据经管道请求核心 | 不打开数据库，不做分类匹配 |
| host | 字节转发、帧长度与 JSON 结构校验、浏览器身份登记 | 不落盘，不缓冲，不拉起核心 |
| MCP | 受控只读工具、规则校验、按核心下发档位投影字段、提供资源与提示模板 | 不打开数据库，不调用 AI 服务，不执行导入或自控写操作，不拉起核心 |

**单一事实与计算源**：文档提取、分类匹配与聚合只在核心实现一份，避免服务端与前端各算一套导致口径分歧。

## 2. 入口识别

`quartz.exe` 在初始化日志、线程和数据库之前用 `clap` 解析参数（权威定义：`crates/quartz/src/main.rs`）：

| 调用形式 | 模式 | 说明 |
|---|---|---|
| 无子命令（可选 `--autostart`） | 核心 | 启动采集核心；重复启动按单实例规则转发或退出 |
| `ui [--prewarm \| --core-error <code> [--backup-path <路径>...]]` | 界面 | 隐藏子命令，由核心拉起；`--core-error` 展示核心启动致命错误 |
| `dump --date <日> [--format text\|json] [--offline]` | 命令行 | 默认经管道走 `query.facts` 先写临时文件再输出；核心停止时可用 `--offline` 只读直出 |
| `status` | 命令行 | 经管道查询 `core.status` |
| `settings get \| set ...` | 命令行 | 经管道读写语言、区域、常驻与预热设置 |
| `restore-backup <文件> [--yes]` | 命令行 | 核心停止后用迁移备份原子替换生产库（无 `--yes` 仅提示并失败退出） |
| `rules check <文件>...` | 命令行 | 离线校验规则文件及与已安装规则集组成的树（预览与导入在 UI 完成） |
| 独立 `quartz-mcp.exe` | MCP 服务端 | MCP 客户端按需启动，通过 stdio 通信；首次工具调用时连接相邻 `quartz.exe` 的核心 |
| 参数解析失败 | 报错退出 | 退出码 2，不进入核心，防止异常参数误拉起第二个核心 |

**为什么界面必须使用显式 `ui` 子命令**：核心重启或崩溃恢复期间数据目录锁会短暂空出，不能靠“锁是否被占”推断应启动核心还是界面；显式子命令让进程角色仅由调用意图决定，并自然区分普通打开、预热与错误窗口。

**控制台与早期诊断**：`quartz.exe` 为 `windows` 子系统，默认无控制台；仅在帮助/版本/参数错误及用户命令行子命令时调用 `AttachConsole(ATTACH_PARENT_PROCESS)`，核心和界面均不附加。日志初始化前的启动失败同时写入 stderr 与带 64 KiB 上限的 `logs/bootstrap.log`。`quartz-host.exe` 为独立 `console` 子系统入口，不链接 GPUI。

`quartz-dev.exe` 是仅供开发使用的命令行程序，提供 `quartz-dev gen-data` 和 `quartz-dev bench-query`，在独立模拟库生成数据与测量查询，不随发布包交付。

## 3. 单实例

- **跨会话数据目录锁**：核心启动后在打开数据库与管道前，通过 `LockFileEx` 独占数据目录的 `quartz.lock` 并持有至退出，保证同一用户跨 Windows 会话最多只有一个采集核心。
- **同会话快速转发**：核心另持有 `Local\Quartz.<SID>.core` 互斥量；同会话普通重复启动经管道发 `ui.open` 后退出，`--autostart` 重复启动直接退出。另一会话抢占锁失败时，核心以 `other_session` 启动错误窗口并以非零退出。
- **管道防抢注**：首个管道实例带 `FILE_FLAG_FIRST_PIPE_INSTANCE`。
- **界面单实例**：普通界面持有 `Local\Quartz.<SID>.ui` 互斥量，重复启动转发 `ui.open` 后退出；`--core-error` 错误窗口不占用该互斥量，确保已有界面运行时仍可弹出核心启动错误。

## 4. 界面生命周期

界面默认无窗口常驻（`ui.resident.enabled = true`），保留 GPUI 与 D3D 设备以缩短点击托盘到首帧的延迟；关闭常驻后按需启动，并支持托盘悬停预热。资源与首帧延迟目标（含常驻/预热/冷启动三组 P50 测量）见 [08-resources.md](08-resources.md)。

### 4.1 打开

- 左键点击托盘、托盘菜单“打开/设置”与管道 `ui.open` 共用同一打开路径。
- 核心主线程维护界面状态机：`None` → `Starting { intent: Show | Prewarm | Resident }` → `Registered { process, connection, phase: Starting | Prewarming | Hidden | Visible }` → `Closing { process }`，配独立显示意图 `show_requested`。
- 打开请求在 `None` 时用 `CreateProcessW`（直接执行 `current_exe() ui`，不经 shell）启动界面；在已登记且未可见时发 `ui.show`，已可见时发 `ui.activate`（发送前调用 `AllowSetForegroundWindow`）。
- 仅首个已登记连接受核心路由控制；其 `ui.first_frame` 确认后状态转为 `Visible` 并清除显示请求；连接注销转 `Closing` 并等待进程句柄退出后才回到 `None`（期间的新打开请求在旧进程退出后执行一次）。

### 4.2 无窗口常驻与悬停预热

- **常驻模式**：管道就绪（或运行中开启 `ui.resident.enabled`）时，核心拉起 `ui --prewarm` 并登记为无 TTL 的 `Hidden`；关闭常驻时向已隐藏界面发定向 `ui.shutdown`，可见界面在关窗后自行退出。常驻进程意外退出后按冷却期（60 s）在主线程等待队列中重启，不轮询。
- **悬停预热**：仅当常驻关闭、`ui.prewarm.enabled` 为真、电源满足 `ui.prewarm.on_battery`（经 `GetSystemPowerStatus` 判断）且冷却期已过时，托盘悬停触发 `ui --prewarm`；预热进程握手后受短 TTL（8 s）约束，显式打开优先于 TTL，到期无显示请求即发 `ui.shutdown`。

### 4.3 关闭

- 有效常驻开启且连接正常时，常驻界面隐藏并复用同一窗口（发送 `ui.hidden`）而非销毁重建，以避免每窗口渲染器的内存增长；常驻关闭或连接异常时销毁窗口并调用 `cx.quit()` 释放 GPU 设备后退出。
- 已连接的界面在管道断开后直接关闭窗口并退出。用户从托盘“退出 Quartz”时，核心先广播 `ui.shutdown`，再限时排空并关闭管道、结算采集、关闭数据库。

### 4.4 核心不在时的界面

- 界面首次连接失败即展示统一错误界面（07 第 2.5 节），不做后台自动重连。
- 用户点击“启动核心”前，界面先监听内核事件 `Local\Quartz.<SID>.v1.ready`（由核心管道创建监听实例后置位），再直接拉起无参数 `current_exe()`，可取消阻塞等待就绪后连接一次（超时显示可重试错误），全程不轮询管道、不直接读库。

## 5. crate 划分

```text
crates/
├─ quartz          exe 入口；CLI、运行时装配与 Windows 平台适配器
├─ quartz-core     应用运行时、采集与持久化协调、IPC 服务、托盘与通知决策
├─ quartz-data     同步 SQLite 存储、迁移、规则存储与快照查询引擎
├─ quartz-dev      开发工具入口：模拟数据生成与查询基准，不随发布包交付
├─ quartz-host     独立 Native Messaging 主机（M5），不链接 GPUI
├─ quartz-mcp      独立 stdio MCP 服务端：只读工具、规则校验与字段投影
├─ quartz-domain   纯逻辑：采集状态机、区间运算、规则匹配、提取、隐私与自控决策
├─ quartz-schema   纯 serde IPC 请求、响应、事件与共享数据结构
├─ quartz-protocol 消息信封、分帧编解码、操作表、角色授权、握手与稳定错误码
├─ quartz-types    叶子值类型：UUID、事实/应用/窗口实例/时钟段/分类/链 ID、颜色、采集/浏览器/规则/标注等共享枚举
├─ quartz-pipe     共享命名管道客户端、对端进程身份校验、分帧与请求关联
├─ quartz-i18n     翻译资源、语言协商、复数、时长与日期格式化（10）
└─ quartz-ui       GPUI 界面、页面实体与不依赖 GPUI 的交互模型
```

下表列出各 crate 的 `Cargo.toml` 中常规及平台条件 `[dependencies]` 的工作区直接依赖；均在 `scripts/architecture.ts` 的白名单内。守卫还检查构建依赖与测试依赖。

| crate | 依赖的工作区 crate |
|---|---|
| `quartz` | `quartz-core`、`quartz-data`、`quartz-domain`、`quartz-i18n`、`quartz-pipe`、`quartz-protocol`、`quartz-schema`、`quartz-types`、`quartz-ui`（仅 Windows） |
| `quartz-dev` | `quartz-core`、`quartz-data`、`quartz-domain`、`quartz-schema`、`quartz-types` |
| `quartz-core` | `quartz-data`、`quartz-domain`、`quartz-i18n`、`quartz-pipe`、`quartz-protocol`、`quartz-schema`、`quartz-types` |
| `quartz-data` | `quartz-domain`、`quartz-schema`、`quartz-types` |
| `quartz-ui` | `quartz-i18n`、`quartz-pipe`、`quartz-protocol`、`quartz-schema`、`quartz-types` |
| `quartz-host` | `quartz-pipe`、`quartz-protocol`、`quartz-schema` |
| `quartz-mcp` | `quartz-pipe`、`quartz-protocol`、`quartz-schema` |
| `quartz-pipe` | `quartz-protocol`、`quartz-schema` |
| `quartz-protocol` | `quartz-schema` |
| `quartz-schema` | `quartz-types` |
| `quartz-domain` | `quartz-types` |
| `quartz-types` | 无 |
| `quartz-i18n` | `quartz-types` |

`quartz-core` 通过以下公共入口向 `quartz` 和 `quartz-dev` 提供契约。`core`、`persistence`、`selfreg_external` 模块树仅在 crate 内可见；`ipc` 的连接、注册表与 outbox 实现子模块也仅在 crate 内可见。

| 公共入口 | 提供的契约 |
|---|---|
| `runtime` | 核心启动、运行、关闭、主线程接收器和协调器 |
| `ports` | 平台端口、采集投递、应用服务、查询和版本端口及对应错误类型 |
| `contracts` | 主线程命令、协调事件与效果、写入请求与响应、持久化状态、进程标识和查询限制 |
| `capture` | 前台观测与过滤、元数据缓存、时钟与会话采样接口 |
| `presentation` | 托盘绘制与摘要、提示、界面状态机、快速标注和通知决策 |
| `selfreg` | 自控发布、快照与请求端口；`toast` 和 `tray` 子入口提供平台交互契约 |
| `signals` | 外部信号签名、认证、密钥提供接口与来源注册表 |
| `ipc` | 连接运行入口、会话、连接超时、注册表句柄、outbox 句柄和状态命令行客户端 |
| `logging` | 入口日志初始化、日志守卫与启动诊断 |
| `test_support` | 测试数据库、采集夹具、内存端口、内存 IPC 客户端和测试装配通道；由现有 `test-support` feature 启用 |

公共入口逐项重导出消费方需要命名的契约类型，`unnameable_types` 检查公开签名的类型是否可命名。`SelfregPort` 按托盘、热键和通知激活提供类型化提交方法，内部动作与响应枚举保留在 crate 内。消费方的生产代码和测试只通过这些入口访问 `quartz-core`，由架构守卫强制。

`quartz-data` 在根公开 `budget`、`error`、`query`、`rules`、`store` 门面并重导出数据目录类型；`store` 集中重导出存储类型与错误，`schema`、底层行类型与写连接仅在 crate 内可见。调用方直接导入这些契约，crate 根不再通过模块别名桥接其他 crate 的内部路径。

架构边界与依赖规则：

`scripts/architecture.ts` 检查全部依赖种类及平台条件依赖的白名单、源码跨层引用、`quartz-core` 的 Windows API 隔离、UI 模型的 GPUI 隔离、UI 预览隔离、持久化分层、数据层操作名隔离、平台存储隔离、存储写入输入隔离、`quartz-core` 消费方公共入口白名单和 P3 规则。`deno task architecture` 执行检查，`scripts/architecture_test.ts` 验证守卫及真实工作区，纳入 `deno task test`。

| 守卫 | 约束 |
|---|---|
| G1 存储隔离 | 将 `quartz` 纳入存储隔离列表；连同核心、界面、协议、数据结构、领域和值类型层，禁止直接引用数据库驱动，覆盖测试依赖与测试源码 |
| G2 crate 门面 | 禁止 `lib.rs` / `main.rs` 顶层通过公开 `use` 重导出其他 Quartz crate 的模块或通配路径；允许契约类型重导出与普通导入 |
| G3 界面文件大小 | `quartz-ui/src/app/shell/` 与 `quartz-ui/src/model/` 下每个 Rust 文件最多 1200 个物理行，递归覆盖子目录，注释、空行、测试与预览代码均计入 |
| G4 同步数据层 | 禁止 `quartz-data` 的生产依赖引入 `tokio`，查询调度由 `quartz-core` 承担 |
| G5 传输隔离 | `quartz-schema` 禁止依赖 `quartz-protocol`、`tokio`、`tokio-util`、`bytes`、`futures` 和 `futures-util`；`quartz-data` 禁止依赖 `quartz-protocol` |
| G6 持久化分层 | 禁止 `quartz-core/src/persistence/` 的生产模块引用 `crate::core::app` |
| G7 数据层操作名隔离 | 禁止 `quartz-data` 的生产模块包含 `quartz-protocol/src/op.rs` 声明的 IPC 操作名字符串；排除注释和测试模块 |
| G8 平台存储隔离 | 禁止 `quartz/src/platform/` 的生产模块引用 `quartz_data::store`；排除测试模块、测试文件与 `test_support`，平台使用值类型、领域层或核心导出的契约 |
| G9 存储写入输入隔离 | `store/settings`、`store/annotations` 和 `store/data/delete_range` 的写入输入使用存储命令或共享值类型；禁止重新引入对应的 schema 写入请求，保留读取响应投影 |
| G10 界面模型传输隔离 | `quartz-ui/src/model.rs` 与 `quartz-ui/src/model/` 禁止引用 `crate::link` 或通过 `super` 引用 `link`，并禁止为 `crate`、`super`、`self` 根路径设置别名；覆盖测试与预览代码；共享请求值、查询结果和错误类型由 `quartz-ui/src/request.rs` 定义 |
| G11 核心公共入口 | 除 `quartz-core` 自身以外，所有工作区 crate 仅通过上述公共入口引用 `quartz-core`，并禁止为 `quartz_core` 设置 crate 别名；覆盖生产源码、内联测试、独立测试目录和分组导入 |
| P3 核心隔离 | 禁止 `quartz-core/src/core/` 的生产模块引用 `crate::ipc`，排除测试模块 |
| UI 预览隔离 | 显式预览模块之外禁止 `is_preview`、`is_focus_preview`、`is_policy_preview`、`preview_conflict`、`preview_item_failed`，包括受 `preview` feature 门控的代码；自引用测试依赖不得开启 `preview`。模块清单见 07 第 11 节 |

- **纯领域层**：`quartz-domain` 接收外壳传入的时间、配置与信号，以 `decide`、`apply`、`replay` 分离命令决策与事件回放，不依赖 Windows、SQLite 或 GPUI。
- **函数式核心与 I/O 执行分离（sans-IO）**：采集状态机、规则注册表与截止时间调度器在领域层决策；`quartz-core` 执行应用协调和提交顺序，`quartz-data` 执行数据库操作。查询管线在数据库线程使用只读连接，按批调度。
- **存储封装**：生产 SQL 与数据库驱动集中在 `quartz-data`；`quartz`、`quartz-core`、`quartz-ui`、`quartz-protocol`、`quartz-schema`、`quartz-domain` 和 `quartz-types` 禁止直接依赖 `diesel`、`diesel_migrations`、`rusqlite` 或 `libsqlite3-sys`。自控通过 `Store::selfreg()` 取得 `SelfregDb`，由 `immediate` 或 `transaction` 闭包提供 `SelfregTx`，不向调用层暴露 `SqliteConnection`。事件、请求回执与判例规则在同一事务提交，成功后发布内存快照。
- **设置读写边界**：核心接收 `SettingsSetRequest`，经 `settings_patch` 转为仅含持久字段的 `SettingsPatch` 交给 `Store::update_settings`；自控部分使用 `SelfregSettingsPatch`。补丁由 `store/settings/commands.rs` 定义，保留期、语言、时制、每周首日与热键绑定值由 `quartz-types` 定义，`persistence/dispatch/input.rs` 通过 `StoreInput<T>` 的 `From` 实现逐类转换 schema 输入；这些共享值直接按其 serde 定义读写设置 JSON；`store/settings/persisted.rs` 保留布尔默认值、热键组合与链标识的存储适配。设置读取携带系统默认值与准入时读取的自启状态，执行时由 `persistence/settings.rs` 的 `SettingsReadInputs::into_context` 加入热键状态，生成数据层的 `SettingsReadContext`。自启端口及其访问错误定义在 `core/autostart.rs`，界面通知端口定义在 `persistence/ports.rs`，`AutostartFailure` 在核心的 `persistence/diagnostics.rs` 分类并映射协议错误。`Workers::start` 接收 `SettingsPorts`，返回已配置设置读取、自启、通知与完成唤醒的完整端口。
- **注解与删除写入边界**：注解创建、更新、删除接收 `store/annotations/commands.rs` 中的命令，按应用或域名删除接收存储的 `DeleteSubject`；核心在 `persistence/dispatch/input.rs` 转换 schema 请求。`AnnotationId`、`AnnotationCategory`、`AnnotationValues` 与注解文本长度上限位于 `quartz-types`，由 schema 保留原路径重导出。存储中的注解、设置、事实、自控摘要与查询响应继续直接投影为 schema 类型。
- **查询预算**：`quartz-core/src/query_limits.rs` 根据 `quartz_protocol::MAX_FRAME_LEN` 构造 `QUERY_LIMITS: QueryLimits`，预留 256 字节响应信封，并传入响应正文与文档引用的字节预算。`quartz-data/src/budget.rs` 按传入预算测量 JSON 字节数并裁剪响应，查询结果使用 `quartz-schema` 数据类型。
- **数据错误边界**：`quartz-data/src/error.rs` 定义 `DataError` 与 `DataErrorKind`；核心在 `persistence/data_error.rs` 将数据错误与查询错误映射为 `ProtocolError`。
- **浏览器与写入完成错误边界**：浏览器采集端口返回 `AdmitBrowserError`，由 `ipc/browser.rs` 转换为协议错误；数据库写入忙碌及提交后的设置通知失败使用 `CompleteWriteError`，由 `persistence/dispatch.rs` 转换为协议错误。
- **平台注入与条件编译**：`quartz-core`、`quartz-data` 的平台无关模块直接编译；`quartz-ui` 的 `app`、`launch` 与 Windows 错误适配仅在 Windows 编译，模型、格式化、布局等模块在 Windows 或测试构建中编译，公共依赖集中在常规 `[dependencies]`。核心使用的 Win32 调用实现在 `quartz/src/platform/windows/`。bin 装配 `PlatformPorts`，注入区域设置、密钥生成与保护、应用图标提取、自启及浏览器注册等端口；`quartz-core` 不依赖 Windows API crate。平台生产代码通过 `quartz-types`、`quartz-domain` 和 `quartz-core` 的契约传递值；会话编号使用 `quartz-types::WindowsSessionId`，通知证据使用 `quartz-domain::selfreg::notice::Observation`，由存储层读取并经核心传给平台。
- **类型边界**：`ApplicationId`、`WindowInstanceId`、`ClockSegmentId`、`CategoryId`、`CategoryUuid` 统一定义在 `quartz-types`，由领域层与数据结构层按需重导出；序列化仍使用原有整数或字符串。采集、浏览器、规则动作、标注、事实种类、`GapReason` 与 `ExtractionStatus` 等叶子枚举也在 `quartz-types`；规则集键的字符校验、规则格式标识与内置规则集键前缀也由 `quartz-types` 定义，供领域层与界面共用；浏览器扩展 ID 常量与浏览器到扩展 ID 的映射也由该 crate 定义，供数据持久化与 Native Messaging 主机注册共用；需持久化的共享整数枚举由数据层的 `SqlCode<T>` / `SqlOptionalCode<T>` 适配。复合领域结构与线协议结构分别定义，以显式 `From` / `TryFrom` 或字段转换连接。`quartz-protocol/src/op.rs` 的 `operations!` 宏统一生成 `Op`、操作名、操作族与完整角色列表；`client_request.rs` 的 `requests!` 宏统一生成全部 `CoreRequest` 实现，绑定请求、操作、响应与 `INVALIDATES_DAY`；服务端对直接绑定请求的回复使用 `respond::<R: CoreRequest>`，自控端口回复使用 `success_response` 按响应体类型编码。跨层转换不经 JSON 编解码往返。
- **IPC 解码与路由**：`ipc/session/decode.rs` 在握手后检查操作与角色，通过无通配分支的穷尽 `Op` 匹配，一次解码为写入、读取、查询、自控或控制命令；新增操作必须补齐解码处理。`session/body.rs` 处理设置字段授权，并将 `UiOpenRequest` 的可选 toast 转为激活命令；连接层提交命令并等待类型化回复。详见 04 第 5 节。
- **自控服务与聚合**：`Services.summary` 与 `Services.selfreg` 均为必需服务；自控端口独立于写端口，`SelfregPort` 的读写均返回类型化响应；订阅注册表取得类型化快照，经 outbox 的 `watch` 合并推送。`focus.evidence` 在核心汇总裁决证据，`selfreg.page` 返回同一已提交版本的页面快照，续页与帧预算见 04 第 6.4 节。
- **界面隔离**：`quartz` 通过 `quartz-ui` 入口启动界面。`quartz-ui/src/model/` 不引用 GPUI；规则、自控等交互模型更新状态并返回 `Effect`，页面实体执行异步请求与渲染。`AppShell` 持有核心状态快照并管理标题栏与页面协调，`AppEnv` 持有连接、当前逻辑日、区域设置与共享显示配置，`ShellNav` 持有页面、面板选择、布局与专注卡片列数；窗口和共享实体的观察回调更新布局，`Render::render` 读取布局生成视图；跨页变化集中在 `coordination.rs`。各页的 Context、Event 与 host 适配见 07 第 2.6 节。

主要模块职责：

| crate 与模块 | 职责 |
|---|---|
| `quartz::{main, commands}` | CLI 解析、模式分发与命令行适配 |
| `quartz::platform::windows` | `CoreProcess` 处理 Win32 消息与平台适配，将应用事件交给 `Coordinator`，执行 `MainEffect`、`LogicalDayEffect`；`ui_supervisor::UiProcessSupervisor` 管理界面进程启动、登记、等待、预热与常驻期限 |
| `quartz::platform::windows::browser_hosts` | 持有 host 可执行文件名、各浏览器 HKCU 注册表路径及路径解析；向核心的 `NativeHostManager` 注入 host 路径与注册表适配器 |
| `quartz-core::core::app::{runtime, workers}` | 核心装配、线程启停与统一关闭路径 |
| `quartz-core::core::app::coordinator` | 快速标注、托盘审阅、热键、限时策略、通知与托盘优先级输出 `MainEffect`，生成请求 UUID 并决定 toast 激活启动期间的常驻策略；时区、版本与逻辑日刷新输出 `LogicalDayEffect` |
| `quartz-core::core::app::capture_loop` | `CaptureLoop` 推进采集与写入；`browser` 适配已校验的浏览器输入；`schedule::CaptureSchedule` 持有自控监视器与采集/协议截止时间，发布最近定时目标。读取时钟失败使用 `ReadClock` 错误变体 |
| `quartz-core::core::{foreground, sources}` | 前台事件过滤、系统采样时间转换与会话/空闲处理端口；`foreground::ObservedEvent` 定义带时间戳的采集事件，`app` 重导出该契约 |
| `quartz-core::core::autostart` | 自启端口、访问错误与 Run 注册表命令求值；`app::ports` 重导出平台注入契约 |
| `quartz-core::persistence` | 数据库子系统下层：采集写入合批、失败缓冲、过载反馈、写入执行与查询端口；端口契约、自控读契约与 `WriteWaitGuard` 定义在此，不引用 `core::app` |
| `quartz-core::core::app::database` | 数据库线程调度与应用协调；`commit.rs` 驱动提交阶段，`SelfregRuntime` 决定各阶段的自控反应 |
| `quartz-data::store` | schema 迁移、事务存储、只读连接、版本与备份恢复 |
| `quartz-data::store::data` | `info`、`backup`、`compact`、`retention`、`files` 分别处理概况、备份、压缩、标题清理与文件操作；`delete_range` 按前台、可用状态、网页、缺口和标注拆分裁剪，共用 `clipping` |
| `quartz-data::rules::registry` | 规则注册表外壳：单写者事务执行与不可变快照发布（第 6.2 节） |
| `quartz-core::persistence::{query_dispatch, query_runner, version_dispatch}` | `query_dispatch` 接收类型化请求，管理有界查询通道与异步回复；`query_runner` 通过 `ResumableQuery` 统一推进、取消查询并归还只读连接；`version_dispatch` 管理日期订阅与版本摘要发布 |
| `quartz-data::query` | 同步快照读取、类型化 `QueryJob` 状态、切片聚合、版本摘要计算与响应字节裁剪；`FactSweepDriver` 推进事实读取、网页读取与切片，`pipeline/{arena,sweep,aggregate,timeline}` 分别管理索引事实、边界扫描、日聚合与时间轴投影（03 第 5.1 节） |
| `quartz-domain::capture::core` | `CaptureCore` 组合 `availability`、`batch`、`clock`、`foreground`、`gaps`、`monitoring`、`timed_policy`、`web` 子模块，处理采集状态与写入计划 |
| `quartz-domain::rules::evaluate` | `classify`、`compile`、`explain`、`extract`、`fields`、`matching` 分别负责分类、编译、解释、提取、字段与匹配 |
| `quartz-core::ipc` | 会话状态机、授权、订阅注册表、连接 outbox 与 CLI 客户端；`registry::subscriptions::SubscriptionReconciler` 负责订阅准入、日期版本协调与自控推送重试 |

`crates/quartz-protocol/tests/fixtures/browser_contract.json` 是浏览器扩展与 Rust 协议测试共同读取的契约，覆盖规范化常量、请求正文和完整消息字节；扩展测试位于 `extension/src/{protocol,state}_test.js`，Rust 测试位于 `quartz-protocol/tests/browser_contract.rs`。

## 6. 线程模型

核心主流程由以下四类线程执行（具体通道容量与批处理常量见 `quartz-core` 与 `quartz-data`，线程总数预算见 [08-resources.md](08-resources.md)）：

| 线程 | 职责 | 阻塞与隔离规则 |
|---|---|---|
| 主线程 | Win32 消息循环、WinEvent hook、托盘、会话/电源/时钟通知、空闲定时器 | 全部 hook 生命周期在主线程；变化观测才入队，不做磁盘 I/O |
| 采集线程 | 进程身份解析、隐私求值、计时状态机、生成写入命令 | 可调 `OpenProcess` 等慢 API，不访问数据库 |
| 数据库线程 | 持有写连接与只读连接：批量落盘采集与写请求，分批执行只读查询 | 查询按批让出给采集提交；写提交期限与关闭优先于查询 |
| I/O 线程 | tokio current-thread：管道 accept、读写、连接注册表与每连接 outbox | 不访问 SQLite；读取经查询通道，写入经写请求或自控命令通道转数据库线程，满即返回 `busy` |

```text
主线程 ──ObservedEvent──▶ 采集线程 ──WriteCommand──▶ 数据库线程 ◀──Query/Write── I/O 线程
   ▲                          │                              │
   └──── 托盘与 UI 控制命令 ◀──┴─────── StateChanged ─────────┴──▶ I/O 线程（推送）
```

`settings.get` 以 `ReadRequest::SettingsGet` 与分类、数据概况、规则读取/校验、自控查询共用独立的 8 槽查询通道；写通道仅接收写请求。设置从数据库线程的 `ReadOnlyStore` 读取，再合入 `SettingsReadContext` 中的系统区域设置、自启状态与热键注册快照。自启注册表访问经平台端口执行，浏览器注册状态读取后台发布的 `watch` 快照。图标请求按需启动单工作线程，关闭时停止接收并等待该线程退出；日志写入与浏览器注册后台任务也计入资源预算。

快速标注与链切换等平台写操作通过 `CoreRuntime::submit_write` 提交，完成回调向主线程通道发送 `MainCommand::WriteCompleted { kind, succeeded }`，由 `CoreProcess` 交给协调器处理结果。

`UiPort` 投递界面控制工作；`UiCommands` 接收队列命令并合并已提交设置通知。界面命令与工作线程通知共用 `PlatformPorts::wake` 唤醒平台消息循环，主线程再取出待处理工作。

存储与查询白盒测试位于 `quartz-data` 的单元测试和 `src/tests/`，运行时、持久化协调与 IPC 集成测试位于 `quartz-core/src/tests/` 及对应模块测试中；`quartz` 二进制保留平台与入口测试，测试装配通过 `test-support` 提供的契约完成。

**有界通道与过载不变量：**

- 线程间全部使用有界队列，生产端绝不因下游阻塞而卡死主线程或采集。
- 主线程→采集线程队列满时丢弃新事件并置过载标志；采集线程发现后将当前区间结束于最后可信时间，写入不含应用/标题的 `capture_gaps`，恢复后重读前台。
- 采集线程→数据库线程共用有界命令预算（排队、失败缓冲与提交中前缀合计），满时优先合并可替换的确认点，仍满则记录 `capture_gaps`；数据库写入失败期间托盘示警，恢复后优先落盘缺口。
- 采集线程若收到单调时间倒退的观测，以已接受边界作为生效时间，保留原始证据字段。
- 通知主线程队列对状态/托盘/hook 目标按类合并，致命故障占独立优先槽位并停止新观测。

### 6.1 截止时间调度器

M7 将已有纯逻辑调度器泛化为 `DeadlineScheduler<K>`，由 `core::app` 汇总采集与协议的下一期限，主线程只执行一次性定时器：

- 应用 key 为 `CaptureWake` 或 `Selfreg{object,purpose,generation}`。采集状态机继续管理现有内部截止项，将最近期限作为 `CaptureWake`；协议按对象、用途与调度代次注册、替换或取消，旧代次到期消息直接丢弃。
- 只为汇总后的最近期限设置一次性 `SetTimer`，回调先取消再分发；无截止项时不设定时器。到期时取出全部已到期项并交由所属模块处理，处理后重排，不新增协议轮询。
- 限时采集策略与 UTC 截止仍保存在 `timed_policies`，其余已有持久截止保存在 `settings`；协议期限由提交的事件与配置快照重建，不再单独存储。开放式任务或未设硬期限的预约阶段不注册完成或超时期限定时器。
- 启动时处理已过期项并重排未过期项；时钟跳变、休眠恢复、时区或逻辑日设置改变时重算相应期限。协议回放使用事件记录的历史逻辑日边界，当前设置只用于未来期限。
- `core::app::selfreg` 的状态机在数据库线程串行执行，提交后发送监视计划、期限更新、快照与通知；监视挂采集 step 后，宽限期共用调度器。到期仅报告任务到期或预约超时，清零与熄灭仍需用户裁决。

### 6.2 规则注册表的并发模型

规则被采集线程与数据库线程高频并发读取，又会被 UI 修改或内置升级更新，由三种模式协作：

| 模式 | 解决的问题 | 做法 |
|---|---|---|
| Actor（单写者） | 写竞争 | 规则注册表在数据库线程串行处理全部 `RegistryCommand`（`Apply`、`Import`、`Toggle`、`Delete`、`InstallBuiltin`） |
| RCU（读-复制-更新） | 读写竞争 | 生效规则编译为不可变 `Arc<RuleSnapshot>` 存入 `arc-swap`；读者无锁原子加载，单工作单元全程使用同一快照 |
| OCC（乐观并发） | 覆盖丢失 | 修改携带 `base_version`，单写者原子比较，过期返回 `rule_set_stale` |

**sans-IO 执行顺序与不变量：**

```text
RegistryCommand ─▶ RuleRegistry::decide（纯校验、OCC、编译）─▶ Vec<RuleSetWrite>
   ─▶ 外壳单事务落盘（失败直接返回，不改内存）
   ─▶ RuleRegistry::committed ─▶ 新快照、epoch + 1、原子替换、通知采集线程
```

1. **先编译校验、后落盘、再发布**：写库失败绝不污染内存快照；提交后发布前崩溃时，重启以数据库重建快照（数据库为唯一事实来源）。
2. **epoch 与内容哈希分离**：进程内 `epoch` 单调递增，用于采集线程触发 `policy_changed` 边界（`RulesChanged` 通知只作及时唤醒，正确性由 `epoch` 比较保证）；跨查询与版本摘要使用生效规则内容 SHA-256 哈希。
3. **启动容错**：若某个已保存规则集启动编译失败，仅停用该集并在规则集树告警，不阻断其余规则。

`RegistryState` 的规则集和分类引用字段私有；读取通过访问器，变更由其自身方法完成，包括版本校验、规则更新、引用更新和提交时间记录。

### 6.3 数据库提交与查询调度

`database/commit.rs` 的 `CommitEvent` 区分 `CaptureCommitted`、`VersionsChanged` 和 `UserWrite`，由数据库循环在同一线程同步分发。`persistence/dispatch.rs` 集中定义每种用户写入的前置条件、执行、提交变更事实与响应，`user_write.rs` 通过 `DatabaseContext` 调用；`context.rs`、`capture_commit.rs` 与 `maintenance.rs` 协调存储与维护。`WriteWaitGuard` 临时限制写锁等待并在释放时恢复。`WriteCommit` 描述数据删除、事实改写、规则和设置变更；`commit.rs` 驱动发布前、版本发布后、写入发布后和通知后等阶段，负责版本、主线程消息、采集反馈和设置通知。`SelfregRuntime` 在 `selfreg_runtime/commit.rs` 将提交事实和阶段映射为重建、预览作废、监视刷新、自控同步、热键更新及监视候选释放。

- 采集提交先推进自控提交屏障，再发布版本并按元数据变化刷新监视计划，随后发送持久化状态与采集反馈，最后释放已满足屏障的监视候选。
- 用户写入的准入与事务内校验由执行阶段完成。提交后，范围删除先重建自控状态；按写入类型作废预览、发布版本、刷新规则监视与通知采集、发送设置通知并同步自控及热键，完成后发送回复与完成回调。提交后的自控步骤失败时记录错误、清除运行时实例并停用监视证据采集，继续版本发布和后续通知，保留成功回复；下一次自控请求通过 `sync_selfreg` 重新加载持久状态。设置通知失败仍按现有契约返回 `Internal`。用户写入与自控写入共用 `flush_before_write`，逐个提交采集前缀并在事务间检查关闭状态。

调度器先处理关闭、采集提交期限及已就绪写入，再推进在途查询；空闲时使用一处 `select_biased!`，依次等待采集写入、用户写入、版本请求、期限、自控请求与查询。查询通道断开后替换为永不就绪的接收端。新查询输入只在执行器空闲且已归还只读连接时接收；同步读取借用连接前以断言检查这一不变量。

## 7. 依赖选型与工程约定

基础 crate：`windows`、`snafu`、`tokio`、`clap`、`tracing`。其余关键选型：

| 领域 | 选型 | 理由与边界 |
|---|---|---|
| Win32 / 托盘 | `windows`、`tray-icon` | 集中在 `platform::windows`，不混用 `windows-sys` |
| 存储与迁移 | `diesel` + `diesel_migrations` + `libsqlite3-sys(bundled)` | 仅限 `quartz-data` 的存储实现；启动校验 SQLite ≥ 3.51.3 |
| 界面 | `gpui-kit`（固定版本） | 仅限 `quartz-ui` |
| 规则并发与匹配 | `arc-swap`、`regex`（设 `size_limit`/`dfa_size_limit`）、`idna`、ICU4X | 规则快照 RCU、正则内存护栏、跨语言文本与域名规范化 |
| 日期与本地化 | `jiff`、`rust-i18n` | Windows 系统时区 + 内嵌 IANA 历史数据；翻译资源集中在 `quartz-i18n` |

- **文件日志**：独立低开销写线程非阻塞接收记录，无周期唤醒；`core.log` / `ui.log` 按大小滚动（单文件 2 MiB、保留 3 份），panic hook 仅落固定诊断记录（不写 panic 载荷，不写标题/域名/URL，见 06 第 5 节）。
- **发布配置**：`lto = "fat"`、`codegen-units = 1`、`panic = "abort"`（不生成含敏感内存的转储）、`strip = true`。

### 7.1 错误处理

内部统一使用按失败操作命名的 `snafu` 错误枚举并保留下层 `source`（`anyhow` 仅在 `quartz-ui` 的 GPUI 边界出现）；跨进程只传 `quartz-protocol` 稳定错误码，不解析错误文本；错误 `Display` 同样遵守日志隐私约束（不携带标题、域名、URL）。

### 7.2 tokio 使用范围

tokio 用于命名管道、host stdio 异步 I/O、通道回复与快照通知；SQLite 仍由数据库线程同步执行，Win32 消息循环与 GPUI 各自运行。所有 runtime 必须使用 `Builder::new_current_thread()` 并限制小容量 `max_blocking_threads`（核心 2、host 1、界面 1），避免多线程 runtime 突破 08 的线程预算。

## 8. 自启、数据目录与更新

- **开机自启**：写入 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\Quartz`（值 `"<exe 绝对路径>" --autostart`），以注册表为唯一事实源（不存 SQLite）；仅当注册表值存在且与当前可执行文件路径完全一致时视为已开启，启用时覆写旧路径，停用时删除该值（值不存在亦视为成功），可在设置开关。
- **目录分离**：程序目录与数据目录分离；数据目录位于 `%LOCALAPPDATA%\Quartz\`，包含 `quartz.db`、`logs\`、`icons\`、`backups\` 与单实例锁 `quartz.lock`。
- **更新与备份恢复**：从托盘退出后覆盖 exe 再启动（步骤见 [安装说明](../install.md)）。数据库升级、自动迁移前备份与 `quartz restore-backup` 降级恢复见 03 第 7–8 节。
