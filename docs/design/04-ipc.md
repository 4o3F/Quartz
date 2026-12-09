# 04 IPC 协议

核心是唯一的服务端，界面、CLI、`quartz-host.exe` 与 `quartz-mcp.exe` 均为客户端。请求、响应和事件正文以 `crates/quartz-schema/src/` 为准；消息信封、操作与角色授权、握手请求、错误码、分帧及请求绑定以 `crates/quartz-protocol/src/` 为准；本文记录传输与安全边界、协议不变量、角色权限、已实现操作及 M7 新增接口规范。

## 1. 传输

- **管道名**：`\\.\pipe\Quartz.<当前用户 SID>.v1`。SID 仅用于区分同机不同用户；访问控制依靠 DACL，不依靠管道名。
- **模式与实例**：字节模式、双向，最多 8 个连接槽位；首个实例设置 `FILE_FLAG_FIRST_PIPE_INSTANCE` 防止抢注，所有实例设置 `PIPE_REJECT_REMOTE_CLIENTS`。
- **安全描述符**：`D:P(A;;GA;;;SY)(A;;GA;;;<用户 SID>)`，仅授予 SYSTEM 与当前用户访问权限，不继承默认 DACL。
- **双向身份校验**（实现见 `crates/quartz-pipe/` 与 `crates/quartz/src/platform/windows/ipc/`）：
  - 服务端通过 `GetNamedPipeClientProcessId` 检查对端与核心同用户、同 Windows 会话，且经 `canonicalize` 规范化并忽略大小写序数比较（`CompareStringOrdinal`）后的完整可执行路径等于核心自身的 `current_exe()`（允许 `ui` / `cli`，M7 另允许经逐请求签名鉴权的 `external` 角色）、同目录的 `quartz-host.exe`（仅允许 `browser` 角色）或同目录的 `quartz-mcp.exe`（仅允许 `mcp` 角色）。
  - 客户端通过 `GetNamedPipeServerProcessId` 反向验证服务端同用户、同会话；界面与 CLI 要求路径为自身 `current_exe()`，`quartz-host.exe` 与 `quartz-mcp.exe` 要求路径为各自同目录的 `quartz.exe`，均使用相同的路径规范化与忽略大小写序数比较。
  - 路径或身份查询失败直接关闭连接，日志只记 PID 与失败原因。路径校验用于排除误连；真正的安全边界是 Windows 用户账户。
- **认证隔离**：对端身份校验在核心阻塞线程池中最多占用 1 个线程（为已认证连接的规则读取保留至少 1 个线程），并与完整 `hello` 共用连接后 5 秒期限。

## 2. 分帧

```text
u32 小端（JSON 字节长度） | UTF-8 JSON
```

- **单帧上限**：`MAX_FRAME_LEN = 1 MiB`（`crates/quartz-protocol/src/frame.rs`）。先检查长度头再分配缓冲区；超限时回发 `frame_too_large` 错误帧并断开。
- **短读与半帧**：编解码器处理任意切分；连接断开时丢弃半帧。格式与浏览器 Native Messaging 兼容（Windows 上同为 u32 小端）。
- **错误帧后关闭**：连接级错误帧排入发送后限时（500 ms）写出并刷新（最多占用 1 个临时刷新线程）再调用 `DisconnectNamedPipe` 清理并复用槽位；超时或异常则停用槽位待资源释放后恢复，不影响其余槽位、采集和数据库写入。
- **管线化与背压**：每个连接按帧到达顺序受理请求并并发等待回复，最多 `MAX_IN_FLIGHT_REQUESTS = 64` 个在途待响应请求（`crates/quartz-protocol/src/lib.rs`），超出返回 `busy`。客户端单次发送写入与刷新受 2 秒期限约束，未完成即标记连接失效；已发送完成的请求若等待超时或取消，仅移除在途编号并丢弃迟到响应，连接可继续使用。

## 3. 消息信封与错误

消息分为请求（`t: "req"`，含 `id`/`op`/`body`）、响应（`t: "res"`，含 `id`/`ok` 及 `body` 或 `err`）、进度（`t: "prg"`，含 `id`/`done`/`total`，要求 `done <= total` 且 `total >= 1`）和推送（`t: "evt"`，含 `topic`/`seq`/`body`），定义见 `crates/quartz-protocol/src/envelope.rs`。

**进度帧**：多日查询作业（`query.range`、`query.unclassified`、`query.entity_detail`、`rules.preview`）仅向 `ui` 角色连接发送 `prg` 帧（`cli` 连接永不接收），在作业运行满 250 ms 后按最多每 250 ms（≤ 4 次/秒）上报已完成逻辑日数，且绝不在对应响应之后发出；经连接 outbox 非阻塞投递，发送预算满时直接丢弃（可丢弃，最终响应仍可靠）。客户端收到在途请求 ID 的 `prg` 帧时将该请求的 2 秒响应期限重置为当前时刻 + 2 秒，未知请求 ID 按协议错误处理。

**兼容性与不变量：**

