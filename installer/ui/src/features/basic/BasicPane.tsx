// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { useId } from 'react'
import { Group, Paper, VisuallyHidden } from '@mantine/core'
import {
  IconDownload,
  IconFolder,
  IconPlayerPlayFilled,
  IconRefresh,
  IconShield,
  IconShieldCheckFilled,
  IconShieldExclamation,
  IconShieldSearch,
  IconShieldX,
  type TablerIcon,
} from '@tabler/icons-react'
import type { GameBuild } from '../../lib/ipc'
import type { Busy, Failure } from '../../app/useInstaller'
import { AUTO_LAUNCH_SECONDS } from '../../app/useAutoLaunch'
import type { UpdateResult } from '../../app/useUpdateCheck'
import { useT, type Message } from '../../i18n'
import { PRIMARY_LABEL, type PrimaryAction, type Status } from '../../domain/installState'
import ActionButton from '../../ui/ActionButton'
import { SwitchField } from '../../ui/Fields'
import { Panel } from '../../ui/Panel'
import BuildNotice from '../shared/BuildNotice'
import { busyProps } from '../shared/busyProps'
import FailureText from '../shared/FailureText'
import type { SettingsForm } from '../shared/form'
import LobbyPrivacyFields from '../shared/LobbyPrivacyFields'
import PasswordField from '../shared/PasswordField'
import PlayerNameField from '../shared/PlayerNameField'
import UpdateLine from '../shared/UpdateLine'
import './BasicPane.css'

export type Primary = keyof typeof PRIMARY_LABEL

const TONE_ICON: Record<Status['tone'], TablerIcon> = {
  checking: IconShieldSearch,
  ok: IconShieldCheckFilled,
  neutral: IconShield,
  warn: IconShieldExclamation,
  danger: IconShieldX,
}
const PRIMARY_ICON: Record<Primary, TablerIcon> = { browse: IconFolder, install: IconDownload, repair: IconRefresh, play: IconPlayerPlayFilled }
const PRIMARY_BUSY: Record<Primary, Busy> = { browse: 'browse', install: 'install', repair: 'install', play: 'launch' }

interface StatusProps {
  status: Status
  hint: Message | null | undefined
  primary: PrimaryAction
  busy: Busy | null
  launching: boolean
  onPrimary: (action: Primary) => void
  onBrowse: () => void
  build: GameBuild | null
  elevated: boolean
  countdown: number | null
  countdownCancelled: boolean
  onCancelCountdown: () => void
  autoLaunch: boolean
  onAutoLaunch: (on: boolean) => void
  autoLaunchNeedsConfirm: boolean
  failure: Failure | null
  update: UpdateResult
  version: string | undefined
  onCheckUpdate: (() => void) | undefined
  onOpenRelease: (() => void) | undefined
}

function Countdown({ count, onCancel }: { count: number; onCancel: () => void }) {
  const t = useT()
  return (
    <Group className="basic-strip" gap="sm" justify="space-between" wrap="nowrap" fw={600}>
      {t('autolaunch.countdown', { count })}
      <ActionButton onClick={onCancel}>{t('action.cancel')}</ActionButton>
    </Group>
  )
}

function StatusPanel({
  status,
  hint,
  primary,
  busy,
  launching,
  onPrimary,
  onBrowse,
  build,
  elevated,
  countdown,
  countdownCancelled,
  onCancelCountdown,
  autoLaunch,
  onAutoLaunch,
  autoLaunchNeedsConfirm,
  failure,
  update,
  version,
  onCheckUpdate,
  onOpenRelease,
}: StatusProps) {
  const t = useT()
  const elevatedId = useId()
  const tone = status.tone
  const canPlay = primary === 'play'
  const noPlay = elevated && canPlay
  const installing = busy === 'install'
  const detail = installing || tone === 'checking' ? '' : [status.detail, hint].map(t.say).filter(Boolean).join(' ')
  const action = noPlay || primary === 'checking' || primary === 'none' ? null : primary
  const ToneIcon = TONE_ICON[tone]
  const PrimaryIcon = action && PRIMARY_ICON[action]
  const unsupported = build?.supported === false
  const found = update.status === 'available'
  return (
    <Paper className="basic-status" data-tone={tone} radius="lg" miw={0}>
      <div className="basic-status-main">
        <ToneIcon className="basic-status-icon" size={44} aria-hidden />
        <div className="basic-status-words" role="status">
          <p className="basic-status-title">{installing ? t('status.installing') : launching ? t('status.launching') : t.say(status.word)}</p>
          {detail && <p className="basic-status-detail">{detail}</p>}
          {noPlay && (
            <p className="basic-status-detail" id={elevatedId}>
              {t('play.elevated')}
            </p>
          )}
        </div>
        <VisuallyHidden role="status">
          {countdown !== null ? t('autolaunch.started', { count: AUTO_LAUNCH_SECONDS }) : countdownCancelled ? t('autolaunch.cancelled') : null}
        </VisuallyHidden>
        {action && (
          <ActionButton
            key={action}
            variant="filled"
            size="md"
            className="basic-status-action"
            {...busyProps(busy ?? (launching ? 'launch' : null), PRIMARY_BUSY[action])}
            leftSection={PrimaryIcon && <PrimaryIcon size={18} aria-hidden />}
            onClick={() => onPrimary(action)}
          >
            {t(PRIMARY_LABEL[action])}
          </ActionButton>
        )}
        {status.detail?.key === 'build.unreadable' && (
          <ActionButton {...busyProps(busy, 'browse')} onClick={onBrowse}>
            {t('action.chooseFolder')}
          </ActionButton>
        )}
        {unsupported && !found && onCheckUpdate && (
          <ActionButton loading={update.status === 'checking'} onClick={onCheckUpdate}>
            {t('build.check')}
          </ActionButton>
        )}
      </div>
      <FailureText className="basic-strip" failure={failure?.action === 'mods' ? null : failure} />
      {countdown !== null && <Countdown count={countdown} onCancel={onCancelCountdown} />}
      {canPlay && (
        <SwitchField
          data-pref
          label={t('basic.startOnOpen')}
          hint={autoLaunch && autoLaunchNeedsConfirm && !noPlay ? t('autolaunch.linuxNeedsConfirm') : undefined}
          info={t('basic.startOnOpenInfo')}
          checked={autoLaunch}
          disabled={noPlay}
          aria-describedby={noPlay ? elevatedId : undefined}
          onValueChange={onAutoLaunch}
        />
      )}
      <BuildNotice untitled build={build} />
      {(found || unsupported) && <UpdateLine update={update} version={version} onOpenRelease={onOpenRelease} />}
    </Paper>
  )
}

export default function BasicPane({ form, ...status }: StatusProps & { form: SettingsForm }) {
  const t = useT()
  return (
    <>
      <StatusPanel {...status} />
      <Panel title={t('basic.online')}>
        {form.note}
        <PlayerNameField form={form} />
        <PasswordField form={form} />
        <LobbyPrivacyFields form={form} />
        <SwitchField
          label={t('mods.autoInstall')}
          hint={t('mods.autoInstallHint')}
          info={t('mods.autoInstallInfo')}
          checked={!!form.cfg.autoinstallmods}
          disabled={form.off}
          onValueChange={(v) => form.edit({ autoinstallmods: v })}
        />
      </Panel>
    </>
  )
}
