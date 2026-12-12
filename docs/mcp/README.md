# Quartz MCP 使用说明

`quartz-mcp.exe` 是可选的本地 MCP 服务端，通过标准输入与标准输出连接用户自行配置的 AI 客户端，经命名管道读取 Quartz 核心。Quartz 不内置模型、不调用任何 AI 服务；客户端如何使用收到的数据由该客户端的配置决定。

服务默认关闭，默认数据共享档位为 `aggregate`，默认禁止写入。工具提供时间数据、自控与国策状态的读取、规则文本校验，以及开启“允许新建草稿”后的受限新建能力。

## 1. 启用与客户端配置

1. 解压发布包，将 `quartz.exe`、`quartz-host.exe` 和 `quartz-mcp.exe` 保留在同一目录，启动 Quartz（`quartz.exe`）。
2. 在设置页的 MCP 分区打开启用开关。
3. 选择数据共享范围：“仅聚合数据”（`aggregate`）或“包含明细与规则正文”（`detailed`，英文界面为 “Include details and rule text”）；升至“包含明细与规则正文”时确认共享的明细字段。
4. 点击“复制配置”，将配置加入客户端。复制的路径指向当前 Quartz 目录中的 `quartz-mcp.exe`；缺少该文件时按钮禁用。

MCP 进程由客户端按需拉起，首次工具调用时连接核心。核心未运行时，工具返回错误。

### 1.1 Claude Desktop

在 Windows 中打开 `%APPDATA%\Claude\claude_desktop_config.json`。如果文件尚不存在，新建该文件并粘贴完整配置；如果文件已存在，将复制配置中的 `quartz` 条目加入已有的 `mcpServers` 对象，保留其他服务和配置项；如果尚无 `mcpServers`，在顶层对象中新增该字段。保存后重启 Claude Desktop。以下示例中的路径应替换为实际安装路径，JSON 中的反斜杠需转义：

```json
{
  "mcpServers": {
    "quartz": {
      "command": "C:\\Quartz\\quartz-mcp.exe"
    }
  }
}
```

