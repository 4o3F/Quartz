import type { ReactNode } from 'react'
import { TODAY_STATES, TodayScreen, type TodayState } from './pages/today'
import { WEEK_STATES, WeekScreen, type WeekState } from './pages/week'
import { RULES_STATES, RulesScreen, type RulesState } from './pages/rules'
import { SETTINGS_STATES, SettingsScreen, type SettingsState } from './pages/settings'
import { CONNECT_STATES, ConnectingScreen, FAULT_STATES, FaultScreen } from './pages/system'
import { FOCUS_STATES, FocusScreen, RULING_STATES, type FocusState, type RulingState } from './pages/focus'
import { POLICY_STATES, PolicyScreen, type PolicyState } from './pages/policy'
import { TokensDoc } from './docs/tokens'
import { TemplatesDoc } from './docs/templates'
import { ComponentsDoc } from './docs/components'
import { TrayDoc } from './docs/tray'
import { NotesDoc } from './docs/notes'
import { LogoDoc } from './docs/logo'
import { BrandDoc } from './docs/brand'

export interface DocDef {
  id: string
  group: string
  title: string
  en?: boolean
  render: (s: string) => ReactNode
}
export interface ScreenDef extends DocDef {
  states: { id: string; zh: string }[]
}

export const DOCS: DocDef[] = [
  { id: 'tokens', group: '基础', title: '设计令牌', render: () => <TokensDoc /> },
  { id: 'templates', group: '基础', title: '页面模板', render: () => <TemplatesDoc /> },
  { id: 'components', group: '基础', title: '组件库', render: () => <ComponentsDoc /> },
]

export const SCREENS: ScreenDef[] = [
  { id: 'today', group: '页面 · 时间追踪', title: '今天', en: true, states: TODAY_STATES, render: (s) => <TodayScreen state={s as TodayState} /> },
  { id: 'week', group: '页面 · 时间追踪', title: '本周', states: WEEK_STATES, render: (s) => <WeekScreen state={s as WeekState} /> },
  { id: 'rules', group: '页面 · 时间追踪', title: '分类与规则', states: RULES_STATES, render: (s) => <RulesScreen state={s as RulesState} /> },
  { id: 'settings', group: '页面 · 时间追踪', title: '设置', en: true, states: SETTINGS_STATES, render: (s) => <SettingsScreen state={s as SettingsState} /> },
  { id: 'focus', group: '页面 · 自控协议', title: '专注与复盘', en: true, states: FOCUS_STATES, render: (s) => <FocusScreen state={s as FocusState} /> },
  { id: 'ruling', group: '页面 · 自控协议', title: '裁决面板', en: true, states: RULING_STATES, render: (s) => <FocusScreen state="normal" ruling={s as RulingState} /> },
  { id: 'policy', group: '页面 · 自控协议', title: '国策树', states: POLICY_STATES, render: (s) => <PolicyScreen state={s as PolicyState} /> },
  { id: 'connecting', group: '页面 · 系统状态', title: '连接中', en: true, states: CONNECT_STATES, render: () => <ConnectingScreen /> },
  { id: 'fault', group: '页面 · 系统状态', title: '核心故障', en: true, states: FAULT_STATES, render: (s) => <FaultScreen state={s as never} /> },
]

export const EXTRA_DOCS: DocDef[] = [
  { id: 'tray', group: '系统界面', title: '托盘与通知', render: () => <TrayDoc /> },
  { id: 'brand', group: '品牌', title: 'Logo · 相位规范', render: () => <BrandDoc /> },
  { id: 'logo', group: '品牌', title: 'Logo 方案（8 选 1）', render: () => <LogoDoc /> },
  { id: 'notes', group: '说明', title: '设计说明', render: () => <NotesDoc /> },
]
