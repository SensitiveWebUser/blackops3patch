// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { useId, useState, type ReactNode } from 'react'
import type { GameBuild, PatchConfig } from '../../lib/ipc'
import { Alert, Button, Group, Paper, Stack, Text, ThemeIcon } from '@mantine/core'
import { IconAlertTriangle, IconCheck, IconDownload, IconFolder, IconInfoCircle, IconPlayerPlay, IconRefresh, IconShield, type TablerIcon } from '@tabler/icons-react'
import type { EditOptions } from '../../app/useSettings'
import { useT, type Message } from '../../i18n'
import { PRIMARY_LABEL, type PrimaryAction, type Status } from '../../domain/installState'
import { shortPath } from '../../domain/paths'
import { SwitchField } from '../../ui/Fields'
import { Panel } from '../../ui/Panel'
import BuildNotice from '../shared/BuildNotice'
import PlayerNameField from '../shared/PlayerNameField'
import PasswordField from '../shared/PasswordField'
import LobbyPrivacyFields from '../shared/LobbyPrivacyFields'
import type { Limits } from '../shared/useByteCap'
import './BasicPane.css'

type Tone = Status['tone']
const TONES = ['checking', 'ok', 'neutral', 'warn', 'danger'] as const satisfies readonly Tone[]
export type Primary = keyof typeof PRIMARY_LABEL
type Desc = Message

const TONE_ICON: Record<Tone, TablerIcon> = { checking: IconRefresh, ok: IconCheck, neutral: IconInfoCircle, warn: IconAlertTriangle, danger: IconShield }
const TONE_COLOURS: Record<Tone, [string, string]> = {
  checking: ['var(--info-soft)', 'var(--info-text)'],
  neutral: ['var(--surface-2)', 'var(--text-2)'],
  ok: ['var(--ok-soft)', 'var(--ok-text)'],
  warn: ['var(--warn-soft)', 'var(--warn-text)'],
  danger: ['var(--danger-soft)', 'var(--danger-text)'],
}
const QUIET = { c: 'var(--text-2)', fz: 'var(--fs-hint)' }

const PRIMARY_ICON: Record<Primary, TablerIcon> = { browse: IconFolder, install: IconDownload, repair: IconRefresh, play: IconPlayerPlay }

const FOLDER_CHARS = 32

interface StatusProps {
  prot: { text?: Desc | null; hint?: Desc | null }
  status: { tone: Tone; word?: Desc | null; detail?: Desc | null }
  primary: PrimaryAction
  busy?: boolean
  launching?: boolean
  onPrimary: (action: Primary) => void
  dir: string | null
  build?: GameBuild | null
  elevated?: boolean
  autoLaunchRemaining?: number | null
  onCancelAutoLaunch?: (() => void) | undefined
  onCopyBuildReport?: ((text: string) => unknown) | undefined
  autoLaunch?: boolean
  onAutoLaunch?: ((on: boolean) => void) | undefined
  autoLaunchNeedsConfirm?: boolean
  celebrate?: boolean
}

