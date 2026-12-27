// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { useEffect, useState } from 'react'
import { Badge, Button } from '@mantine/core'
import { IconCheck } from '@tabler/icons-react'
import * as ipc from '../../lib/ipc'
import type { InstallState } from '../../lib/ipc'
import { useT } from '../../i18n'
import { formLockOf, patchFilesOf, PATCH_FILES, type Tone } from '../../domain/installState'
import { Panel, PanelRow } from '../../ui/Panel'
import GameFolderField from '../shared/GameFolderField'
import LaunchOptionField from '../shared/LaunchOptionField'
import { useLatestAsk } from './useLatestAsk'

const TONE: Partial<Record<Tone, string>> = { ok: 'var(--ok-text)', warn: 'var(--warn-text)' }
const NEUTRAL = 'var(--text-2)'

interface Props {
  dir: string | null
  candidates?: string[]
  state: InstallState
  launchOption?: string | null
  names: { patch: string; proxy: string }
  busy?: string | null
  elevated?: boolean
  onBrowse: () => void
  onChoose?: ((dir: string) => void) | undefined
  onInstall: () => void
  onUninstall: () => void
  onRunSetup: () => void
}

export default function InstallationPanel({
  dir,
  candidates = [],
  state,
  launchOption = null,
  names,
  busy = null,
  elevated = false,
  onBrowse,
  onChoose,
  onInstall,
  onUninstall,
  onRunSetup,
}: Props) {
  const t = useT()
  const files = patchFilesOf(state)
  const badge = PATCH_FILES[files]
  const locked = formLockOf(dir, state) !== null
  const [openError, setOpenError] = useState<string | null>(null)
  const ask = useLatestAsk(dir)
  useEffect(() => {
    setOpenError(null)
  }, [dir])

  const openFolder = async () => {
    const mine = ask.next()
    try {
      await ipc.openTarget(dir, 'GameFolder')
      if (ask.isCurrent(mine)) setOpenError(null)
    } catch (e) {
      if (ask.isCurrent(mine)) setOpenError(ipc.errorText(e))
    }
  }

  return (
    <Panel title={t('advanced.installation')}>
      <GameFolderField
        row
        dir={dir}
        onBrowse={onBrowse}
        busy={busy}
        candidates={candidates}
        onChoose={onChoose}
        extra={
          !elevated && (
            <Button disabled={locked} aria-label={t('diag.openFolder')} onClick={openFolder}>
              {t('action.open')}
            </Button>
          )
        }
      />
      {openError && (
        <p className="panel-sub panel-error" role="alert">
          {openError}
        </p>
      )}

      <PanelRow label={t('install.filesTitle')} info={t('install.filesInfo', { patch: names.patch, proxy: names.proxy })}>
        <div className="row-ctl">
          <Badge color={TONE[badge.tone] ?? NEUTRAL} leftSection={badge.tone === 'ok' && <IconCheck size={12} aria-hidden />}>
            {t(badge.key)}
          </Badge>
          <span className="row-spacer" />
          <Button onClick={onInstall} loading={busy === 'install'} disabled={busy !== null && busy !== 'install'}>
            {files === 'notInstalled' ? t('action.install') : t('action.repair')}
          </Button>
          <Button variant="outline" color="var(--danger-text)" onClick={onUninstall} loading={busy === 'uninstall'} disabled={busy !== null && busy !== 'uninstall'}>
            {t('install.uninstall')}
          </Button>
        </div>
      </PanelRow>

      <LaunchOptionField row value={launchOption} proxy={names.proxy} />

      <PanelRow label={t('install.setup')}>
        <div className="row-ctl">
          <Button onClick={onRunSetup}>{t('install.runSetup')}</Button>
        </div>
      </PanelRow>
    </Panel>
  )
}
