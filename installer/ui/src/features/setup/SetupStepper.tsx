// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { useEffect, useRef, useState } from 'react'
import type { Prefs } from '../../lib/ipc'
import { ThemeIcon, VisuallyHidden } from '@mantine/core'
import { IconCheck, IconShield } from '@tabler/icons-react'
import { useT } from '../../i18n'
import BuildNotice from '../shared/BuildNotice'
import type { SettingsForm } from '../shared/form'
import type { Busy, Failure } from '../../app/useInstaller'
import { isStale, setupStepsOf, SETUP_STEPS, type FolderState, type SetupStep } from '../../domain/installState'
import { shortPath } from '../../domain/paths'
import { FolderStep, InstallStep, SettingsStep } from './SetupSteps'
import './SetupStepper.css'

export interface SetupProps {
  dir: string | null
  candidates: string[]
  state: FolderState
  checking: boolean
  prefs: Prefs | null
  form: SettingsForm
  launchOption: string | null
  proxy: string
  busy: Busy | null
  failure: Failure | null
  launchConfirmed: boolean
  version: string | undefined
  startAt: SetupStep
  onBrowse: () => void
  onChoose: (dir: string) => void
  onInstall: () => void
  onAnswerUpdates: (on: boolean) => void
  onDone: () => void
  onQuit: () => unknown
}

export default function SetupStepper(props: SetupProps) {
  const { dir, state, prefs, form, version, startAt } = props
  const t = useT()
  const steps = setupStepsOf(state, prefs).map(({ id, done }) => ({ id, done: done && !(id === 'install' && isStale(state)) }))
  const [open, setOpen] = useState(startAt)
  const [reached, setReached] = useState(SETUP_STEPS.indexOf(startAt))
  const [updates, setUpdates] = useState(prefs?.checkupdatesonlaunch === true)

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

  const bodies = {
    folder: <FolderStep {...props} onContinue={() => go('settings')} />,
    settings: (
      <SettingsStep
        form={form}
        updates={updates}
        setUpdates={setUpdates}
        onBack={() => go('folder')}
        onContinue={() => {
          props.onAnswerUpdates(updates)
          go('install')
        }}
      />
    ),
    install: <InstallStep {...props} onBack={() => go('settings')} />,
  }
  const summaries = { folder: shortPath(dir), settings: form.cfg.playername, install: null }

  return (
    <div className="scroll-frame">
      <section className="setup" aria-labelledby="setup-title">
        <div className="setup-top">
          <IconShield className="setup-mark" size={36} aria-hidden />
          <div>
            <h1 id="setup-title">{t('setup.title')}</h1>
            <p className="field-hint">{t('setup.intro')}</p>
          </div>
          {version && <span className="app-version">{t('app.version', { version })}</span>}
        </div>

        <BuildNotice build={state.game_build} />

        <ol className="setup-steps">
          {steps.map(({ id, done }, i) => {
            const isOpen = id === open
            const ticked = done && i <= reached && (!isOpen || id === 'install')
            const sum = ticked && summaries[id]
            return (
              <li key={id} className="setup-step" data-step={id} data-status={ticked ? 'done' : isOpen ? 'cur' : 'todo'} aria-current={isOpen ? 'step' : undefined}>
                <h2
                  className="setup-head"
                  tabIndex={-1}
                  ref={(el: HTMLElement | null) => {
                    heads.current[id] = el
                  }}
                >
                  <ThemeIcon className="setup-num" aria-hidden="true" size={26} radius="xl" fz={13} fw={600}>
                    {ticked ? <IconCheck size={16} aria-hidden /> : i + 1}
                  </ThemeIcon>
                  {t(`setup.step.${id}`)}
                  {ticked && <VisuallyHidden>{t('setup.stepDone')}</VisuallyHidden>}
                  {sum && (
                    <span className={id === 'folder' ? 'setup-sum mono' : 'setup-sum'} title={id === 'folder' ? (dir ?? '') : undefined}>
                      {sum}
                    </span>
                  )}
                </h2>
                {isOpen && (
                  <div className="setup-fold">
                    <div className="setup-bd">{bodies[id]}</div>
                  </div>
                )}
              </li>
            )
          })}
        </ol>
      </section>
    </div>
  )
}
