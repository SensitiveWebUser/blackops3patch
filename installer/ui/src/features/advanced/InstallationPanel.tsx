// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { useState } from 'react'
import { Button } from '@mantine/core'
import * as ipc from '../../lib/ipc'
import type { Busy, Failure } from '../../app/useInstaller'
import { useT } from '../../i18n'
import { formLockOf, patchFilesOf, PATCH_FILES, type FolderState } from '../../domain/installState'
import ActionButton from '../../ui/ActionButton'
import { Panel, Row } from '../../ui/Panel'
import { busyProps } from '../shared/busyProps'
import FailureText from '../shared/FailureText'
import { BrowseButton, FolderChoice, FolderPath } from '../shared/GameFolder'
import LaunchOptionField from '../shared/LaunchOptionField'
import { useLatestAsk } from './useLatestAsk'

const CHECKING = { key: 'status.checking', tone: 'neutral' } as const

interface Props {
  dir: string | null
  candidates: string[]
  state: FolderState
  checking: boolean
  launchOption: string | null
  names: { patch: string; proxy: string }
  busy: Busy | null
  elevated: boolean
  failure: Failure | null
  onBrowse: () => void
  onChoose: (dir: string) => void
  onInstall: () => void
  onUninstall: () => void
  onRunSetup: () => void
}

export default function InstallationPanel({
  dir,
  candidates,
  state,
  checking,
  launchOption,
  names,
  busy,
  elevated,
  failure,
  onBrowse,
  onChoose,
  onInstall,
  onUninstall,
  onRunSetup,
}: Props) {
  const t = useT()
  const files = patchFilesOf(state)
  const badge = checking ? CHECKING : PATCH_FILES[files]
  const [openError, setOpenError] = useState<string | null>(null)
  const ask = useLatestAsk(dir)
  const [shownFor, setShownFor] = useState(dir)
  if (shownFor !== dir) {
    setShownFor(dir)
    setOpenError(null)
  }

  const openFolder = async () => {
    const mine = ask.next()
    const error = await ipc.openTarget(dir, 'GameFolder').then(() => null, ipc.errorText)
    if (ask.isCurrent(mine)) setOpenError(error)
  }
  const install = busyProps(busy, 'install')
  const uninstall = busyProps(busy, 'uninstall')
  const locked = formLockOf(dir, state) !== null
  const unknown = checking || locked

  return (
    <Panel title={t('advanced.installation')}>
      <Row className="under-row" label={t('install.gameFolder')} hint={<FolderPath dir={dir} state={state} checking={checking} />}>
        <BrowseButton onBrowse={onBrowse} busy={busy} />
        {!elevated && (
          <Button disabled={locked} aria-label={t('diag.openFolder')} onClick={openFolder}>
            {t('action.open')}
          </Button>
        )}
      </Row>
      <FailureText className="panel-sub" failure={failure} of={['browse']} />
      {openError && (
        <p className="panel-sub failure" role="alert">
          {openError}
        </p>
      )}
      {candidates.length > 1 && (
        <div className="panel-sub">
          <FolderChoice dir={dir} state={state} checking={checking} candidates={candidates} busy={busy} onChoose={onChoose} />
        </div>
      )}

      <Row
        label={t('install.filesTitle')}
        info={t('install.filesInfo', { patch: names.patch, proxy: names.proxy })}
        hint={
          !state.unread && (
            <span className="files-state" data-tone={badge.tone}>
              {t(badge.key)}
            </span>
          )
        }
      >
        <ActionButton onClick={onInstall} loading={install.loading} disabled={unknown || install.disabled}>
          {files === 'notInstalled' ? t('action.install') : t('action.repair')}
        </ActionButton>
      </Row>
      <FailureText className="panel-sub" failure={failure} of={['install', 'repair', 'save']} />

      <LaunchOptionField value={launchOption} proxy={names.proxy} />

      <Row label={t('install.setup')} hint={t('install.setupHint')}>
        <Button onClick={onRunSetup}>{t('install.runSetup')}</Button>
      </Row>

      <Row label={t('install.remove')} hint={t('install.removeHint')} info={t('install.removeInfo')}>
        <ActionButton
          variant="outline"
          color={files === 'notInstalled' ? 'var(--text-2)' : 'var(--danger-text)'}
          onClick={onUninstall}
          loading={uninstall.loading}
          disabled={unknown || uninstall.disabled}
        >
          {t('install.uninstall')}
        </ActionButton>
      </Row>
      <FailureText className="panel-sub" failure={failure} of={['uninstall']} />
    </Panel>
  )
}
