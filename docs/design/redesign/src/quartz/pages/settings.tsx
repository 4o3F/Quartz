import { useEffect, useRef, type ReactNode } from 'react'
import {
  Add20Regular,
  Bot20Regular,
  Copy20Regular,
  Database20Regular,
  Delete20Regular,
  FolderOpen20Regular,
  Globe20Regular,
  History20Regular,
  Info20Regular,
  Key20Regular,
  Keyboard20Regular,
  LocalLanguage20Regular,
  MoreHorizontal20Regular,
  Power20Regular,
  ShieldLock20Regular,
  TargetArrow20Regular,
  Clock20Regular,
  Window20Regular,
  ArrowDownload20Regular,
} from '@fluentui/react-icons'
import { useT } from '../ctx'
import { Btn, Check, Chip, Dialog, Field, InfoBar, Input, Kbd, PageHead, Select, Setting, Skel, Toggle } from '../ui'
import { AppWindow, FormPage, Panel, SettingsGroup } from '../shell'

export type SettingsState = 'normal' | 'self' | 'recording' | 'hotkeyFail' | 'addSource' | 'secret' | 'shorten' | 'deleteRange' | 'loadFailed' | 'itemFailed' | 'saving' | 'data'
export const SETTINGS_STATES = [
  { id: 'normal', zh: '正常 · 常规' },
  { id: 'saving', zh: '保存中' },
  { id: 'itemFailed', zh: '单项保存失败' },
  { id: 'shorten', zh: '缩短保留期确认' },
  { id: 'self', zh: '自控协议分组' },
  { id: 'recording', zh: '录入热键' },
  { id: 'hotkeyFail', zh: '热键注册失败' },
  { id: 'addSource', zh: '添加外部源' },
  { id: 'secret', zh: '一次性密钥' },
  { id: 'data', zh: '数据分组' },
  { id: 'deleteRange', zh: '删除日期范围确认' },
  { id: 'loadFailed', zh: '加载失败' },
]

/** Scrolls the nearest scroll container so this marker sits at the top (static spec frames). */
function ScrollMark({ active }: { active: boolean }) {
  const ref = useRef<HTMLSpanElement>(null)
  useEffect(() => {
    if (!active || !ref.current) return
    const sc = ref.current.closest('.q-scroll') as HTMLElement | null
    if (sc) sc.scrollTop = ref.current.offsetTop - 24
  }, [active])
  return <span ref={ref} />
}

function HotkeyRow({ label, keys, recording, failed }: { label: string; keys?: string; recording?: boolean; failed?: boolean }) {
  const t = useT()
  return (
    <div className="q-setting" style={{ minHeight: 52 }}>
      <div className="q-setting__text">
        <span>{label}</span>
        {failed && (
          <span className="q-field__error t-caption" role="alert">
            {t('热键注册失败，请更换按键', 'Couldn’t register this hotkey. Try another combination.')}
          </span>
        )}
      </div>
      <div className="q-setting__control">
        {recording ? (
          <div className="q-input is-active" style={{ minWidth: 220 }} aria-live="polite">
            <Keyboard20Regular />
            <span className="c-2">{t('请按热键，Esc 取消', 'Press a hotkey · Esc to cancel')}</span>
          </div>
        ) : keys ? (
          <span style={failed ? { opacity: 0.6 } : undefined}>
            <Kbd keys={keys} />
          </span>
        ) : (
          <span className="c-3">{t('未设置', 'Not set')}</span>
        )}
        {!recording && <Btn compact>{t('改键', 'Change')}</Btn>}
        {!recording && keys && <Btn compact kind="subtle">{t('清空', 'Clear')}</Btn>}
      </div>
    </div>
  )
}

