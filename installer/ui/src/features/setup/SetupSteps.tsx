// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import type { ReactNode } from 'react'
import type { GameBuild, PatchConfig } from '../../lib/ipc'
import type { EditOptions } from '../../app/useSettings'
import { useT } from '../../i18n'
import { Alert, Button, Group, Stack, Text } from '@mantine/core'
import { IconHelpCircle } from '@tabler/icons-react'
import { SwitchField } from '../../ui/Fields'
import BuildNotice from '../shared/BuildNotice'
import GameFolderField from '../shared/GameFolderField'
import LaunchOptionField from '../shared/LaunchOptionField'
import LobbyPrivacyFields from '../shared/LobbyPrivacyFields'
import PasswordField from '../shared/PasswordField'
import PlayerNameField from '../shared/PlayerNameField'
import type { Limits } from '../shared/useByteCap'

type Busy = string | null | undefined

interface FolderStepProps {
  dir: string | null
  candidates: string[]
  build: GameBuild | null
  buildUnsupported: boolean
  done: boolean
  busy: Busy
  onBrowse: () => void
  onChoose?: ((dir: string) => void) | undefined
  onContinue: () => void
  onQuit?: (() => unknown) | undefined
}

export function FolderStep({ dir, candidates, build, buildUnsupported, done, busy, onBrowse, onChoose, onContinue, onQuit }: FolderStepProps) {
  const t = useT()
  return (
    <>
      <GameFolderField dir={dir} onBrowse={onBrowse} busy={busy} primary={!done} candidates={candidates} onChoose={onChoose} />
      {!done && (
        <Text className="setup-note" c="var(--text-2)" fz="var(--fs-hint)">
          {dir ? t('state.notGameDir') : t('protection.actionBrowse')}
        </Text>
      )}
      {!done && (
        <Alert role="note" color="note" py="sm" title={t('setup.findTitle')} icon={<IconHelpCircle size={18} aria-hidden />}>
          <Text fz="var(--fs-hint)">{t('setup.findSteam')}</Text>
        </Alert>
      )}
      {!buildUnsupported && <BuildNotice build={build} quiet />}
      <Group className="setup-actions" gap="sm" justify="flex-end">
        {!done && onQuit && <Button onClick={onQuit}>{t('setup.quit')}</Button>}
        <Button variant="filled" disabled={!done} onClick={onContinue}>
          {t('setup.continue')}
        </Button>
      </Group>
    </>
  )
}

interface SettingsStepProps {
  cfg: PatchConfig
  edit: (patch: PatchConfig, options?: EditOptions) => void
  trimField: (key: keyof PatchConfig) => void
  limits: Limits | null
  lock: ReactNode
  updates: boolean
  setUpdates: (on: boolean) => void
  onCopyPassword?: ((text: string) => unknown) | undefined
  back: ReactNode
  onContinue: () => void
}

export function SettingsStep({ cfg, edit, trimField, limits, lock, updates, setUpdates, onCopyPassword, back, onContinue }: SettingsStepProps) {
  const t = useT()
  const off = !!lock
  return (
    <>
      {lock && (
        <Alert className="pane-lock" color="warn" role="note" py="sm">
          {lock}
        </Alert>
      )}
      <PlayerNameField cfg={cfg} onEdit={edit} onTrim={trimField} max={limits?.playername_max} disabled={off} />
      <PasswordField cfg={cfg} onEdit={edit} onTrim={trimField} onCopy={onCopyPassword} max={limits?.password_max} disabled={off} />
      <Stack gap="sm">
        <LobbyPrivacyFields cfg={cfg} onEdit={edit} disabled={off} />
        <SwitchField label={t('setup.checkUpdates')} info={t('setup.updatesInfo')} checked={!!updates} onValueChange={setUpdates} />
      </Stack>
      <Group className="setup-actions" gap="sm" justify="flex-end">
        {back}
        <Button variant="filled" onClick={onContinue}>
          {t('setup.continue')}
        </Button>
      </Group>
    </>
  )
}

interface InstallStepProps {
  dir: string | null
  foreignDsound: boolean
  done: boolean
  launchOption: string | null
  proxy: string
  busy: Busy
  back: ReactNode
  onInstall: () => void
  onDone: () => void
}

export function InstallStep({ dir, foreignDsound, done, launchOption, proxy, busy, back, onInstall, onDone }: InstallStepProps) {
  const t = useT()
  return (
    <>
      <Text className="setup-note" c="var(--text-2)" fz="var(--fs-hint)">
        {foreignDsound ? (
          <>
            {t('protection.foreignBlocked')} {t('setup.moveAside')}
          </>
        ) : done ? (
          t('setup.installDone')
        ) : (
          t('setup.installTodo')
        )}
      </Text>
      {done && <LaunchOptionField value={launchOption} proxy={proxy} />}
      <Group className="setup-actions" gap="sm" justify="flex-end">
        {back}
        <Button variant={done ? 'default' : 'filled'} onClick={onInstall} loading={busy === 'install'} disabled={!dir || (busy != null && busy !== 'install')}>
          {done ? t('install.reinstall') : t('install.installPatch')}
        </Button>
        <Button variant={done ? 'filled' : 'default'} onClick={onDone}>
          {t('setup.done')}
        </Button>
      </Group>
    </>
  )
}