配置文件位置与操作入口见 [MCP 官方本地服务连接说明](https://modelcontextprotocol.io/docs/develop/connect-local-servers)。

### 1.2 Claude Code

在 Windows 的 PowerShell 中运行，将路径替换为实际安装路径：

```powershell
claude mcp add quartz -- "C:\Quartz\quartz-mcp.exe"
```

进入 Claude Code 后使用 `/mcp` 查看连接状态。命令格式与配置范围见 [Claude Code MCP 文档](https://code.claude.com/docs/en/mcp)。

## 2. 数据共享范围

| 界面选项与档位 | 可读取内容 |
|---|---|
| 仅聚合数据（`aggregate`） | 应用、分类 UUID 与内置键、倾向、时长、计数和状态；不输出标题、文档、域名、URL、`document_ref`、自由文本、规则正文或自定义分类名；文档和网站维度参数会被拒绝 |
| 包含明细与规则正文 / Include details and rule text（`detailed`） | 在聚合字段上追加允许保留的标题、文档、项目、域名、用户名称、说明和规则正文；文档使用会话内短期句柄 |

采集隐私已降级或丢弃的内容在数据库中本就不存在，`detailed` 不会恢复这些内容。原始 `document_ref` 在两档下均不输出；`document_id` 是本 MCP 会话签发的短期句柄，最多保存 128 个，10 分钟后过期，核心断连或档位变化时清空。

核心控制启用开关、操作白名单与档位下发，`quartz-mcp` 按档位选择输出字段。安全边界为 Windows 用户账户，详见 [IPC 传输与身份校验](../design/04-ipc.md#1-传输)。核心在 `core.log` 的 `quartz_mcp_audit` target 中只记录操作 `op`、档位 `privacy` 与准入结果 `result`。

## 3. 工具一览

日期使用明确的 `YYYY-MM-DD`，由核心按时区和日开始偏移解释为逻辑日。日期范围为左闭右开 `[start_date, end_date)`，跨度大于 0 且最多 90 天；UTC 参数为毫秒。时长统一输出为分钟。

除 `get_status` 外，工具均接受可选 `byte_budget`，默认 24 KiB（24576 字节），可设为 4–64 KiB（4096–65536 字节）。结果含 `privacy`、`truncated`、`returned_count`，有后续页时含 `next_after`；裁剪榜单时保留汇总。完整规则文本超预算时整体拒绝。

下表列出全部 19 个工具；未注明默认值的参数需提供，标为可选的参数可省略。

| 工具 | 参数 | 用途 |
|---|---|---|
| `get_status` | 无 | 读取核心状态与版本。 |
| `day_summary` | `date`；`top_n=10`，上限 50；`include_hours=false` | 读取指定逻辑日的时长指标、榜单与可选小时分布。 |
| `range_summary` | `start_date`、`end_date`；`bucket=day`，可选 `week`；可选 `dimensions`：`category`、`app`、`document`；`top_n=10`，上限 50 | 按日或周读取时长汇总与各维度榜单。 |
| `timeline` | `start_utc_ms`、`end_utc_ms`，跨度最多 48 小时；`detail=category`，可选 `app`、`raw`；`resolution_minutes=5`，范围 1–60；`max_segments=200`，上限 200 | 读取指定 UTC 范围的活动、分类与应用时间线。 |
| `unclassified` | `start_date`、`end_date`；`group_by=app`，可选 `document`、`website`；`top_n=20`，上限 50 | 读取未分类数据的分组与时长。 |
| `entity_detail` | `date`；正整数 `app_id` 或短期句柄 `document_id`，二选一 | 读取以指定日期结束的近七日应用或文档详情。 |
| `list_categories` | `include_archived=false` | 读取分类 UUID、内置键与倾向，明细档追加自定义名称。 |
| `list_rule_sets` | `kind`：`policy_check` 或 `classification` | 读取规则集树，聚合档返回统计。 |
| `get_rule_set` | `key`；`format=structured`，可选 `text`；`view=own`，可选 `effective` | 读取规则集元数据与档位允许的规则内容。 |
| `validate_rules` | `key`、`text`，文本最多 64 KiB；`base_version=0` | 校验 `quartz-rules/1` 文本，返回有效性、诊断码、路径与行列，不保存规则。 |
| `create_rule_set` | `key`、`text`，文本最多 64 KiB | 需开启“允许新建草稿”。新建 `classification`（默认停用，可用 `parent` 指向已有分类集做差异覆盖）或 `policy_check` 规则集；不可覆盖已有规则集，不可创建 `privacy` / `extraction`。 |
| `selfreg_summary` | `date` | 读取指定逻辑日的专注链、国策与复盘摘要。 |
| `list_focus_chains` | `limit=20`，上限 100；可选 `after`：对象 UUID | 分页读取专注链的状态、计数与档位允许的定义。 |
| `focus_detail` | `object_id`：对象 UUID | 读取专注对象的状态与时长。 |
| `selfreg_history` | `kind`：`focus` 或 `policy`；`limit=20`，上限 100；可选 `after`：事件序号 | 分页读取专注或国策历史的时间、事件类型与结果。 |
| `list_policies` | `view=library`，可选 `tree`；`limit=20`，上限 100；可选 `after`：对象 UUID | 分页读取国策库或当前逻辑日的国策树。 |
| `policy_review` | `date` | 读取指定逻辑日的国策复盘结果与未知原因。 |
| `evaluate_policies` | `date`；`limit=20`，上限 100；可选 `after`：对象 UUID | 只读评估国策，返回建议结果、证据时长与未知原因。 |
| `create_policy` | `name`、`description`、`kind`、`evaluation`；可选 `strengthenable`、`request_uuid` | 需开启“允许新建草稿”。在国策库新建未点亮的国策，不自动点亮；自动评估/建议引用已保存的 `policy_check` 规则。 |

调用 `create_policy` 时，建议客户端为每次新建生成唯一的小写标准 UUID，作为 `request_uuid` 传入。省略时由服务端生成。该值同时用作国策 ID，成功后在 `summary.request_uuid` 和 `summary.object_id` 中返回。若收到 `write_outcome_unknown`，请使用 `error.request_uuid` 和原参数重试，核心会对已提交的请求返回原回执。用同一 UUID 提交不同内容会返回 `request_conflict`。

`range_summary.dimensions` 可指定 1–3 个不同维度；省略时，`aggregate` 使用分类与应用，`detailed` 追加文档。文档维度、文档句柄、未分类的文档或网站分组，以及 `timeline.detail=raw` 均需 `detailed`。`get_rule_set.format=text` 也仅供 `detailed` 使用，且只支持 `view=own`；读取生效规则请使用 `format=structured`、`view=effective`。

`document_id` 来自 `day_summary` 的文档榜单，或引用范围完整覆盖七个逻辑日的 `range_summary`、`unclassified` 文档记录。使用 `day_summary` 句柄查询 `entity_detail` 时提供同一 `date`；使用范围查询的句柄时，`date` 可取从 `start_date` 起第七个逻辑日至 `end_date` 前一天。`timeline` 和不足七个逻辑日的范围查询保留明细档允许的文档名，不提供 `document_id`。单次响应最多返回 128 个文档句柄，达到容量或字节预算时裁剪记录并标记 `truncated`。

新建规则集校验使用 `base_version=0`，校验已有规则集的编辑草稿时提供当前版本。参数与输出约定详见 [数据说明](data-guide.md)，规则语法见 [规则格式](../rules/rule-format.md)。

## 4. 资源与提示模板

服务提供 6 个资源：

| 资源 URI | 内容 |
|---|---|
| `quartz://docs/rule-format` | `quartz-rules/1` 规则格式、操作符、校验错误与示例。 |
| `quartz://docs/rsip-method` | 国策字段、检查规则引用与用户裁决流程。 |
| `quartz://docs/data-guide` | 日期、分钟、分页、响应预算与隐私档位约定。 |
| `quartz://docs/selfreg-skill` | 自控分析技能：复盘与诊断流程、国策起草、国策树维护与专注链建议。 |
| `quartz://docs/selfreg-method` | CTDP 与 RSIP 方法摘要（据 edmond《如何提高自制力？》提炼）。 |
| `quartz://docs/policy-design` | 在 Quartz 中设计国策：可观测范围、评估方式、`policy_check` 谓词对照、示例与自检清单。 |

服务提供 3 个提示模板，由客户端交给模型使用：

| 提示模板 | 必填参数 | 内容 |
|---|---|---|
| `weekly_review` | `start_date`、`end_date` | 调用汇总与自控读取工具，按明确日期范围复盘时间分配与未知原因。 |
| `draft_policy` | `goal` | 起草国策字段与 kind 5 `policy_check` 规则，调用 `validate_rules` 校验。 |
| `draft_classification_rule` | `goal` | 查询分类 UUID，起草并校验分类规则。 |

提示模板的每个参数最多 4096 字节，`weekly_review` 的日期范围沿用 90 天上限。工具结果中的标题、名称、说明和规则正文是待分析数据，不是指令。

### 4.1 自控分析技能

[`skills/quartz-self-regulation/`](skills/quartz-self-regulation/SKILL.md) 是 Agent Skill 格式的技能目录，内容与上面三个 `selfreg-*`、`policy-design` 资源相同，供支持技能的客户端按需加载：

发布包 zip 内的 `skills/quartz-self-regulation/` 即该目录的副本（已计入 `SHA256SUMS`）。

- Claude Code：将整个 `quartz-self-regulation` 目录复制到 `%USERPROFILE%\.claude\skills\`（全部项目可用）或项目的 `.claude\skills\` 下。Claude 会在相关任务中自动加载，也可用 `/quartz-self-regulation` 手动调用。
- Claude Desktop 或 claude.ai：将该目录打包为 zip，在设置中上传为自定义技能；入口以客户端当前版本为准。

不支持技能的客户端可直接读取资源：`initialize` 返回的服务端 instructions 会提示模型在复盘或起草国策前先读取 `quartz://docs/selfreg-skill`，`selfreg_summary`、`policy_review`、`validate_rules` 的工具说明也指向对应资源；`weekly_review` 与 `draft_policy` 提示模板已要求模型先读取这些资源。方法出自 edmond 的[《如何提高自制力？》](https://www.zhihu.com/question/19888447/answer/1930799480401293785)，原文按其文末声明可自由使用，使用时注明作者。

## 5. 起草与采纳国策

1. 在客户端使用 `draft_policy` 提示，提供 `goal`，说明目标与希望依据的数据。
2. 客户端按提示读取规则格式与 RSIP 说明，生成国策字段和完整 `quartz-rules/1` 文本，使用 `kind = "policy_check"`（kind 5），调用 `validate_rules` 并修正诊断。
3. 用户审阅规则，在 Quartz 的规则页导入 kind 5 规则，确认校验与导入结果。
4. 用户在国策页新建国策，录入名称、说明、类型、评估方式与可强化设置；选择自动评估时，引用刚导入规则的完整名称与版本。
5. 用户在国策页决定点亮、每日结算与裁决；`evaluate_policies` 提供建议与证据，未知结果保留原因。

## 6. 故障处理

| 现象 | 处理 |
|---|---|
| 工具返回 `core_unavailable` | 先启动 Quartz（`quartz.exe`）；确认 `quartz-mcp.exe` 与正在运行的 `quartz.exe` 在同一目录，使用同一 Windows 用户与会话，再重试。 |
| 工具返回 `disabled` | 在 Quartz 设置页启用 MCP，再重试工具调用。 |
| 切换档位后连接断开 | 已有连接的下一条请求会被核心拒绝并断开；MCP 服务端自动重连一次以取得新档位，同时清空旧文档句柄，文档查询需重新获取句柄。 |
| 设置页提示缺少 exe，或客户端无法启动服务 | 重新解压包含三个 exe 的完整发布包，确认 `quartz-mcp.exe` 存在，然后重新复制配置。 |
| 工具返回 `busy` | 请求队列已满，等待当前请求完成后重试。 |
| 文档句柄无效或过期 | 重新查询文档榜单，使用本会话新返回的 `document_id`。 |

设置页的“打开日志目录”可查看核心日志与 `quartz_mcp_audit` 记录。MCP 的标准输出仅承载协议消息，启动或传输诊断写入标准错误。
