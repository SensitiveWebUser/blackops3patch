// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { Alert } from '@mantine/core'
import * as ipc from '../../lib/ipc'
import type { AppInfo, InstallState, LastSessionReport, PatchConfig } from '../../lib/ipc'
import type { ReactNode } from 'react'
import { useT } from '../../i18n'
import { copyText } from '../../lib/clipboard'
import { diagnosticsReport } from '../../domain/diagnostics'
import { formLockOf } from '../../domain/installState'
import CopyButton from '../../ui/CopyButton'
import { SwitchField } from '../../ui/Fields'
import InfoTip from '../../ui/InfoTip'
import { Panel, PanelRow } from '../../ui/Panel'
import LastSession from './LastSession'
import CrashLog from './CrashLog'
import LogFiles from './LogFiles'
import { useCrashLog } from './useCrashLog'

interface Props {
  info: AppInfo
  dir: string | null
  state: InstallState
  lastSession?: LastSessionReport | null
  cfg: PatchConfig
  edit: (patch: PatchConfig) => void
  lock?: ReactNode
}

/** An elevated copy has no Open buttons: a shell-open would run the user's file association as administrator. */
export default function DebuggingPanel({ info, dir, state, lastSession = null, cfg, edit, lock = null }: Props) {
  const t = useT()
  const locked = formLockOf(dir, state) !== null
  const elevated = info.elevated === true
  const crashes = useCrashLog(dir, state, locked)

  const copyDiagnostics = async () => {
    let dsoundTail = ''
    if (!locked) {
      try {
        dsoundTail = await ipc.readLogTail(dir, 'DsoundLog')
      } catch {}
    }
    return copyText(diagnosticsReport({ info, state, lastSession, dsoundTail }))
  }

  return (
    <Panel
      title={t('advanced.debugging')}
      actions={
        <>
          <InfoTip topic={t('diag.copy')}>{t('diag.copyTip')}</InfoTip>
          <CopyButton icon={false} label={t('diag.copy')} onCopy={copyDiagnostics} />
        </>
      }
    >
      {lock && (
        <Alert className="pane-lock" color="warn" role="note" mx="md" my="sm" py="sm">
          {lock}
        </Alert>
      )}
      <SwitchField
        row
        label={t('settings.debugLog')}
        hint={t('settings.debugLogHint')}
        info={t('settings.debugLogInfo', { file: info.trace_log ?? '', folder: info.data_dir ?? '' })}
        checked={!!cfg.debuglog}
        disabled={!!lock}
        onValueChange={(v) => edit({ debuglog: v })}
      />

      {lastSession?.session && (
        <PanelRow label={t('diag.lastSession')}>
          <LastSession report={lastSession} />
        </PanelRow>
      )}

      {crashes && (
        <PanelRow label={t('diag.crashes')} info={t('diag.crashesInfo')}>
          <CrashLog report={crashes} />
        </PanelRow>
      )}

      <LogFiles info={info} dir={dir} locked={locked} elevated={elevated} />
    </Panel>
  )
}
