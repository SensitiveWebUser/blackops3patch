// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { errorText, type AppInfo, type LastSessionReport } from '../../lib/ipc'
import { useT } from '../../i18n'
import { copyText } from '../../lib/clipboard'
import { diagnosticsReport } from '../../domain/diagnostics'
import { formLockOf, type FolderState } from '../../domain/installState'
import CopyButton from '../../ui/CopyButton'
import { SwitchField } from '../../ui/Fields'
import { Panel, Row } from '../../ui/Panel'
import type { SettingsForm } from '../shared/form'
import LastSession from './LastSession'
import CrashLog from './CrashLog'
import LogFiles from './LogFiles'
import { useCrashLog } from './useCrashLog'

interface Props {
  info: AppInfo
  dir: string | null
  state: FolderState
  checking: boolean
  lastSession: LastSessionReport | null
  sessionUnread: unknown
  form: SettingsForm
}

export default function DebuggingPanel({ info, dir, state, checking, lastSession, sessionUnread, form }: Props) {
  const t = useT()
  const locked = formLockOf(dir, state) !== null
  const crashes = useCrashLog(dir, state, locked)

  return (
    <Panel title={t('advanced.debugging')}>
      <Row label={t('diag.report')} hint={t('diag.copyTip')}>
        <CopyButton
          icon={false}
          label={t('diag.copy')}
          onCopy={() => copyText(diagnosticsReport({ info, state: checking ? null : state, noFolder: dir === null, lastSession, sessionUnread: sessionUnread !== undefined }))}
        />
      </Row>
      <SwitchField
        label={t('settings.debugLog')}
        hint={form.off ? t('settings.lockedAbove') : form.unsaved ? <span data-tone="danger">{t('settings.unsavedAbove')}</span> : t('settings.debugLogHint')}
        info={t('settings.debugLogInfo', { file: info.trace_log, folder: info.data_dir })}
        checked={!!form.cfg.debuglog}
        disabled={form.off}
        onValueChange={(v) => form.edit({ debuglog: v })}
      />
      {lastSession && (
        <Row wide className="text-row" label={t('diag.lastSession')}>
          <LastSession report={lastSession} />
        </Row>
      )}
      {sessionUnread !== undefined && (
        <Row wide className="text-row" label={t('diag.lastSession')}>
          <p className="failure">{t('diag.sessionUnread', { reason: errorText(sessionUnread) })}</p>
        </Row>
      )}
      {crashes && (
        <Row wide className="text-row" label={t('diag.crashes')} info={t('diag.crashesInfo')}>
          <CrashLog report={crashes} />
        </Row>
      )}
      <LogFiles key={dir ?? ''} info={info} dir={dir} locked={locked} removed={state.is_game_dir && !state.patch_installed} />
    </Panel>
  )
}