function StatusPanel({
  prot,
  status,
  primary,
  busy = false,
  launching = false,
  onPrimary,
  dir,
  build = null,
  elevated = false,
  autoLaunchRemaining = null,
  onCancelAutoLaunch,
  onCopyBuildReport,
  autoLaunch = false,
  onAutoLaunch,
  autoLaunchNeedsConfirm = false,
  celebrate = false,
}: StatusProps) {
  const t = useT()
  const elevatedId = useId()
  const waitId = useId()
  const tone = TONES.find((x) => x === status.tone) ?? 'danger'
  const checking = tone === 'checking'
  const noPlay = elevated && primary === 'play'
  const fine = status.detail == null && prot.text == null
  let detail: string | null = null
  if (checking) {
  } else if (fine) {
    detail = t('basic.installedInSupported', { folder: shortPath(dir, FOLDER_CHARS) })
  } else {
    const hint = status.detail?.key === 'state.detailStale' ? null : prot.hint
    detail = [t.say(status.detail ?? prot.text), t.say(hint)].filter(Boolean).join(' ')
  }
  const action = checking || noPlay || primary === 'checking' || primary === 'none' ? null : primary
  const startSwitch = !checking && primary === 'play'
  const waits = startSwitch && !noPlay && autoLaunch && autoLaunchNeedsConfirm
  const [soft, ink] = TONE_COLOURS[tone]
  const ToneIcon = TONE_ICON[tone]
  const PrimaryIcon = action ? PRIMARY_ICON[action] : null
  const [seen, setSeen] = useState<Tone>(celebrate ? 'neutral' : tone)
  const [pop, setPop] = useState(false)
  if (tone !== seen) {
    setSeen(tone)
    setPop(tone === 'ok' && seen !== 'checking')
  }
  return (
    <Paper className="basic-status" data-tone={tone} radius="lg" bd="1px solid var(--line)" bg="var(--surface)" miw={0}>
      <Group className="basic-status-main" gap="md" wrap="nowrap" miw={0} p="md">
        <ThemeIcon className="basic-status-icon" data-pop={pop || undefined} onAnimationEnd={() => setPop(false)} size={34} radius="xl" bg={soft} c={ink}>
          <ToneIcon size={18} aria-hidden />
        </ThemeIcon>
        <Stack role="status" gap={0} flex={1} miw={0}>
          <Text span fw={600} className="basic-status-title">
            {checking ? t('status.checking') : launching ? t('status.launching') : t.say(status.word)}
          </Text>
          {detail && (
            <Text span className="basic-status-detail" truncate={fine} title={fine ? (dir ?? '') : undefined} {...QUIET}>
              {' '}
              {detail}
            </Text>
          )}
          {!checking && noPlay && (
            <Text span className="basic-status-detail" id={elevatedId} {...QUIET}>
              {' '}
              {t('play.elevated')}
            </Text>
          )}
        </Stack>
        {(startSwitch || action) && (
          <Stack className="basic-status-actions" gap="sm" align="flex-end">
            {action && (
              <Button
                variant="filled"
                className="basic-status-action"
                loading={busy}
                leftSection={PrimaryIcon && <PrimaryIcon size={16} aria-hidden />}
                onClick={() => onPrimary(action)}
              >
                {t(PRIMARY_LABEL[action])}
              </Button>
            )}
            {startSwitch && (
              <SwitchField
                className="basic-start"
                data-pref
                label={t('basic.startOnOpen')}
                info={t('basic.startOnOpenInfo')}
                checked={autoLaunch}
                disabled={noPlay}
                aria-describedby={noPlay ? elevatedId : waits ? waitId : undefined}
                onValueChange={onAutoLaunch}
              />
            )}
          </Stack>
        )}
      </Group>
      {waits && (
        <Text id={waitId} mx="md" mb="md" {...QUIET}>
          {t('autolaunch.linuxNeedsConfirm')}
        </Text>
      )}
      {autoLaunchRemaining !== null && (
        <Group gap="sm" wrap="nowrap" mx="md" mb="md" px="md" py="sm" bdrs="md" bg="var(--surface-2)">
          <Text role="status" className="basic-autolaunch-text" flex={1} miw={0}>
            {t('autolaunch.countdown', { count: autoLaunchRemaining })}
          </Text>
          <Button size="xs" onClick={onCancelAutoLaunch}>
            {t('autolaunch.cancel')}
          </Button>
        </Group>
      )}
      <BuildNotice build={build} onCopy={onCopyBuildReport} />
    </Paper>
  )
}

interface BasicPaneProps extends StatusProps {
  cfg: PatchConfig
  edit: (patch: PatchConfig, options?: EditOptions) => void
  trimField: (key: keyof PatchConfig) => void
  onCopyPassword?: ((text: string) => unknown) | undefined
  lock?: ReactNode
  limits?: Limits | null
}

export default function BasicPane({ cfg, edit, trimField, onCopyPassword, lock = null, limits = null, ...status }: BasicPaneProps) {
  const t = useT()
  const off = !!lock
  return (
    <>
      <StatusPanel {...status} />
      <Panel title={t('basic.online')}>
        {lock && (
          <Alert className="pane-lock" color="warn" role="note" mx="md" my="sm" py="sm">
            {lock}
          </Alert>
        )}
        <PlayerNameField cfg={cfg} onEdit={edit} onTrim={trimField} max={limits?.playername_max} disabled={off} row />
        <PasswordField cfg={cfg} onEdit={edit} onTrim={trimField} onCopy={onCopyPassword} max={limits?.password_max} disabled={off} row />
        <LobbyPrivacyFields cfg={cfg} onEdit={edit} disabled={off} row />
        <SwitchField
          row
          label={t('mods.autoInstall')}
          info={t('mods.autoInstallInfo')}
          checked={!!cfg.autoinstallmods}
          disabled={off}
          onValueChange={(v) => edit({ autoinstallmods: v })}
        />
      </Panel>
    </>
  )
}
