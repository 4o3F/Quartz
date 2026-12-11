# 在 Quartz 中设计国策

本文把 [方法摘要](method.md) 中的国策设计原则对应到 Quartz 的字段、规则与工具。Quartz 的国策机制说明见 MCP 资源 `quartz://docs/rsip-method`，规则语法见 `quartz://docs/rule-format`。

## 1. Quartz 能看到什么

Quartz 只记录**这台 Windows 电脑**：前台应用、窗口标题、网页域名、空闲、锁屏，以及分类和倾向（`focus`、`neutral`、`distraction`）。它看不到手机、洗澡、洗碗、睡眠本身。

- 原文的多数例子针对手机或线下行为，在 Quartz 中只能**手动评估**（`manual`），由用户每晚结算。
- 电脑上可观测的行为可以写成 kind 5 `policy_check` 规则，交给自动评估或自动建议。
- “睡眠”在电脑数据中只能间接近似为“当天末次活跃时刻”。说明草稿时写明这是代理指标。

## 2. 国策字段

| 字段 | 取值与约束 | 设计要点 |
|---|---|---|
| `name` | 非空 | 简短、有画面感，可沿用原文风格（“先发制人”“电子宵禁”） |
| `description` | 非空 | 写清**触发条件 + 具体动作或禁止项 + 判定口径**，不写空泛指标 |
| `kind` | `passive`（被动）/ `semi_passive`（半被动）/ `active`（主动） | 优先被动、半被动；主动型只在有明确触发条件时少量使用 |
| `evaluation` | `manual` / `automatic_suggestion`（带 `check`）/ `automatic`（带 `check`） | 见第 3 节；`check` 是 kind 5 规则的 `full_name` 与 `version`（版本 ≥ 1） |
| `strengthenable` | 可选，1–200 个字符 | 写“每升一级的具体要求”，如“每级把起床时间与宵禁时间各提前 15 分钟” |

Quartz 的国策树规则：

- 每个逻辑日最多点亮一个节点。熄灭时连带熄灭子树，熄灭的国策回到国策库，累计天数保留。
- 国策组有容错数 k（0 ≤ k < 成员数）。
- 冻结即水密隔舱：按逻辑日期闭区间冻结，解冻日必须重新满足。
- 可强化国策的等级为 +N：N > 0 时未满足只退回 +0、保持点亮；N = 0 时未满足按普通国策熄灭。

点亮、结算、裁决、冻结、强化都由用户在 Quartz 国策页完成。

## 3. 选择评估方式

| 情况 | 建议 |
|---|---|
| 行为发生在电脑之外，或电脑数据只能部分反映 | `manual` |
| 电脑上可观测，但分类可能有误、或有合理例外 | `automatic_suggestion`：Quartz 给出建议与证据，用户确认（默认推荐） |
| 电脑上可观测、口径明确、分类已可靠，用户明确想要全自动结算 | `automatic` |

起草检查规则前，先用 `unclassified` 看未分类时长。未分类比例高时，基于 `category` 或 `category.tendency` 的检查会偏松：先按 SKILL.md 第 1 步补分类（`list_categories` + `validate_rules` 起草 classification 规则），或在草稿中说明风险。

## 4. `policy_check` 谓词对照

| 谓词 | 含义 | 典型国策 |
|---|---|---|
| `duration_limit`（`start`、`end`、`max_duration_ms`） | 时间窗内命中条件的活跃时长不超过上限；窗口可跨午夜 | 电子宵禁、工作时段娱乐上限 |
| `anchor_absence`（`anchor`、`within_minutes`） | 锚点后若干分钟内不出现命中活动；目前可用的锚点是 `first_active`（当天首次活跃） | 先发制人（开机后 30 分钟内不碰娱乐） |
| `active_time`（`edge`、`comparison`、`time`） | 当天首次或末次命中活跃的时刻早于或晚于某时刻（严格比较） | 末次活跃早于 00:30（作息代理）、首次专注早于 10:00 |
| `continuous_limit`（`max_duration_ms`；可选 `start`、`end`、`max_gap_ms`） | 最长单次连续命中活跃块不超过上限；`max_gap_ms` 允许短暂切换/空闲而不打断计数（间隔本身不计入时长）；省略 `start`/`end` 时覆盖全天 | 单次连续娱乐不超过 30 分钟、连续用电脑不超过 90 分钟 |

