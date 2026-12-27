// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { useEffect, useRef, useState, type CSSProperties, type ReactNode } from 'react'
import type { InstallState, PatchConfig, Prefs } from '../../lib/ipc'
import { Box, Button, Group, Paper, Stack, Text, ThemeIcon, Title, VisuallyHidden } from '@mantine/core'
import { IconCheck } from '@tabler/icons-react'
import { useT } from '../../i18n'
import BuildNotice from '../shared/BuildNotice'
import { FolderStep, InstallStep, SettingsStep } from './SetupSteps'
import type { Limits } from '../shared/useByteCap'
import type { EditOptions } from '../../app/useSettings'
import { setupStepsOf, SETUP_STEPS, type SetupStep } from '../../domain/installState'
import { shortPath } from '../../domain/paths'
import './SetupStepper.css'

type StepStatus = 'cur' | 'done' | 'todo'

const NUM: Record<StepStatus, { bg: string; c: string; bd: string }> = {
  cur: { bg: 'transparent', c: 'var(--accent)', bd: '1.5px solid var(--accent)' },
  done: { bg: 'var(--ok-text)', c: 'var(--surface)', bd: '1.5px solid var(--ok-text)' },
  todo: { bg: 'transparent', c: 'var(--text-3)', bd: '1.5px solid var(--line-strong)' },
}
const stepBorder = (status: StepStatus) => ({ '--paper-border-color': status === 'cur' ? 'var(--accent)' : 'var(--line)' }) as CSSProperties
const NO_RING: CSSProperties = { outline: 'none' }

interface Props {
  dir: string | null
  candidates?: string[]
  state: InstallState
  prefs: Prefs | null
  cfg: PatchConfig
  edit: (patch: PatchConfig, options?: EditOptions) => void
  trimField: (key: keyof PatchConfig) => void
  limits?: Limits | null
  lock?: ReactNode
  launchOption: string | null
  proxy: string
  busy: string | null
  onBrowse: () => void
  onChoose?: ((dir: string) => void) | undefined
  onInstall: () => void
  onAnswerUpdates: (on: boolean) => void
  onCopyPassword?: ((text: string) => unknown) | undefined
  onCopyBuildReport?: (text: string) => unknown
  onDone: () => void
  onQuit?: (() => unknown) | undefined
}

export default function SetupStepper({
  dir,
  candidates = [],
  state,
  prefs,
  cfg,
  edit,
  trimField,
  limits = null,
  lock = null,
  launchOption,
  proxy,
  busy,
  onBrowse,
  onChoose,
  onInstall,
  onAnswerUpdates,
  onCopyPassword,
  onCopyBuildReport,
  onDone,
  onQuit,
}: Props) {
  const t = useT()
  const steps = setupStepsOf(state, prefs)
  const done = Object.fromEntries(steps.map((s) => [s.id, s.done])) as Record<SetupStep, boolean>
  const [open, setOpen] = useState<SetupStep>(SETUP_STEPS[0])
  const [reached, setReached] = useState(0)
  const [updates, setUpdates] = useState(prefs?.checkupdatesonlaunch === true)
  const buildUnsupported = state.game_build?.supported === false

  const heads = useRef<Partial<Record<SetupStep, HTMLElement | null>>>({})
  const moved = useRef(false)
  useEffect(() => {
    if (moved.current) heads.current[open]?.focus()
  }, [open])
  const go = (id: SetupStep) => {
    moved.current = true
    setOpen(id)
    setReached((r) => Math.max(r, SETUP_STEPS.indexOf(id)))
  }
  const prev = SETUP_STEPS[SETUP_STEPS.indexOf(open) - 1]
  const back = prev && <Button onClick={() => go(prev)}>{t('setup.back')}</Button>

  const body = (id: SetupStep) => {
    if (id === 'folder') {
      return (
        <FolderStep
          dir={dir}
          candidates={candidates}
          build={state.game_build}
          buildUnsupported={buildUnsupported}
          done={done.folder}
          busy={busy}
          onBrowse={onBrowse}
          onChoose={onChoose}
          onContinue={() => go('settings')}
          onQuit={onQuit}
        />
      )
    }
    if (id === 'settings') {
      return (
        <SettingsStep
          cfg={cfg}
          edit={edit}
          trimField={trimField}
          limits={limits}
          lock={lock}
          updates={updates}
          setUpdates={setUpdates}
          onCopyPassword={onCopyPassword}
          back={back}
          onContinue={() => {
            onAnswerUpdates(updates)
            go('install')
          }}
        />
      )
    }
    return (
      <InstallStep
        dir={dir}
        foreignDsound={state.foreign_dsound}
        done={done.install}
        launchOption={launchOption}
        proxy={proxy}
        busy={busy}
        back={back}
        onInstall={onInstall}
        onDone={onDone}
      />
    )
  }

  const summaries: Record<SetupStep, string | null> = { folder: dir, settings: cfg.playername || null, install: null }

  return (
    <div className="setup-frame">
      <Box component="section" className="setup" maw={520} mx="auto" miw={0} aria-labelledby="setup-title">
        <Title order={1} id="setup-title" fz={18} fw={600} lh="var(--lh)" mt={0} mb={2}>
          {t('setup.title')}
        </Title>
        <Text c="var(--text-2)" mb={14}>
          {t('setup.intro')}
        </Text>

        <BuildNotice build={buildUnsupported ? state.game_build : null} onCopy={onCopyBuildReport} />

        <Stack component="ol" gap="sm" m={0} p={0} style={{ listStyle: 'none' }}>
          {steps.map((step, i) => {
            const isOpen = step.id === open
            const status: StepStatus = isOpen ? 'cur' : step.done && i <= reached ? 'done' : 'todo'
            const sum = status === 'done' ? summaries[step.id] : null
            const folder = step.id === 'folder'
            return (
              <Paper
                component="li"
                key={step.id}
                className="setup-step"
                data-step={step.id}
                data-status={status}
                aria-current={isOpen ? 'step' : undefined}
                withBorder
                radius="lg"
                bg="var(--surface)"
                miw={0}
                style={stepBorder(status)}
              >
                <Group
                  component="h2"
                  tabIndex={-1}
                  ref={(el: HTMLElement | null) => {
                    heads.current[step.id] = el
                  }}
                  gap={10}
                  wrap="nowrap"
                  m={0}
                  px="md"
                  py={10}
                  fz="inherit"
                  fw={600}
                  miw={0}
                  c={status === 'todo' ? 'var(--text-3)' : 'inherit'}
                  style={NO_RING}
                >
                  <ThemeIcon className="setup-num" aria-hidden="true" size={22} radius="xl" fz={12} fw={700} {...NUM[status]}>
                    {status === 'done' ? <IconCheck size={13} aria-hidden /> : i + 1}
                  </ThemeIcon>
                  <Box component="span" flex="none">
                    {t(`setup.step.${step.id}`)}
                  </Box>
                  {status === 'done' && <VisuallyHidden component="span">{t('setup.stepDone')}</VisuallyHidden>}
                  {sum && (
                    <Text span className="setup-sum" title={sum} truncate ml="auto" miw={0} fz="var(--fs-hint)" fw={400} c="var(--text-3)" ff={folder ? 'monospace' : 'inherit'}>
                      {folder ? shortPath(sum) : sum}
                    </Text>
                  )}
                </Group>
                {isOpen && (
                  <div className="setup-fold">
                    <Stack className="setup-bd" gap={10} miw={0}>
                      {body(step.id)}
                    </Stack>
                  </div>
                )}
              </Paper>
            )
          })}
        </Stack>
      </Box>
    </div>
  )
}
