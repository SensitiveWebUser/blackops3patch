// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { Radio, Stack } from '@mantine/core'
import type { Busy } from '../../app/useInstaller'
import { hasGame, type FolderState } from '../../domain/installState'
import { useT } from '../../i18n'
import ActionButton from '../../ui/ActionButton'
import { busyProps } from './busyProps'

interface FolderProps {
  dir: string | null
  state: FolderState
  checking: boolean
}

export function BrowseButton({ onBrowse, busy, primary = false }: { onBrowse: () => void; busy: Busy | null; primary?: boolean }) {
  const t = useT()
  return (
    <ActionButton variant={primary ? 'filled' : 'default'} onClick={onBrowse} {...busyProps(busy, 'browse')}>
      {t('action.browse')}
    </ActionButton>
  )
}

/** `listed`: the path is already shown, as the chosen one of several installs. */
export function FolderPath({ dir, state, checking, listed = false }: FolderProps & { listed?: boolean }) {
  const t = useT()
  return (
    <>
      {!listed && <div className={dir ? 'mono folder-path' : 'folder-path'}>{dir ?? (checking ? t('status.checking') : t('install.gameFolderPlaceholder'))}</div>}
      {dir && checking && <div>{t('status.checking')}</div>}
      {dir && !checking && !hasGame(state) && <div data-tone="warn">{t.say(state.unread) ?? t('state.notGameDir')}</div>}
    </>
  )
}

const PATH_RADIO = {
  body: { minWidth: 0 },
  labelWrapper: { minWidth: 0 },
  label: { overflowWrap: 'anywhere', fontFamily: 'var(--font-mono)', fontSize: 'var(--fs-xs)', lineHeight: '20px' },
  description: { marginTop: 0 },
} as const

interface ChoiceProps extends FolderProps {
  candidates: string[]
  busy: Busy | null
  onChoose: (dir: string) => void
}

export function FolderChoice({ dir, state, checking, candidates, busy, onChoose }: ChoiceProps) {
  const t = useT()
  if (candidates.length < 2) return null
  const gameless = !checking && !hasGame(state)
  return (
    <Radio.Group
      miw={0}
      label={t('folder.choose')}
      description={t('folder.foundMany', { count: candidates.length })}
      inputWrapperOrder={['label', 'description', 'input', 'error']}
      value={dir ?? ''}
      onChange={(c) => {
        if (busy === null) onChoose(c)
      }}
    >
      <Stack gap="xs" mt="sm">
        {candidates.map((c, i) => (
          <Radio key={c} size="sm" value={c} label={c} description={i === 0 && !(gameless && c === dir) ? t('folder.steamStarts') : undefined} styles={PATH_RADIO} />
        ))}
      </Stack>
    </Radio.Group>
  )
}