- **未知字段**：响应、推送和信封忽略未知字段以向前兼容；请求体默认拒绝未知字段并返回 `bad_request`。`settings.set` 的顶层及嵌套更新类型均使用 `deny_unknown_fields`，省略字段保持原值；`settings.get` 等空读取请求体仍忽略未知字段。
- **稳定错误码**：核心只发送稳定字符串 `code` 与同级结构化字段；`msg` 仅作可选日志诊断文本，UI/CLI/host 均不得按 `msg` 分支或呈现。客户端将不认识的未来错误码解码为 `Unknown`，核心永不发送 `Unknown`。
- **`id: null` 限制**：仅用于无法取得请求 ID 的连接级错误（`frame_too_large`、JSON 解码失败的 `bad_request`）；客户端收到后记录错误码并结束连接。其余响应必须携带原请求 ID。
- **幂等与并发**：`categories.create` 与 `annotations.create` 由客户端提供规范 UUID，数据库唯一约束去重；`annotations.delete` 删除不存在的 UUID 仍返回成功；规则集写入按 `key` + `base_version` 做乐观并发检查。

已实现错误码（权威定义：`crates/quartz-protocol/src/error.rs`）：

| `code` | 含义 | 结构化字段 |
|---|---|---|
| `bad_request` | 信封、字段、值或范围不符合参数约束 | 无 |
| `unknown_op` | 未识别的操作名 | 无 |
| `handshake_required` | 连接首帧不是 `hello` | 无 |
| `frame_too_large` | 帧字节数超过 1 MiB | 无 |
| `page_too_large` | `query.facts` 单条事实超过 1 MiB 帧上限 | 无 |
| `proto_mismatch` | 客户端与核心协议范围无交集 | `supported: {min, max}`、`core_version` |
| `forbidden` | 当前角色无权执行该操作 | 无 |
| `invalid_range` | 请求的日期或 UTC 时间范围无效/超限 | 无 |
| `stale_document_ref` | 文档引用绑定的查询输入已变化，需重查 | 无 |
| `rule_set_stale` | 规则集 `base_version` 过期 | `key`、`current_version`（u32，不存在/已删为 0） |
| `rule_set_not_found` | 规则集不存在 | `key` |
| `category_not_found` | 目标分类不存在 | 无 |
| `annotation_not_found` | 目标标注不存在 | 无 |
| `rule_set_read_only` | 试图修改内置规则集 | `key` |
| `rule_set_has_children` | 试图删除仍有活跃子集的规则集 | `key` |
| `rule_set_identity` | 已有 `key` 的 `kind` 或 `parent` 不一致 | `key`、`field` |
| `rule_validation_failed` | 规则文本或树未通过校验 | `diagnostics`、`truncated` |
| `version_exhausted` | 持久版本计数达到上限，事务回滚 | 无 |
| `busy` | 核心队列满或暂时过载，稍后重试 | 无 |
| `backup_exists` | 手动备份目标文件已存在，拒绝覆盖 | 无 |
| `internal` | 核心内部错误 | 无 |
| `signal_rejected` | 外部信号鉴权、时间窗或作用域校验未通过 | 无 |
| `signal_rate_limited` | 已鉴权的信号超过来源速率限制 | 无 |
| `request_conflict` | 同 UUID 对应不同业务内容 | 无 |
| `request_deleted` | 请求对应的协议历史已删除 | 无 |
| `version_conflict` | 请求的预期状态版本不匹配 | `expected_version`、`current_version` |
| `selfreg_stale` | 自控状态版本已变化 | `current_version` |
| `selfreg_preview_stale` | 判例或熄灭预览依赖已变化 | 无 |
| `selfreg_disabled` | 自控协议未启用 | 无 |

管道建立前的核心启动致命错误通过 `quartz.exe ui --core-error <code> [--backup-path <路径>...]` 传递给 UI，代码定义在 `crates/quartz-schema/src/startup_error.rs`（`newer_database`、`migration_failed`、`other_session`、`core_start_failed`）。

### 3.1 版本与数值

- 规则修订号（`version`、`base_version`、`parent_version`、`current_version`、`builtin_revision`）与协议/查询语义版本统一为 `u32`；已保存规则版本从 1 开始，0 仅作创建/恢复哨兵。
- 日数据、元数据与统计策略版本计数为 `u64`，SQLite 持久上限为 `i64::MAX`，递增溢出拒绝事务并返回 `version_exhausted`。
- UTC 毫秒、时长与实体主键使用 `i64`；JSON 以无损整数传输。
- 规则集生效哈希为 64 位小写 SHA-256 文本；查询响应的 `versions` 为不透明摘要字符串，仅供一致性比较与文档引用绑定。

## 4. 握手

`Connection::browser_hello` 处理浏览器握手中的登记与接受响应，`run_session` 负责会话循环。握手请求与角色载荷校验见 `crates/quartz-protocol/src/handshake.rs`；版本范围、UI 状态与响应数据结构见 `crates/quartz-schema/src/handshake.rs`。

- 连接后 5 秒内第一帧必须是 `hello`，否则断开；握手完成后重复发送 `hello` 返回 `bad_request` 且保持连接。
- 双方各声明闭区间 `proto: {min, max}`（`min <= max`），协商取交集中的最高版本；无交集则返回 `proto_mismatch`（附核心 `supported` 与 `core_version`）并断开。当前协议版本为 1，与数据库 schema 版本独立演进。
- 成功响应返回协商后的 `proto`、`core_version` 及核心每次启动重新生成的 `instance_id`。`mcp` 角色成功握手时还返回当前 `mcp_privacy`（`aggregate | detailed`）；其他角色省略此字段。
- 协议只传稳定键、编码、数字与原始数据，不传翻译后的展示句（见 10 第 3 节）。UI 握手携带 `ui.state`（`starting | prewarming | visible`）用于生命周期登记，握手后订阅 `state` 取得当前 `logical_date`。