条件 `when` 可使用分类规则的全部字段，另加 `category`、`category.tendency`、`activity`（仅 `equals`）。分类写 `builtin:<键>` 或已存在的分类名，导入后保存为 UUID；不确定时先调用 `list_categories`。`active_time` 和 `continuous_limit` 可以省略 `when`，表示任何活跃。

缺少数据、锚点不可用或字段被隐私规则隐藏时，结果为**未知**（unknown）并附原因。未知交给用户裁决，不能当作满足或未满足。

## 5. 示例

以下草稿每次都要先用 `validate_rules` 校验（新规则集 `base_version = 0`），再交给用户在规则页导入。

**电子宵禁（电脑版）**：被动；`automatic_suggestion`。

```toml
format = "quartz-rules/1"

[set]
key = "user.policy-curfew"
kind = "policy_check"
name = "电子宵禁检查"
description = "23:30 至次日 06:00 不在电脑上娱乐"

[[rule]]
id = "curfew-distraction"
label = "23:30–06:00 娱乐倾向活跃不超过 5 分钟"
when = [{ field = "category.tendency", op = "equals", value = "distraction" }]
predicate = { kind = "duration_limit", start = "23:30", end = "06:00", max_duration_ms = 300000 }
```

**先发制人（电脑版）**：被动；`automatic_suggestion`。

```toml
format = "quartz-rules/1"

[set]
key = "user.policy-first-strike"
kind = "policy_check"
name = "先发制人检查"

[[rule]]
id = "no-entertainment-after-start"
label = "当天首次活跃后 30 分钟内不打开娱乐类应用或网站"
when = [{ field = "category", op = "equals", value = "builtin:entertainment" }]
predicate = { kind = "anchor_absence", anchor = "first_active", within_minutes = 30 }
```

**作息储备计划（代理指标）**：主动；可强化；`automatic_suggestion`。`strengthenable` 写“每升一级，末次活跃时限提前 15 分钟”。

```toml
format = "quartz-rules/1"

[set]
key = "user.policy-sleep-reserve"
kind = "policy_check"
name = "作息储备检查"

[[rule]]
id = "last-active-before"
label = "当天末次电脑活跃早于 00:30（睡眠的代理指标）"
predicate = { kind = "active_time", edge = "last", comparison = "before", time = "00:30" }
```

**防沉迷熔断（单次连续块上限）**：被动；`automatic_suggestion`。

```toml
format = "quartz-rules/1"

[set]
key = "user.policy-no-binge"
kind = "policy_check"
name = "单次连续娱乐上限检查"

[[rule]]
id = "max-entertainment-block"
label = "单次连续娱乐不超过 30 分钟（2 分钟内短暂切窗视为连续）"
when = [{ field = "category.tendency", op = "equals", value = "distraction" }]
predicate = { kind = "continuous_limit", max_duration_ms = 1800000, max_gap_ms = 120000 }
```

**饭后洗碗、回家 15 分钟内洗澡、不在沙发上用手机**：半被动或被动；`manual`。不写检查规则，在 `description` 中写清触发条件，由用户每晚结算。

## 6. 草稿输出格式

每个国策草稿包含：

1. 字段表：`name`、`description`、`kind`、`evaluation`（含 `check.full_name` 与版本）、`strengthenable`（可选）。
2. 依据：引用的数据（日期范围、分钟数、时段分布）与对应的负面稳态。
3. 杠杆：它作用在哪个有效干预节点上，借用了哪种能量（因果链、惯性、环境、姿势、本能、触发锚点）。
4. 存活性：在最糟的一天能否存活；预计在哪些情况下熄灭；是否需要拆分、加入国策组或配合冻结。
5. 树中位置：建议挂在哪个已点亮节点下，或另起分支；有多个草稿时给出点亮顺序（每天一个）。
6. 规则：完整 `quartz-rules/1` 文本与 `validate_rules` 结果；评估为手动时说明不需要规则。
7. 未知与裁决：哪些情况会得到未知结果、哪些需要用户判断。

## 7. 自检清单

- [ ] 它针对有效干预节点（入口、触发点），而不是在不可逃逸区内部硬抗。
- [ ] 它是具体动作或禁止项，而不是“早睡早起”“多运动”这类指标。
- [ ] 在最糟糕的一天也能存活；如果不能，已经拆小或标为后期国策。
- [ ] 优先被动或半被动；主动型有明确触发条件。
- [ ] 触发条件不会发生时不算违反（锚点效应）。
- [ ] 评估方式与 Quartz 的可观测范围一致；自动检查已通过 `validate_rules`。
- [ ] 没有替用户点亮、结算、裁决或判定例外。
