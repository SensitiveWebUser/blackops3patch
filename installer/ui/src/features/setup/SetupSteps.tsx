// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { useState } from 'react'
import { useT } from '../../i18n'
import { hasGame, isStale, patchDone } from '../../domain/installState'
import { Alert, Button } from '@mantine/core'
import { IconHelpCircle } from '@tabler/icons-react'
import ActionButton from '../../ui/ActionButton'
import { SwitchField } from '../../ui/Fields'
import PaneNote from '../../ui/PaneNote'
import { SupportedBuild } from '../shared/BuildNotice'
import { busyProps } from '../shared/busyProps'
import FailureText from '../shared/FailureText'
import type { SettingsForm } from '../shared/form'
import { BrowseButton, FolderChoice, FolderPath } from '../shared/GameFolder'
import LaunchOptionField from '../shared/LaunchOptionField'
import LobbyPrivacyFields from '../shared/LobbyPrivacyFields'
import PasswordField from '../shared/PasswordField'
import PlayerNameField from '../shared/PlayerNameField'
import type { SetupProps } from './SetupStepper'

export function FolderStep({ dir, candidates, state, checking, failure, busy, onBrowse, onChoose, onContinue, onQuit }: SetupProps & { onContinue: () => void }) {
  const t = useT()
  const isGame = state.is_game_dir
  const missing = !isGame && !checking
  return (
    <>
      <FolderPath dir={dir} state={state} checking={checking} listed={dir !== null && candidates.length > 1 && candidates.includes(dir)} />
      <FailureText failure={failure} of={['browse', 'install', 'uninstall']} />
      <FolderChoice dir={dir} state={state} checking={checking} candidates={candidates} busy={busy} onChoose={onChoose} />
      {state.game_build?.supported && <SupportedBuild />}
      {missing && state.updating && <PaneNote>{t('settings.updating')}</PaneNote>}
      {missing && !state.updating && (
        <Alert className="setup-help" role="note" color="note" title={t('setup.findTitle')} icon={<IconHelpCircle size={18} aria-hidden />}>
          {t('setup.findSteam')}
        </Alert>
      )}
      <div className="setup-actions">
        <BrowseButton onBrowse={onBrowse} busy={busy} primary={!hasGame(state)} />
        <span className="setup-gap" />
        {missing && <Button onClick={onQuit}>{t('setup.quit')}</Button>}
        <Button variant="filled" disabled={!isGame} onClick={onContinue}>
          {t('setup.continue')}
        </Button>
      </div>
    </>
  )
}

interface SettingsStepProps {
  form: SettingsForm
  updates: boolean
  setUpdates: (on: boolean) => void
  onBack: () => void
  onContinue: () => void
}

export function SettingsStep({ form, updates, setUpdates, onBack, onContinue }: SettingsStepProps) {
  const t = useT()
  return (
    <>
      {form.note}
      <PlayerNameField form={form} />
      <PasswordField form={form} />
      <LobbyPrivacyFields brief form={form} />
      <SwitchField label={t('setup.checkUpdates')} info={t('setup.updatesInfo')} checked={updates} onValueChange={setUpdates} />
      <div className="setup-actions">
        <Button onClick={onBack}>{t('setup.back')}</Button>
        <Button variant="filled" onClick={onContinue}>
          {t('setup.continue')}
        </Button>
      </div>
    </>
  )
}

export function InstallStep({ dir, state, launchConfirmed, failure, launchOption, proxy, busy, onInstall, onDone, onBack }: SetupProps & { onBack: () => void }) {
  const t = useT()
  const [copied, setCopied] = useState(false)
  const done = patchDone(state) && !isStale(state)
  const working = busy !== null
  const install = busyProps(busy, 'install')
  const mustCopy = launchOption !== null && !launchConfirmed && !copied
  const next = state.game_build?.supported === false || launchConfirmed ? null : launchOption ? t('setup.addLaunchOption') : t('setup.startOnce')
  const todo = state.foreign_dsound ? `${t('protection.foreignBlocked')} ${t('setup.moveAside')}` : patchDone(state) ? t('setup.staleFiles') : t('setup.installTodo')
  return (
    <>
      <div className="setup-note">
        {done ? (
          <>
            <strong className="setup-ok">{t('install.succeeded')}</strong> {next}
          </>
        ) : (
          `${todo} ${t('setup.closeGame')}`
        )}
      </div>
      {done && <LaunchOptionField value={launchOption} proxy={proxy} primary={mustCopy} onCopied={() => setCopied(true)} />}
      <FailureText failure={failure} of={['install', 'repair', 'save']} />
      <div className="setup-actions">
        <Button disabled={working} onClick={onBack}>
          {t('setup.back')}
        </Button>
        <Button variant={done && !mustCopy ? 'filled' : 'default'} disabled={working} onClick={onDone}>
          {done ? t('setup.done') : t('setup.notNow')}
        </Button>
        {!done && (
          <ActionButton variant="filled" onClick={onInstall} loading={install.loading} disabled={!dir || install.disabled}>
            {t('install.installPatch')}
          </ActionButton>
        )}
      </div>
    </>
  )
}
