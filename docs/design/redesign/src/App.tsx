import { useEffect, useRef, useState, type ReactNode } from 'react'
import './quartz/tokens.css'
import './quartz/components.css'
import './quartz/spec.css'
import { EnvCtx, type Lang, type Theme } from './quartz/ctx'
import { SCREENS, DOCS, EXTRA_DOCS, type ScreenDef } from './quartz/registry'

type ThemeSel = Theme | 'both'

function Frame({ w, h, theme, lang, ts, children }: { w: number; h: number; theme: Theme; lang: Lang; ts: number; children: ReactNode }) {
  const wrap = useRef<HTMLDivElement>(null)
  const [avail, setAvail] = useState(w)
  useEffect(() => {
    if (!wrap.current) return
    const ro = new ResizeObserver((e) => setAvail(e[0].contentRect.width))
    ro.observe(wrap.current)
    return () => ro.disconnect()
  }, [])
  const scale = Math.min(1, avail / w)
  return (
    <div ref={wrap} style={{ width: '100%' }}>
      <div style={{ width: w * scale, height: h * scale }}>
        <EnvCtx.Provider value={{ w, h, theme, lang, ts }}>
          <div className="spec-frame q-root" data-theme={theme} lang={lang === 'zh' ? 'zh-CN' : 'en'} style={{ width: w, height: h, transform: `scale(${scale})`, ['--ts' as string]: ts }}>
            {children}
          </div>
        </EnvCtx.Provider>
      </div>
    </div>
  )
}

const THEME_LABEL: Record<Theme, string> = { light: '浅色', dark: '深色', hc: '高对比度' }

export default function App() {
  const all = [...DOCS, ...SCREENS, ...EXTRA_DOCS]
  const [id, setId] = useState<string>(() => location.hash.slice(1).split('/')[0] || 'today')
  const def = all.find((d) => d.id === id) ?? SCREENS[0]
  const isScreen = 'states' in def
  const [stateId, setStateId] = useState<string>(() => location.hash.slice(1).split('/')[1] || '')
  // Initial view can be shared via ?theme=dark&size=s&ts=2&lang=en
  const q = new URLSearchParams(location.search)
  const [theme, setTheme] = useState<ThemeSel>((q.get('theme') as ThemeSel) || 'light')
  const [size, setSize] = useState<'l' | 's'>(q.get('size') === 's' ? 's' : 'l')
  const [ts, setTs] = useState(Number(q.get('ts')) || 1)
  const [lang, setLang] = useState<Lang>(q.get('lang') === 'en' ? 'en' : 'zh')

  const screen = isScreen ? (def as ScreenDef) : null
  const curState = screen ? (screen.states.find((s) => s.id === stateId) ?? screen.states[0]) : null
  const enOk = !!def.en
  const effLang: Lang = enOk ? lang : 'zh'

  useEffect(() => {
    location.hash = `${def.id}${curState ? '/' + curState.id : ''}`
  }, [def.id, curState])

  const themes: Theme[] = theme === 'both' ? ['light', 'dark'] : [theme]
  const [w, h] = size === 'l' ? [1280, 800] : [640, 480]

  const groups = Array.from(new Set(all.map((d) => d.group)))

  return (
    <div className="spec">
      <aside className="spec-index">
        <div className="spec-brand">
          <b>Quartz 界面重设计</b>
          <span>设计稿 · 2026-11-29 · Fluent 2 / GPUI</span>
        </div>
        {groups.map((g) => (
          <div className="spec-group" key={g}>
            <div className="spec-group-title">{g}</div>
            {all
              .filter((d) => d.group === g)
              .map((d) => (
                <button
                  key={d.id}
                  className={`spec-link ${d.id === def.id ? 'on' : ''}`}
                  onClick={() => {
                    setId(d.id)
                    setStateId('')
                  }}
                >
                  {d.title}
                  {'states' in d && <small>{(d as ScreenDef).states.length}</small>}
                </button>
              ))}
          </div>
        ))}
      </aside>
      <section className="spec-main">
        <div className="spec-bar">
          <h1>{def.title}</h1>
          <label className="spec-toggle">
            <span>主题</span>
            <span className="spec-seg">
              {(['light', 'dark', 'hc', 'both'] as ThemeSel[]).map((k) => (
                <button key={k} className={theme === k ? 'on' : ''} onClick={() => setTheme(k)}>
                  {k === 'both' ? '浅 + 深并排' : THEME_LABEL[k]}
                </button>
              ))}
            </span>
          </label>
          {isScreen && (
            <label className="spec-toggle">
              <span>窗口</span>
              <span className="spec-seg">
                <button className={size === 'l' ? 'on' : ''} onClick={() => setSize('l')}>
                  1280 × 800
                </button>
                <button className={size === 's' ? 'on' : ''} onClick={() => setSize('s')}>
                  640 × 480
                </button>
              </span>
            </label>
          )}
          <label className="spec-toggle">
            <span>文字大小</span>
            <span className="spec-seg">
              {[1, 1.5, 2].map((v) => (
                <button key={v} className={ts === v ? 'on' : ''} onClick={() => setTs(v)}>
                  {v * 100}%
                </button>
              ))}
            </span>
          </label>
          <label className="spec-toggle" title={enOk ? '' : '英文稿抽查页：今天、自控 · 专注与复盘、裁决面板、设置、核心故障'}>
            <span>语言</span>
            <span className="spec-seg">
              <button className={effLang === 'zh' ? 'on' : ''} onClick={() => setLang('zh')}>
                中文
              </button>
              <button className={effLang === 'en' ? 'on' : ''} onClick={() => setLang('en')} disabled={!enOk}>
                English
              </button>
            </span>
          </label>
        </div>
        {screen && (
          <div className="spec-states">
            {screen.states.map((s) => (
              <button key={s.id} className={`spec-chip ${curState?.id === s.id ? 'on' : ''}`} onClick={() => setStateId(s.id)}>
                {s.zh}
              </button>
            ))}
          </div>
        )}
        <div className="spec-stage">
          {screen
            ? themes.map((th) => (
                <div className="spec-frame-wrap" key={th + size + ts + effLang + curState!.id}>
                  <div className="spec-frame-label">
                    <span>
                      {w} × {h}
                    </span>
                    <span>·</span>
                    <span>{THEME_LABEL[th]}</span>
                    <span>·</span>
                    <span>文字 {ts * 100}%</span>
                    <span>·</span>
                    <span>
                      {screen.title} / {curState!.zh}
                    </span>
                  </div>
                  <Frame w={w} h={h} theme={th} lang={effLang} ts={ts}>
                    {screen.render(curState!.id)}
                  </Frame>
                </div>
              ))
            : themes.map((th) => (
                <EnvCtx.Provider key={th} value={{ w: 1280, h: 800, theme: th, lang: effLang, ts }}>
                  <div className="spec-doc q-root" data-theme={th} style={{ ['--ts' as string]: ts, overflow: 'visible' }}>
                    {def.render('')}
                  </div>
                </EnvCtx.Provider>
              ))}
        </div>
      </section>
    </div>
  )
}