## 5. 角色与权限

角色在 `hello` 中声明。`crates/quartz-protocol/src/op.rs` 的 `operations!` 宏从同一声明生成 `Op`、操作名、操作族和完整角色列表，`role.rs` 按该操作的角色列表授权。未知操作先返回 `unknown_op`，再做权限检查。

| 角色 | 允许的操作 |
|---|---|
| `ui` | 全部已实现操作：`hello`、`subscribe`/`unsubscribe`、`core.*`、`ui.*`、`app.icon`、`query.*`、`rule_sets.*`、`rules.*`、`rules_text.*`、`categories.*`、`annotations.*`、`settings.*`、`tracking.*`、`privacy_mode.*`、`data.*`、`browser_hosts.*`；M7 增加 `selfreg.page`、`focus.*`、`policy.*`、签名 `signal.*` 与外部源管理 |
| `cli` | `hello`、`core.status`、`ui.open`、`query.*`、`settings.get`、`settings.set`、`rule_sets.tree`、`rule_sets.get`、`rules_text.validate`、`rules_text.export`；M7 增加 `selfreg.page`、专注与国策读取、专注预约/即时信号/开始/报告/判失败（第 6.4、6.5 节） |
| `browser` | `hello`、`browser.state` |
| `external`（M7） | `hello` 仅握手；业务操作只放行 `signal.start`、`signal.reserve`、`signal.immediate`、`signal.report`、`signal.policy_evidence`、`signal.heartbeat`，每次均校验签名及作用域 |
| `mcp` | `hello`、`core.status`、`query.day`、`query.range`、`query.timeline`、`query.unclassified`、`query.entity_detail`、`categories.list`、`rule_sets.tree`、`rule_sets.get`、`rules_text.validate`、`rules_text.export`、`selfreg.page`、`focus.chains`、`focus.get`、`focus.evidence`、`focus.history`、`policy.library`、`policy.tree`、`policy.history`、`policy.review`、`policy.evaluate` |

`browser` 角色只接受同目录 `quartz-host.exe` 的连接，帧上限 256 KiB，握手 `hello` 须带 `browser {browser, profile_instance_id}`（见 05-browser.md）。M7 的 `selfreg.page`、`focus.*`、`policy.*` 与 `selfreg` 主题不向 `browser` 开放。`external` 业务权限为信号种类与对象作用域的交集，不能调用裁决、清零、熄灭或源管理；用户裁决入口只接受 `ui` 或明确列入白名单的 `cli` 操作。

`mcp` 角色只接受同目录 `quartz-mcp.exe` 的连接，`hello` 无角色专属载荷，操作按上表逐项授权。`mcp.enabled` 默认关闭；关闭时握手返回 `forbidden` 并断开。握手后每条 MCP 请求在准入前重新检查当前设置，关闭后下一条请求返回 `forbidden` 并断开；隐私档与握手时下发的档位不同时同样返回 `forbidden` 并断开，客户端重连后取得新档位。订阅与取消订阅仅允许 `ui`。

`settings.get` 与 `settings.set` 响应包含 `mcp: {enabled, privacy}`。`settings.set` 的 `mcp` 补丁只允许 `ui` 提交，CLI 提交该字段返回 `forbidden`；授权按字段存在性检查，对象、数组形式及字段值解码失败时均生效。补丁省略的字段保持原值，未知字段和显式 `null` 返回 `bad_request`。核心启动时读取 MCP 设置，每次设置事务提交成功后、回复前发布当前值，连接准入读取已发布的设置。

MCP 握手及后续请求在准入时通过 `quartz_mcp_audit` target 向核心现有 `core.log` 写一行 INFO 审计，记录 `op`、当前 `privacy` 和 `result`（`admitted | forbidden`）。该 target 固定为 INFO 级别，审计不记录请求正文或参数。

M7 的 `quartz signal` 适配器使用 `external` 角色，仍通过当前用户、会话和可执行文件路径校验；脚本与第三方检测器通过该适配器接入，不放宽现有进程身份边界。普通用户 CLI 操作继续使用 `cli` 角色。

### 5.1 一次解码与类型化路由

握手后的请求由 `quartz-core/src/ipc/session/decode.rs` 统一处理：先识别操作并检查角色，再通过穷尽的 `Op` 匹配分派到查询、规则与分类、自控、设置与控制等解码函数，将请求体解码为 `Action` 携带的 `WriteRequest`、`ReadRequest`、`QueryRequest`、规则请求、`IpcCall` 或控制命令。连接层将已解码命令提交到相应端口；持久化和自控路由按命令变体执行，回复由请求关联的响应类型编码。外部信号先解码签名信封，内层正文保留原始文本供后续验签与业务解析（第 6.7 节）。

`session/body.rs` 分别处理设置字段授权与界面打开命令：

