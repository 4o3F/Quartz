import { createContext, useContext } from 'react'

export type Lang = 'zh' | 'en'
export type Theme = 'light' | 'dark' | 'hc'
export type Bp = 'compact' | 'medium' | 'expanded'

export interface Env {
  lang: Lang
  theme: Theme
  /** Frame (window) size in px */
  w: number
  h: number
  /** Windows text-size factor: 1 … 2.25 */
  ts: number
}

export const EnvCtx = createContext<Env>({ lang: 'zh', theme: 'light', w: 1280, h: 800, ts: 1 })
export const useEnv = () => useContext(EnvCtx)

export function bpOf(w: number): Bp {
  if (w < 641) return 'compact'
  if (w < 1008) return 'medium'
  return 'expanded'
}

/** Translate: zh is the source string; en is optional. */
export function useT() {
  const { lang } = useEnv()
  return (zh: string, en?: string) => (lang === 'en' && en !== undefined ? en : zh)
}

/** Layout facts computed by the window shell and consumed by page templates. */
export interface Layout {
  bp: Bp
  sidebar: 'expanded' | 'collapsed' | 'none'
  panel: 'none' | 'docked' | 'overlay'
  mainW: number
  /** Usable content width inside page margins, divided by text scale. */
  effW: number
}
export const LayoutCtx = createContext<Layout>({ bp: 'expanded', sidebar: 'expanded', panel: 'none', mainW: 1040, effW: 990 })
export const useLayout = () => useContext(LayoutCtx)

/** Window-level rule (§4.5): collapse the sidebar only when the main area would drop below 731 px. */
export function computeLayout(w: number, ts: number, hasPanel: boolean, noNav = false): Layout {
  const bp = bpOf(w)
  let sidebarW = noNav ? 0 : bp === 'expanded' ? 240 : 48
  let sidebar: Layout['sidebar'] = noNav ? 'none' : bp === 'expanded' ? 'expanded' : 'collapsed'
  let panel: Layout['panel'] = 'none'
  if (hasPanel) {
    if (bp !== 'expanded') panel = 'overlay'
    else if (w - sidebarW - 360 >= 731) panel = 'docked'
    else if (w - 48 - 360 >= 731) {
      sidebarW = 48
      sidebar = 'collapsed'
      panel = 'docked'
    } else panel = 'overlay'
  }
  const mainW = w - sidebarW - (panel === 'docked' ? 360 : 0)
  const contentW = Math.min(1200, mainW) - 48
  return { bp, sidebar, panel, mainW, effW: contentW / ts }
}
