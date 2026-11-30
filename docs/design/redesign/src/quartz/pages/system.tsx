import { ChevronDown16Regular, ChevronUp16Regular, Copy20Regular, DismissCircle20Filled, Warning20Filled } from '@fluentui/react-icons'
import { useT } from '../ctx'
import { Btn, Chip, Ring } from '../ui'
import { AppWindow, QuartzGlyph } from '../shell'

export const CONNECT_STATES = [{ id: 'connecting', zh: '正在连接' }]
export function ConnectingScreen() {
  const t = useT()
  return (
    <AppWindow noNav>
      <div className="col grow center" style={{ alignItems: 'center', gap: 16 }} role="status">
        <QuartzGlyph size={48} />
        <Ring large />
        <span className="c-2">{t('正在连接 Quartz 核心…', 'Connecting to the Quartz core…')}</span>
      </div>
    </AppWindow>
  )
}

type FaultId = 'notRunning' | 'starting' | 'noResponse' | 'cantStart' | 'migrate' | 'dbNewer' | 'mismatch' | 'otherSession'
export const FAULT_STATES: { id: FaultId; zh: string }[] = [
  { id: 'notRunning', zh: '核心未运行' },
  { id: 'starting', zh: '核心未运行 · 正在启动' },
  { id: 'noResponse', zh: '无法连接' },
  { id: 'cantStart', zh: '无法启动' },
  { id: 'migrate', zh: '无法升级数据库 · 展开详细信息' },
  { id: 'dbNewer', zh: '数据库版本较高' },
  { id: 'mismatch', zh: '版本不一致' },
  { id: 'otherSession', zh: '另一个会话' },
]