- `settings.set`：只要解码结果包含 `selfreg` 字段，非 `ui` 角色即返回 `forbidden`，先于字段值校验；`null`、错误类型及 Serde 接受的按字段顺序排列的数组输入均遵守同一授权规则。UI 的无效值返回 `bad_request`，省略字段保持原值。
- `ui.open`：`UiOpenRequest` 声明可选 `toast`，`UiOpenBody` 包装该请求；未带 `toast` 时提交 `UiCommand::Open`；带合法 toast 字符串时解析为 `Activation`，提交 `IpcCall::Toast`。toast 为 `null`、类型错误、内容无效或同时带额外字段时返回 `bad_request`。

## 6. 消息清单

请求与响应正文以 `crates/quartz-schema/src/`（`query.rs`、`rules.rs`、`categories.rs`、`annotations.rs`、`settings.rs`、`timed.rs`、`data.rs`、`status.rs`、`facts.rs`、`browser.rs`、`selfreg/` 等）为准；操作名与请求响应绑定分别见 `crates/quartz-protocol/src/op.rs` 和 `client_request.rs`；后者通过 `requests!` 统一生成全部 `CoreRequest` 实现，并由 `INVALIDATES_DAY` 声明成功写入后的日查询失效。

### 6.1 核心与界面控制

| op | 方向 | 用途 |
|---|---|---|
| `core.status` | 请求 | 读取主线程不可变快照（不查 SQLite）：记录状态、停止原因、数据库状态、实例与版本 |
| `ui.open` | 请求（UI/CLI） | 按托盘“打开”路径显示或激活界面，入主线程队列后返回接受 |
| `ui.first_frame` | 请求（UI） | 主窗口首帧渲染完成时上报，将登记状态置为可见并清除显示请求 |
| `ui.hidden` | 请求（UI） | 常驻开启且最后窗口关闭时上报，将登记状态转为无 TTL 的 `Hidden` |
| `ui.show` | `control` 推送 | 通知启动/预热/隐藏中的已登记 UI 创建并显示主窗口 |
| `ui.activate` | `control` 推送 | 通知已可见 UI 还原最小化窗口并请求前台激活 |
| `ui.shutdown` | `control` 推送 | 退出 Quartz 时广播；预热 TTL 到期或关闭常驻时定向发送 |
| `browser.state` | 请求（`browser`） | 上报当前浏览器窗口与活动标签状态，经校验入采集队列后返回接受 |

UI 通过 `app.icon { app_id }` 请求已展示应用的 32 px RGBA PNG。响应 `{ png: [字节, ...] }` 使用 JSON 字节数组；无法取得图标时返回 `{ png: null }`。仅 `ui` 角色可调用，队列满时返回 `busy`。路径查询、磁盘缓存和 Shell 提取在独立的单工作线程上执行，连接继续处理其他请求。

### 6.2 查询

**通用不变量：**

- **单响应 + 上限 + 截断**：除 `query.facts` 外，所有查询在只读 WAL 快照上分批计算（批间让出给采集写入）并以单帧返回结果。各列表受协议显式上限约束；核心通过 `QueryLimits` 传入扣除信封预留空间后的正文预算，数据查询层在超预算时截断最长列表并置 `truncated: true`（截断列表不影响汇总指标 `metrics` / `hours` / 桶 `active_ms`）。
- **时区与逻辑日**：统一使用核心当前系统时区与 `day.start_offset_min`；日期范围上限 366 个逻辑日（`query.segment_detail` 上限 48 小时）。版本摘要覆盖查询/引用范围内全部输入版本及 `QUERY_SEMANTICS_VERSION`。
- **`query.facts` 位置游标**：仅原始事实导出使用简单位置游标分页（请求带 `after` 位置键与 `limit`，默认 500、上限 2,000；遇 1 MiB 帧上限提前截页并返回 `next_after`；单条超限返回 `page_too_large`），不绑定版本摘要。
- **不透明 `document_ref`**：`query.day`、`query.timeline`、`query.range`、`query.segment_detail`、`query.unclassified` 返回的文档引用绑定可见文档身份、`reference_range` 与输入版本摘要；客户端只保存、比较并原样回传给 `query.entity_detail`，依赖变化时返回 `stale_document_ref`。

| op | 用途 |
|---|---|
| `query.facts` | 按位置游标分页读取日历日原始事实（供 `quartz dump` 与诊断） |
| `query.day` | 返回单逻辑日指标、小时分类堆叠、应用/文档/网站（`websites`）排行及 7 日 `reference_range` |
| `query.timeline` | 按 `category`/`app`/`raw` 细节与 `ms_per_pixel` 合并规则返回 UTC 范围时间轴片段 |
| `query.range` | 按天/周分桶及 `category`/`app`/`document` 维度返回日期范围聚合 |
| `query.segment_detail` | 返回选定 UTC 范围（≤48 h）裁剪后未像素合并的明细区间（可按应用/窗口实例过滤） |
| `query.entity_detail` | 返回 `app` 或 `document` 截至指定逻辑日的 7 日趋势、Top 标题、生效分类规则与提取来源 |
| `query.unclassified` | 按 `app`、`website` 或 `document` 汇总日期范围内未分类活跃时长与最多 5 个样本范围（支持搜索）；`website` 只列真实域名，跨浏览器合并 |
| `query.annotations` | 返回与 UTC 范围相交的已保存标注完整实体（不裁剪、含重叠 `note` 与 `dismissed_away`） |
| `query.pending_away` | 返回单逻辑日内未标注且 ≥15 分钟的连续 `idle` 片段 |