function SourcePanel() {
  const t = useT()
  const sig = [
    [t('触发', 'Trigger'), true],
    [t('预约', 'Reserve'), true],
    [t('即时信号', 'Instant signal'), false],
    [t('报告', 'Report'), true],
    [t('国策证据', 'Policy evidence'), false],
    [t('心跳', 'Heartbeat'), false],
  ] as const
  return (
    <Panel
      title={t('添加外部源', 'Add external source')}
      footer={
        <>
          <span className="spacer" />
          <Btn>{t('取消', 'Cancel')}</Btn>
          <Btn kind="primary">{t('添加并生成密钥', 'Add & create secret')}</Btn>
        </>
      }
    >
      <InfoBar sev="info">{t('外部源只能发送下面勾选的信号，不能裁决、清零或熄灭。', 'A source can only send the signals checked below. It can never rule, reset or extinguish.')}</InfoBar>
      <div className="q-form">
        <Field label={t('名称', 'Name')} required>
          <Input value={t('手机 · 跑步检测', 'Phone · run detection')} active caret />
        </Field>
        <Field label={t('允许的信号', 'Allowed signals')}>
          <div className="col">
            {sig.map(([l, on]) => (
              <Check key={l} on={on}>
                {l}
              </Check>
            ))}
          </div>
        </Field>
        <Field label={t('作用于', 'Applies to')} help={t('可多选链与国策', 'Choose chains and policies')}>
          <Select value={t('晨跑', 'Morning run')} width="100%" />
        </Field>
        <Field label={t('每分钟最多请求数', 'Max requests per minute')}>
          <Input value="6" width={96} suffix={<span className="c-3 t-caption">{t('次', '/min')}</span>} />
        </Field>
      </div>
    </Panel>
  )
}