export function FaultScreen({ state }: { state: FaultId }) {
  const t = useT()
  const F: Record<FaultId, { rec: boolean; title: string; desc: string; actions: string[]; details: [string, string][]; cmd?: string; busy?: boolean }> = {
    notRunning: { rec: true, title: t('Quartz 核心未运行', 'The Quartz core isn’t running'), desc: t('记录已停止。启动核心后，记录会自动继续，界面也会重新连接。', 'Recording has stopped. Start the core to resume recording; this window will reconnect.'), actions: [t('启动核心', 'Start core'), t('重试', 'Retry')], details: [[t('错误代码', 'Code'), 'core_not_running'], ['pipe', '\\\\.\\pipe\\quartz-core']] },
    starting: { rec: true, busy: true, title: t('Quartz 核心未运行', 'The Quartz core isn’t running'), desc: t('记录已停止。启动核心后，记录会自动继续，界面也会重新连接。', 'Recording has stopped. Start the core to resume recording; this window will reconnect.'), actions: [t('正在启动核心…', 'Starting core…'), t('重试', 'Retry')], details: [[t('错误代码', 'Code'), 'core_not_running']] },
    noResponse: { rec: true, title: t('无法连接 Quartz 核心', 'Can’t reach the Quartz core'), desc: t('核心在 2 秒内没有响应。它可能正忙于维护数据库，稍后重试通常可以恢复。', 'The core didn’t respond within 2 seconds. It may be busy with database maintenance — retrying usually works.'), actions: [t('重试', 'Retry')], details: [[t('错误代码', 'Code'), 'connect_timeout'], [t('超时', 'Timeout'), '2000 ms']] },
    cantStart: { rec: true, title: t('无法启动 Quartz 核心', 'Couldn’t start the Quartz core'), desc: t('核心进程启动后立即退出。请重试；如果仍然失败，复制详细信息并查看日志目录。', 'The core process exited right after starting. Try again; if it keeps failing, copy the details and check the logs.'), actions: [t('重试', 'Retry'), t('退出', 'Quit')], details: [[t('错误代码', 'Code'), 'core_spawn_failed'], [t('退出码', 'Exit code'), '0xC0000135']] },
    migrate: { rec: false, title: t('无法升级数据库', 'Couldn’t upgrade the database'), desc: t('升级前已自动备份。数据库保持在旧版本，Quartz 不会写入任何内容。可以用下方命令从备份恢复。', 'A backup was made before upgrading. The database is still on the old version and Quartz won’t write to it. Use the command below to restore.'), actions: [t('复制详细信息', 'Copy details'), t('退出', 'Quit')], details: [[t('错误代码', 'Code'), 'migration_failed'], [t('迁移', 'Migration'), 'v14 → v15'], [t('备份', 'Backup'), 'C:\\Users\\lin\\AppData\\Local\\Quartz\\backups\\quartz-2026-11-29-pre-v15.db']], cmd: 'quartz db restore --from "%LOCALAPPDATA%\\Quartz\\backups\\quartz-2026-11-29-pre-v15.db"' },
    dbNewer: { rec: false, title: t('数据库版本高于当前 Quartz', 'The database is newer than this Quartz'), desc: t('数据库由更新版本的 Quartz 创建。为避免损坏，当前版本不会打开它。请安装最新版本。', 'The database was created by a newer Quartz. To avoid damage, this version won’t open it. Please install the latest version.'), actions: [t('复制详细信息', 'Copy details'), t('退出', 'Quit')], details: [[t('错误代码', 'Code'), 'schema_too_new'], [t('数据库', 'Database'), 'v17'], [t('支持至', 'Supported'), 'v15']] },
    mismatch: { rec: false, title: t('核心与界面版本不一致', 'Core and UI versions don’t match'), desc: t('可能是更新只完成了一半。请重新运行安装程序，让两者保持同一版本。', 'An update may have only partly completed. Re-run the installer so both use the same version.'), actions: [t('复制详细信息', 'Copy details'), t('退出', 'Quit')], details: [[t('界面', 'UI'), '0.9.2'], [t('核心', 'Core'), '0.9.0']] },
    otherSession: { rec: false, title: t('Quartz 已在另一个会话中运行', 'Quartz is running in another session'), desc: t('同一台电脑上另一个 Windows 用户会话正在使用 Quartz。每个数据库同时只能由一个会话记录。', 'Another Windows session on this PC is using Quartz. Only one session can record to a database at a time.'), actions: [t('复制详细信息', 'Copy details'), t('退出', 'Quit')], details: [[t('错误代码', 'Code'), 'session_conflict'], [t('会话', 'Session'), '2 (lin@DESKTOP-Q7)']] },
  }
  const f = F[state]
  const open = state === 'migrate'
  return (
    <AppWindow noNav>
      <div className="col grow" style={{ alignItems: 'center', padding: '48px 24px', overflowY: 'auto' }}>
        <div className="q-card" style={{ width: '100%', maxWidth: 560, padding: 24, margin: 'auto 0' }} role="alert">
          <div className="row start g-l">
            <div className="none" style={{ width: 48, height: 48, borderRadius: 24, display: 'flex', alignItems: 'center', justifyContent: 'center', background: f.rec ? 'var(--status-caution-bg)' : 'var(--fill-card-secondary)', color: f.rec ? 'var(--status-caution)' : 'var(--text-secondary)', border: '1px solid var(--stroke-divider)' }}>
              {f.rec ? <Warning20Filled /> : <DismissCircle20Filled />}
            </div>
            <div className="col grow g-s">
              <span className="row">
                <Chip tone={f.rec ? 'caution' : 'neutral'}>{f.rec ? t('需要操作', 'Action needed') : t('无法继续', 'Can’t continue')}</Chip>
              </span>
              <span className="t-subtitle">{f.title}</span>
              <span className="c-2">{f.desc}</span>
              <div className="row g-s wrap" style={{ marginTop: 8 }}>
                {f.actions.map((a, i) => (
                  <Btn key={a} kind={i === 0 ? 'primary' : 'standard'} loading={i === 0 && f.busy} icon={a === t('复制详细信息', 'Copy details') ? <Copy20Regular /> : undefined}>
                    {a}
                  </Btn>
                ))}
              </div>
            </div>
          </div>
          <div className="divider" style={{ margin: '4px 0' }} />
          <button className="q-btn q-btn--subtle" style={{ justifyContent: 'space-between', width: '100%' }} aria-expanded={open}>
            <span>{t('详细信息', 'Details')}</span>
            {open ? <ChevronUp16Regular /> : <ChevronDown16Regular />}
          </button>
          {open && (
            <div className="col g-m">
              <div className="q-kv t-caption">
                {f.details.map(([k, v]) => (
                  <div key={k} className="q-kv__row">
                    <span className="q-kv__k">{k}</span>
                    <span className="q-kv__v t-mono">{v}</span>
                  </div>
                ))}
              </div>
              {f.cmd && (
                <div className="col g-xs">
                  <span className="t-caption c-2">{t('恢复命令', 'Restore command')}</span>
                  <div className="q-well row start g-s" style={{ padding: '8px 8px 8px 12px' }}>
                    <code className="t-mono t-caption grow" style={{ overflowWrap: 'anywhere' }}>
                      {f.cmd}
                    </code>
                    <Btn compact kind="subtle" icon={<Copy20Regular />} title={t('复制命令', 'Copy command')} />
                  </div>
                </div>
              )}
              <span className="row">
                <Btn compact icon={<Copy20Regular />}>
                  {t('复制详细信息', 'Copy details')}
                </Btn>
              </span>
            </div>
          )}
        </div>
      </div>
    </AppWindow>
  )
}