### 6.3 规则、标注与设置

| op | 用途 |
|---|---|
| `rule_sets.tree` | 返回指定 `kind` 的规则集树、生效版本哈希、增改停计数及树告警 |
| `rule_sets.get` | 读取单个活跃规则集的自身条目（`own`）或所属根树的生效条目（`effective`） |
| `rule_sets.edit` | 带 `base_version` 原子创建/恢复（0）或编辑用户规则集（`quartz-rules/1` 文本） |
| `rule_sets.set_enabled` | 带 `base_version` 启停用户规则集及其整个子树 |
| `rule_sets.delete` | 带 `base_version` 软删除无活跃子级的用户规则集（保留历史版本） |
| `rules.preview` | 在 1–7 个逻辑日只读快照上预览规则变更草稿的命中、有效贡献、文档/隐私变化与脱敏样本（仅 UI） |
| `rules_text.validate` | 在已安装树与分类目录中上下文校验规则文本，不写入；已安装内置 key 允许只读校验 |
| `rules_text.import` | 带 `base_version` 导入规范 `quartz-rules/1` 规则文本（与 `rule_sets.edit` 共用语义） |
| `rules_text.export` | 单帧导出指定活跃规则集的规范 `quartz-rules/1` 文本（分类写 UUID） |
| `categories.list` | 按层级前序列出分类（可选含归档） |
| `categories.create` | 客户端带 UUID 幂等新建用户分类 |
| `categories.update` | 按 UUID 整体更新分类名称、颜色、倾向或父级（内置分类 `name: null` 恢复默认名） |
| `categories.archive` | 非破坏性归档或恢复分类（保留历史与引用，不提供删除） |
| `categories.reorder` | 原子更新同一父级下子分类的完整顺序 |
| `annotations.create` | 事务内批量幂等创建标注，按类型执行同类型裁剪（见 03 第 5.1 节） |
| `annotations.update` | 事务内按 UUID 整体更新标注（`kind` 创建后固定，省略可选字段即清空） |
| `annotations.delete` | 按 UUID 批量删除标注（不存在亦成功，不恢复既往裁剪） |
| `settings.get` | 读取已保存与已解析生效的界面/区域/常驻/预热设置、标题保留期（`title_retention`），以及实时读取注册表得到的开机自启状态 |
| `settings.set` | 部分更新界面设置、标题保留期（`forever`/`30d`/`90d`/`365d`，拒绝 `null`；变更提交后立即触发一次清理）或开机自启注册表项（省略字段保持原值，顶层与嵌套更新拒绝未知字段，提交后刷新托盘与 `state`） |
| `tracking.pause` | 设置暂停采集至未来指定 UTC 毫秒（经采集队列接纳，状态由 `state` 观察） |
| `tracking.resume` | 立即取消暂停 |
| `tracking.keep_alive` | 设置保持计时并抑制空闲至未来指定 UTC 毫秒 |
| `privacy_mode.set` | 启停限时全局隐私模式（`private_window` 组合，触发 `policy_changed`） |
| `data.info` | 返回主库路径、主库与 `-wal` 总字节数、日志/备份目录路径及按最新优先排序的迁移/手动备份列表（仅 UI） |
| `data.backup` | 以 `VACUUM INTO` 写出不覆盖的 `backups\manual-<UTC yyyymmddThhmmssZ>.db` 并返回该备份条目（仅 UI） |
| `data.compact` | 在写连接执行 `VACUUM` 与 `PRAGMA wal_checkpoint(TRUNCATE)`，返回整理前后字节数（仅 UI） |
| `data.delete_range` | 按半开逻辑日期范围 `[start_date, end_date)` 原子删除并裁剪事实、清理无引用字典与截断 WAL，返回已删前台时长与更新后版本摘要（仅 UI） |
| `browser_hosts.status` | 读取 Chrome、Edge、Firefox 的 Native Messaging 注册状态（`registered` / `needs_repair` / `host_missing`）与实时连接状态（仅 UI，见 05 第 2.1 节） |

**规则文本上限与校验**：响应预算 `MAX_RULE_RESPONSE_BYTES` 定义在 `quartz-protocol`，由核心传入数据层。单规则集导入/导出文本上限 192 KiB（`MAX_RULE_TEXT_BYTES`），保证 JSON 编码后稳妥落入 1 MiB 帧上限；校验诊断最多 100 条且 ≤200 KiB，超限时置 `truncated: true`。

规则树请求与响应的 `kind` 使用 `quartz-schema::rules::AuthoredRuleKind`，包含 `classification`、`extraction`、`privacy` 和 `policy_check`；完整的 `quartz-types::RuleKind` 另含由裁决追加的 `precedent`。

**数据维护前提与耗时**：`data.delete_range` 要求 `start_date < end_date <= 当前逻辑日`（仅允许已结束的完整逻辑日，不可删除今天或未来）且跨度 ≤ 366 天（`RANGE_MAX_DAYS`），不满足返回 `bad_request`；`data.*` 在数据库写线程串行执行，`data.compact` 与大范围 `data.delete_range` 在大库上可能阻塞其他写入数秒（采集写入队列会缓冲并按忙重试，不丢数据）。历史隐私清理留待以后；M5 浏览器扩展协议见 [05-browser.md](05-browser.md)。