export function SettingsScreen({ state }: { state: SettingsState }) {
  const t = useT()
  const groups = [
    { id: 'general', title: t('常规', 'General') },
    { id: 'records', title: t('记录', 'Recording') },
    { id: 'self', title: t('自控协议', 'Self-control') },
    { id: 'data', title: t('数据', 'Data') },
    { id: 'browser', title: t('浏览器', 'Browsers') },
    { id: 'about', title: t('关于', 'About') },
  ]
  const selfFocus = ['self', 'recording', 'hotkeyFail', 'addSource', 'secret'].includes(state)
  const dataFocus = ['data', 'deleteRange'].includes(state)
  const active = selfFocus ? 'self' : dataFocus ? 'data' : state === 'shorten' ? 'records' : 'general'
  const head = <PageHead title={t('设置', 'Settings')} />

  const dialog: ReactNode =
    state === 'shorten' ? (
      <Dialog
        title={t('缩短标题保留期？', 'Shorten title retention?')}
        actions={
          <>
            <Btn>{t('取消', 'Cancel')}</Btn>
            <Btn kind="danger">{t('确认缩短', 'Shorten')}</Btn>
          </>
        }
      >
        <p style={{ margin: 0 }}>{t('保留期将从“永久”改为“90 天”。', 'Retention changes from “Forever” to “90 days”.')}</p>
        <p style={{ margin: 0 }} className="c-2">
          {t('将会立即清除超出期限的历史标题，且无法恢复。已有备份不受影响。', 'Window titles older than this are deleted right away and can’t be recovered. Existing backups aren’t affected.')}
        </p>
      </Dialog>
    ) : state === 'deleteRange' ? (
      <Dialog
        title={t('删除这些日期的记录？', 'Delete records for these dates?')}
        actions={
          <>
            <Btn>{t('取消', 'Cancel')}</Btn>
            <Btn kind="danger" icon={<Delete20Regular />}>
              {t('删除 5 天记录', 'Delete 5 days')}
            </Btn>
          </>
        }
      >
        <p style={{ margin: 0 }}>{t('确定删除 2026-11-10 – 2026-11-14（共 5 天）的全部记录吗？', 'Delete all records from 2026-11-10 to 2026-11-14 (5 days)?')}</p>
        <p style={{ margin: 0 }} className="c-2">
          {t('此操作无法撤销，已有备份仍包含这些数据。', 'This can’t be undone. Existing backups still contain this data.')}
        </p>
      </Dialog>
    ) : state === 'secret' ? (
      <Dialog
        title={t('请立即保存密钥', 'Save this secret now')}
        width={520}
        actions={
          <>
            <Btn kind="primary" state="disabled">
              {t('我已保存，关闭', 'I’ve saved it — close')}
            </Btn>
          </>
        }
      >
        <span className="c-2">{t('手机 · 跑步检测 · 第 2 代密钥', 'Phone · run detection · secret generation 2')}</span>
        <div className="q-well row g-s" style={{ padding: '8px 8px 8px 12px' }}>
          <code className="t-mono grow" style={{ overflowWrap: 'anywhere' }}>
            qz_sk_2_7f3a9c1e5b8d4f20a6e1c9b3d7f5a2e8
          </code>
          <Btn icon={<Copy20Regular />}>{t('复制密钥', 'Copy secret')}</Btn>
        </div>
        <span>
          {t('密钥只显示一次，关闭此对话框后即丢弃。请保存到私密文件，通过 ', 'The secret is shown only once and discarded when you close this dialog. Save it to a private file and pass it to ')}
          <code className="t-mono t-caption">quartz signal --secret-file</code>
          {t(' 使用。', '.')}
        </span>
        <Check>{t('我已把密钥保存到安全的位置', 'I’ve saved the secret somewhere safe')}</Check>
      </Dialog>
    ) : undefined

  if (state === 'loadFailed')
    return (
      <AppWindow nav="settings">
        <FormPage
          head={head}
          groups={groups}
          active="general"
          banners={
            <InfoBar page sev="critical" title={t('无法加载设置', 'Couldn’t load settings')} actions={<Btn compact>{t('重试', 'Retry')}</Btn>}>
              {t('请在核心可用时重试。', 'Try again when the core is available.')}
            </InfoBar>
          }
          compactIndex={<Select value={t('常规', 'General')} width="100%" />}
        >
          <SettingsGroup title={t('常规', 'General')}>
            <div className="q-settings-group">
              {[0, 1, 2, 3].map((i) => (
                <div key={i} className="q-setting">
                  <div className="q-setting__text g-xs">
                    <Skel w={160} h={14} />
                    <Skel w={260} h={10} />
                  </div>
                  <Skel w={80} h={20} />
                </div>
              ))}
            </div>
          </SettingsGroup>
        </FormPage>
      </AppWindow>
    )

  return (
    <AppWindow nav="settings" panel={state === 'addSource' ? <SourcePanel /> : undefined} dialog={dialog}>
      <FormPage head={head} groups={groups} active={active} compactIndex={<Select value={`${t('跳转到', 'Jump to')}：${groups.find((g) => g.id === active)!.title}`} width="100%" />}>
        <SettingsGroup title={t('常规', 'General')}>
          <div className="q-settings-group">
            <Setting
              icon={<Power20Regular />}
              title={t('开机自启', 'Start with Windows')}
              desc={t('登录后在后台开始记录', 'Start recording in the background after sign-in')}
              control={<Toggle on={state !== 'itemFailed'} busy={state === 'saving'} />}
              error={state === 'itemFailed' ? t('无法保存：注册表写入被拒绝。请重试。', 'Couldn’t save: registry access was denied. Try again.') : undefined}
            />
            <Setting icon={<Window20Regular />} title={t('界面常驻', 'Keep UI in memory')} desc={t('关窗后保留界面进程，以便快速打开', 'Keep the UI process after closing the window so it opens instantly')} control={<Toggle on={false} />} expander expanded />
            <div className="q-setting-sub">
              <Setting title={t('关闭常驻后的界面预热', 'Prewarm the UI')} desc={t('常驻关闭时，在空闲时提前准备界面', 'When not kept in memory, prepare the UI while idle')} control={<Toggle on />} />
              <Setting title={t('电池供电时也预热', 'Also prewarm on battery')} control={<Toggle on={false} />} />
            </div>
            <Setting icon={<LocalLanguage20Regular />} title={t('界面语言', 'Language')} control={<Select value={t('跟随系统', 'Use system setting')} />} />
            <Setting icon={<Clock20Regular />} title={t('时间格式', 'Time format')} control={<Select value={t('24 小时', '24-hour')} />} />
            <Setting icon={<History20Regular />} title={t('每周第一天', 'First day of week')} control={<Select value={t('周一', 'Monday')} />} />
          </div>
        </SettingsGroup>

        <SettingsGroup title={t('记录', 'Recording')}>
          <div className="q-settings-group">
            <Setting icon={<ShieldLock20Regular />} title={t('标题保留期', 'Keep window titles for')} desc={t('超出期限的窗口标题会被清除，时长统计保留', 'Older titles are cleared; time totals are kept')} control={<Select value={state === 'shorten' ? t('90 天', '90 days') : t('永久', 'Forever')} />} />
          </div>
        </SettingsGroup>

        <ScrollMark active={selfFocus} />
        <SettingsGroup title={t('自控协议', 'Self-control')} desc={t('记录约定，由你裁决疑似偏离', 'Record your commitments; you rule on possible slips')}>
          <div className="q-settings-group">
            <Setting icon={<TargetArrow20Regular />} title={t('启用自控协议', 'Enable self-control')} desc={t('关闭后，导航、托盘和热键中的自控入口都会隐藏。已有记录保留。', 'When off, self-control disappears from navigation, tray and hotkeys. History is kept.')} control={<Toggle on />} />
          </div>
          <div className="q-settings-group">
            <Setting icon={<Keyboard20Regular />} title={t('全局热键', 'Global hotkeys')} desc={t('四个热键均作用于所选链', 'All four hotkeys act on the selected chain')} control={<Select value={t('深度工作', 'Deep work')} />} />
            <div className="q-setting-sub">
              <HotkeyRow label={t('预约', 'Reserve')} keys="Ctrl+Alt+Shift+R" />
              <HotkeyRow label={t('开始', 'Start')} keys="Ctrl+Alt+Shift+S" recording={state === 'recording'} />
              <HotkeyRow label={t('即时信号', 'Instant signal')} keys="Ctrl+Alt+Shift+I" failed={state === 'hotkeyFail'} />
              <HotkeyRow label={t('报告偏离', 'Report a slip')} keys="Ctrl+Alt+Shift+P" />
            </div>
          </div>
          <div className="q-settings-group">
            <Setting
              icon={<Bot20Regular />}
              title={t('外部信号源', 'External signal sources')}
              desc={t('允许脚本和计划任务发送指定范围的信号。外部源不能裁决。', 'Let scripts and scheduled tasks send specific signals. Sources can’t rule.')}
              control={
                <Btn icon={<Add20Regular />} state={state === 'addSource' ? 'pressed' : ''}>
                  {t('添加外部源', 'Add source')}
                </Btn>
              }
            />
            <div className="q-setting-sub">
              <div className="q-setting" style={{ alignItems: 'flex-start' }}>
                <div className="q-setting__text g-xxs">
                  <span className="row g-s wrap">
                    <span>{t('手机 · 跑步检测', 'Phone · run detection')}</span>
                    <Chip tone="success">{t('已启用', 'On')}</Chip>
                  </span>
                  <span className="t-caption c-2">
                    {t('触发、预约、报告 · 作用于“晨跑” · 每分钟 6 次', 'Trigger, reserve, report · “Morning run” · 6/min')}
                  </span>
                  <span className="t-caption c-2">
                    <Key20Regular style={{ width: 12, height: 12, verticalAlign: -1 }} /> {t('密钥第 2 代 · 上次信号 08:12', 'Secret gen 2 · last signal 08:12')}
                  </span>
                </div>
                <div className="q-setting__control">
                  <Toggle on label={false} />
                  <Btn kind="subtle" icon={<MoreHorizontal20Regular />} title={t('更多：轮换密钥、删除', 'More: rotate secret, delete')} />
                </div>
              </div>
            </div>
          </div>
        </SettingsGroup>

        <ScrollMark active={dataFocus} />
        <SettingsGroup title={t('数据', 'Data')}>
          <div className="q-settings-group">
            <Setting
              icon={<Database20Regular />}
              title={t('数据库位置', 'Database location')}
              desc={<span className="t-mono">%LOCALAPPDATA%\Quartz\quartz.db · 184 MB</span>}
              control={
                <>
                  <Btn compact kind="subtle" icon={<Copy20Regular />} title={t('复制路径', 'Copy path')} />
                  <Btn compact icon={<FolderOpen20Regular />}>
                    {t('打开所在文件夹', 'Open folder')}
                  </Btn>
                </>
              }
            />
            <Setting icon={<ArrowDownload20Regular />} title={t('备份', 'Backups')} desc={t('3 个备份 · 最近 11月29日 09:00', '3 backups · latest Nov 29 09:00')} control={<Btn>{t('立即备份', 'Back up now')}</Btn>} expander expanded />
            <div className="q-setting-sub">
              {[
                ['quartz-2026-11-29.db', t('手动', 'Manual'), '182 MB', '11-29 09:00'],
                ['quartz-2026-11-02-pre-v14.db', t('迁移前', 'Pre-migration'), '160 MB', '11-02 21:14'],
              ].map(([f, k, s, d]) => (
                <div key={f} className="q-setting" style={{ minHeight: 44 }}>
                  <span className="t-mono t-caption grow ellipsis">{f}</span>
                  <Chip>{k}</Chip>
                  <span className="t-caption c-2 num">{s}</span>
                  <span className="t-caption c-2 num">{d}</span>
                </div>
              ))}
            </div>
            <Setting title={t('压缩数据库', 'Compact database')} desc={t('回收已删除数据占用的空间', 'Reclaim space from deleted data')} control={<Btn>{t('压缩', 'Compact')}</Btn>} />
            <Setting
              title={t('按日期范围删除', 'Delete a date range')}
              control={
                <>
                  <Input value="2026-11-10" width={120} mono />
                  <span className="c-2">–</span>
                  <Input value="2026-11-14" width={120} mono />
                  <Btn icon={<Delete20Regular />}>{t('删除…', 'Delete…')}</Btn>
                </>
              }
            />
          </div>
        </SettingsGroup>

        <SettingsGroup title={t('浏览器', 'Browsers')} desc={t('在浏览器中安装 Quartz 扩展后会自动连接', 'Install the Quartz extension in your browser; it connects automatically')}>
          <div className="q-settings-group">
            <Setting icon={<Globe20Regular />} title="Chrome" control={<Chip tone="success">{t('已连接', 'Connected')}</Chip>} />
            <Setting icon={<Globe20Regular />} title="Edge" control={<Chip tone="success">{t('已连接', 'Connected')}</Chip>} />
            <Setting
              icon={<Globe20Regular />}
              title="Firefox"
              desc={t('注册失败。查看日志了解原因。', 'Registration failed. See logs for details.')}
              control={
                <>
                  <Chip tone="caution">{t('注册失败', 'Failed')}</Chip>
                  <Btn compact kind="link">
                    {t('查看日志', 'View logs')}
                  </Btn>
                </>
              }
            />
          </div>
        </SettingsGroup>

        <SettingsGroup title={t('关于', 'About')}>
          <div className="q-settings-group">
            <Setting icon={<Info20Regular />} title="Quartz" desc={t('界面 0.9.2 · 核心 0.9.2', 'UI 0.9.2 · Core 0.9.2')} control={<Chip tone="success">{t('正在记录', 'Recording')}</Chip>} />
            <Setting
              title={t('日志目录', 'Logs folder')}
              desc={<span className="t-mono">%LOCALAPPDATA%\Quartz\logs</span>}
              control={
                <>
                  <Btn compact kind="subtle" icon={<Copy20Regular />} title={t('复制路径', 'Copy path')} />
                  <Btn compact icon={<FolderOpen20Regular />}>
                    {t('打开', 'Open')}
                  </Btn>
                </>
              }
            />
            <Setting icon={<ShieldLock20Regular />} title={t('所有记录仅保存在本机', 'Everything stays on this PC')} desc={t('Quartz 不会发起网络连接。', 'Quartz never makes network connections.')} />
          </div>
        </SettingsGroup>
      </FormPage>
    </AppWindow>
  )
}