### 6.4 自控专注（M7）

服务端将自控读取、专注、国策、外部信号、预览、评估及 toast 转交统一为 `Action::Selfreg { id, call }`，连接层仅持有 `PendingReply::Selfreg`。`session/decode.rs` 构造类型化 `IpcCall`，`ipc/selfreg/routing.rs` 将其提交到 `SelfregPort`；`reply.rs` 通过 `PendingCall` 等待类型化回复，并用 `respond::<R: CoreRequest>` 包装响应。

所有协议写请求携带 `request_uuid` 和预期状态版本；创建使用创建哨兵版本。成功回执返回请求 UUID、事件序号与新版本；状态冲突返回 `selfreg_stale`。相同请求重试返回原回执，同 UUID 异业务内容返回 `request_conflict`。读取按对象与事件游标分页，遵守单帧预算；禁用协议时返回 `selfreg_disabled`。

| op | 角色 | 请求与响应 |
|---|---|---|
| `focus.chains`、`focus.get`、`focus.history` | UI/CLI | 筛选、链 UUID 或事件游标；返回定义、当前代次与状态、分组完成度或历史页 |
| `selfreg.page` | UI/CLI | 逻辑日及两类历史的可选游标 `after` / `policy_after`；返回活跃链、国策树与库、当日复盘及专注/国策历史首页 |
| `focus.evidence` | UI/CLI | 按疑似事件引用、通知 UUID 或待裁决列表首项选择目标；返回对象状态、版本、待裁决项与聚合证据 |
| `focus.create`、`focus.update`、`focus.archive` | UI | 定义包含标志说明、任务规格、可观测性、单元类型、分组及预约阶段；返回提交回执 |
| `focus.reserve`、`focus.immediate` | UI/CLI | 链 UUID、阶段及预约参数；返回回执 |
| `focus.start` | UI/CLI | 链 UUID、目标声明与单元类型；固定时长与开放式任务均按定义校验，历史不完整时开启新代次须用户显式确认 |
| `focus.complete` | UI | 进行中任务引用；按任务定义校验完成条件，返回回执 |
| `focus.abandon` | UI | 进行中任务引用；返回放弃回执 |
| `focus.report` | UI/CLI | 任务或预约引用、用户说明与可选证据范围；返回待裁决事件引用 |
| `focus.judge_fail` | UI/CLI | 疑似事件、链代次及预期状态版本；返回裁决与对应链清零回执 |
| `focus.preview_allow` | UI | 疑似事件、文字判例或已有判例引用、可选机器条件；返回文字确认内容、30 天机器放行预览及版本绑定令牌 |
| `focus.judge_allow` | UI | 文字判例、可选机器条件与确认令牌；裁决和可选规则追加同事务提交 |

`selfreg.page` 在同一只读事务和已提交自控快照上组装各部分，响应共用同一 `version`。链与国策库返回完整活跃集合；两类历史各按默认 100 条读取，再按 1 MiB 单帧预算缩短，保留 `next`，后续分别用 `focus.history`、`policy.history` 继续。历史被缩为空页时，`next` 为请求游标（初始游标为 0）；非历史内容已超过帧预算时返回 `page_too_large`。

`focus.evidence` 返回 `{ loaded: null }` 表示目标已处理或已无待裁决项；无效对象返回 `bad_request`。核心汇总事实 ID 范围的时长、来源及 `deleted` / `incomplete` 标记，并通过片段详情查询补全应用、标题、文档、分类与域名，遵守相同隐私规则。补全过程限定跨度 48 小时，并沿用片段详情的条数与帧预算；事实范围不完整、片段详情截断或超过跨度时保留时长并标记不完整，机器条件字段保持缺省。UI 使用该响应呈现证据和选择判例范围。

待裁决项 `FocusPendingSuspect` 的序列化字段顺序为 `target`、`evidence`、`at`、可选 `summary`；`summary` 缺省时省略。该顺序由 `crates/quartz-protocol/tests/wire_snapshots.rs` 中的直接序列化断言固定。

任务时长由定义与预约参数决定；短任务通过自定义类型或独立链表达。预览覆盖当前链、当前代次已保留的任务，缺失事实单列；仅文字判例也必须确认适用范围，添加机器条件才生成放行片段。依赖变化返回 `selfreg_preview_stale`。

新增判例文字最多 2000 个 Unicode 字符，同一条链当前代次的判例文字累计最多 256 KiB（按 UTF-8 字节计），`focus.preview_allow` 和 `focus.judge_allow` 超限均返回 `bad_request`。

### 6.5 国策（M7）

| op | 角色 | 请求与响应 |
|---|---|---|
| `policy.library`、`policy.tree`、`policy.history`、`policy.review` | UI/CLI | 对象、逻辑日期或游标；返回国策库、当前树、事件页或每日复盘 |
| `policy.create`、`policy.update`、`policy.archive` | UI | 定义、父节点、评估方式、kind 5 检查引用；返回回执 |
| `policy.light` | UI | 当日满足说明与目标父节点；校验每天最多新增一个，返回点亮回执 |
| `policy.preview_extinguish` | UI | 国策与状态版本；返回级联子树清单和确认令牌 |
| `policy.extinguish` | UI | 用户确认及令牌；同事务追加递归熄灭事件 |
| `policy.evaluate` | UI/CLI | 指定逻辑日；分批返回满足、未满足或未知的建议与证据 |
| `policy.settle` | UI | 指定逻辑日及用户确认结果；历史不完整时保留未知项并由用户确认当日结果，单国策单日只结算一次，返回回执 |

自动检查或外部“未满足”证据不会调用 `policy.extinguish`。结算记录逻辑日边界与输入版本，历史回放不受随后时区设置影响。

### 6.6 外部源与信号（M7）

信号来源统一为用户、热键、托盘、CLI、监视器或 `external(source_id)`，来源由核心根据入口设置。外部信号对象字段为获授权链或国策 UUID；心跳无对象。外部源注册、修改与删除不属于 `external` 权限。

| op | 角色 | 请求与响应 |
|---|---|---|
| `signal.sources.list` | UI | 返回源 ID、名称、作用域、速率、启停、密钥代次与最近活动，不返回密钥或密文 |
| `signal.sources.create` | UI | 名称、信号种类与对象作用域、速率；返回 `source_id` 与仅本次可读取的随机密钥 |
| `signal.sources.update` | UI | 源 ID、预期密钥代次、名称/启停/作用域/速率；返回更新状态 |
| `signal.sources.rotate` | UI | 源 ID 与预期代次；返回新代次与仅本次可读取的新密钥，旧凭据立即失效 |
| `signal.sources.delete` | UI | 源 ID 与预期代次；删除凭据和配置，历史引用按 03 第 2.10 节置空 |
| `signal.start` | UI/external | 触发对象链的任务标志，可带获准的任务参数；返回回执 |
| `signal.reserve`、`signal.immediate` | UI/external | 预约或即时信号，按对象定义校验阶段及参数；返回回执 |
| `signal.report` | UI/external | 任务或预约阶段、结构化证据；返回待裁决引用 |
| `signal.policy_evidence` | UI/external | 国策、逻辑日或锚点、满足/未满足建议及证据；返回证据回执 |
| `signal.heartbeat` | UI/external | 来源活动报告；只更新最近活动，不进行周期探测 |

源管理写入同样使用请求 UUID 幂等；创建和轮换的重试回执只返回源 ID、代次与提交结果，不重复返回明文密钥，未保存密钥时由用户再次轮换。源管理权限不能通过修改 `Signal.source` 获得。外部接口不提供任务完成、用户裁决、链清零或国策熄灭操作。证据字段约束见 06 第 6.1 节。

### 6.7 外部信号签名规范（M7）

M7 使用命名管道；未来 HTTP 适配器复用下列签名输入，不改变鉴权、作用域与幂等语义。

| 字段 | 规范 |
|---|---|
| `source_id` | 注册返回的稳定源 UUID；与被签名正文中的源 ID 一致 |
| `timestamp` | 规范十进制 Unix 秒，无前导零或正号；与核心接收时间相差最多 300 秒，含边界 |
| `request_uuid` | 规范 UUID；与正文中的请求 UUID 一致，进入 `protocol_requests` 幂等表 |
| `method` | 固定大写 `POST`；命名管道使用相同逻辑方法 |
| `path` | 由操作唯一映射，如 `signal.start` 对应 `/signal/start`；不接受查询参数、别名路径或重定向 |
| `body` | UTF-8 JSON 正文原始字节，包含 `source_id/request_uuid/kind/object/at/evidence` 及允许的业务参数；`at` 为业务发生的 UTC 毫秒，独立于鉴权时间 |
| `signature` | HMAC-SHA256 结果编码为 64 个小写十六进制字符（32 字节） |

待签名内容依次为方法、换行、路径、换行、时间戳十进制文本、换行、正文原始字节；分隔符为单个 LF，无额外尾换行。方法和路径使用上述固定 ASCII 文本。签名覆盖的正文同时绑定源 ID、请求 UUID、对象、信号种类、业务时间与证据。

命名管道请求的 body 封装包含 `source_id/timestamp/request_uuid/body/signature`，其中内层 `body` 为保留正文原始文本的 JSON 字符串；验证正文与外层标识一致、`kind` 与操作一致后才解析业务信号，不重新序列化正文验签。未来 HTTP 适配器直接使用收到的原始正文，不将转发地址或代理头作为信任来源。

处理顺序为：帧与正文上限 → 时间窗及签名校验 → 当前启停、种类与对象作用域 → 按源速率限制 → 幂等及业务处理。签名比较使用常量时间比较。未知源、停用或删除的源、无效签名、过期时间戳与越权请求统一返回 `signal_rejected`，响应正文不包含源是否存在、名称或状态；源管理仅 UI 可读。鉴权成功后限速返回 `signal_rate_limited`，同 UUID 异内容返回 `request_conflict`，已删除历史返回 `request_deleted`。

每次重试仍须通过当前鉴权和时间窗，可换用新鉴权时间戳重新签名相同业务正文；业务摘要不含签名及鉴权时间。相同请求只执行一次，重复心跳也不重复更新时间。轮换后旧密钥签名失效；来源或作用域变化后不以旧回执绕过权限。

验签密钥使用 Windows DPAPI（CurrentUser）加密后存入 `external_sources.secret_protected` BLOB，数据库不存明文。HMAC-SHA256 使用解密后的原始密钥，解密失败统一返回 `signal_rejected`。密钥仅创建或轮换时展示一次；轮换以事务替换密文、提升密钥代次并记录轮换时间，旧凭据立即失效。密钥不进入日志、源列表、普通设置读取或诊断导出。

HTTP webhook 监听器留待以后，默认关闭、默认仅绑定 `127.0.0.1`；局域网绑定需用户显式确认与风险提示，签名校验始终强制，局域网接入还须使用 HTTPS。监听器只把请求转换为同一 `signal.*` 调用，不做出站请求；纳入构建和启用前更新 06 隐私审计与 08 资源预算。

## 7. 订阅

`subscribe` 与 `unsubscribe` 接受 `{topics}` 并返回 `{}`（权威定义：`crates/quartz-schema/src/topic.rs`）；非法主题返回 `bad_request`。

| `topic` | 推送内容 | 节流与合并 |
|---|---|---|
| `state` | 已清洗的前台状态、记录/停止原因、限时策略、逻辑日期、语言与区域设置、`ui_resident` | 订阅后立即推快照；此后每连接 ≥250 ms，仅保留最新值 |
| `day:<YYYY-MM-DD>` | 指定逻辑日的数据版本摘要 `{date, versions}` | 订阅后立即推快照；此后每日期 ≥5 s，仅保留最新值 |
| `control` | `body.op` 指定的界面生命周期控制事件 | 不节流、不合并；对已握手 `ui` 连接隐式发送 |
| `selfreg`（M7，仅 UI） | 协议启停、状态版本、多链与国策摘要、待裁决及逻辑日结算状态；无密钥或证据原文 | 订阅后立即推完整快照；此后每连接 ≥250 ms，仅保留最新值，不推秒级倒计时 |

`crates/quartz-core/src/ipc/registry/subscriptions.rs` 的 `SubscriptionReconciler` 处理订阅准入、日期版本协调与自控推送重试。

**慢客户端与 Outbox 不变量**（实现见 `crates/quartz-core/src/ipc/outbox.rs`、`registry.rs`）：

- **发送预算**：每个连接固定 1 MiB 总发送预算（含 4 字节帧头、排队帧与正在写出的帧）。
- **可靠与可覆盖分离**：请求响应与 `control` 共用 FIFO 可靠队列，入队前预留预算；可靠消息超出预算时直接断开该慢连接。`state`、M7 的 `selfreg` 与每个已订阅 `day:` 各自使用未编码的最新值槽，新值覆盖旧值；仅在可靠队列为空时编码发送，并按实际写入完成时刻起算 250 ms / 5 s 间隔，避免恢复后突发补发。
- **隔离保证**：连接注册表扇出仅做非阻塞投递，慢客户端绝不阻塞采集线程、数据库线程或其他连接；无订阅者时不构造推送载荷。
- **顺序与轻量**：`subscribe` 的 `{}` 响应先于首个快照写出；客户端根据 `state` 的区间起点自行推算已持续时长，核心不发秒级推送。

M7 的 `selfreg` 快照在协议事务提交后发布，携带核心实例 ID 与单调状态版本；缺失详情由 `focus.*`、`policy.*` 读取补齐。新会话重新订阅时取得当前完整快照，协议不要求重放每条推送。倒计时由截止 UTC 推算，托盘仅悬停时计算。

## 8. 连接恢复

- 正常连接期间不发送心跳。
- UI 首次连接失败后展示错误界面等待用户显式重试或启动核心；已连接后的管道断开触发 UI 关闭退出，不做静默自动重连（见 01 第 4 节）。
- M5 的 `quartz-host.exe` 连接失败即回报 `core_offline` 并退出，由浏览器扩展退避重连（见 05 第 1.3 节）。

## 9. 测试

线协议快照位于 `quartz-protocol/tests/`，信封、授权与分帧测试位于该 crate 的对应模块，正文数据类型的模块测试位于 `quartz-schema/src/`；会话、自控路由与回复适配测试位于 `quartz-core/src/ipc/`，跨运行时集成测试位于 `quartz-core/src/tests/`。

- **分帧编解码**：边界长度（0 与 1 MiB）、超限拒绝不预分配、短读与半帧、非 UTF-8、深层嵌套 JSON。
- **身份与权限**：非 Quartz 可执行文件、跨用户/跨会话连接被拒；`cli` 调用非白名单写操作返回 `forbidden`；未知操作先于权限返回 `unknown_op`。
- **类型化分支**：设置测试覆盖对象与数组输入的自控授权，以及无效值的错误优先级；`ui.open` 测试覆盖普通打开、toast 转交、额外字段和无效激活参数。
- **幂等与并发**：UUID 创建提交后断线重试不重复；`rule_sets.*` 过期 `base_version` 返回 `rule_set_stale`。
- **慢客户端隔离**：单一连接停止读取时发送预算不超过 1 MiB，可靠消息溢出后仅断开该连接，采集写入与其他连接响应不受影响。

- **M7 外部信号**：签名字段逐项篡改、时间窗边界、重复 UUID、轮换及停用、跨对象作用域、限速、错误响应一致；外部源调用裁决、源管理与订阅均拒绝；源管理回执不重复展示密钥。
