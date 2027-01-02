// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { Fragment } from 'react'
import { SegmentedControl, Text } from '@mantine/core'
import type { Busy, Failure } from '../../app/useInstaller'
import type { WriteConf } from '../../app/useSettings'
import type { BetaChoice, BetaId, BetaState } from '../../lib/ipc'
import { NOT_A_GAME_DIR, errorText, isSentinel } from '../../lib/ipc'
import { useT } from '../../i18n'
import PaneNote from '../../ui/PaneNote'
import { Panel, Row } from '../../ui/Panel'
import { busyProps } from '../shared/busyProps'
import FailureText from '../shared/FailureText'
import { useBetaStates } from './useBetaStates'
import './LabsPane.css'

const GROUPS = ['lobby', 'files'] as const
const GROUP_OF: Record<BetaId, (typeof GROUPS)[number]> = {
  'NET-042': 'lobby',
  'STEAM-027': 'files',
  'NET-047': 'lobby',
  'CFG-017': 'files',
  'STEAM-034': 'lobby',
  'NET-048': 'lobby',
  'NET-050': 'lobby',
  'NET-051': 'lobby',
  'NET-052': 'lobby',
  'NET-054': 'lobby',
  'NET-055': 'lobby',
  'NET-056': 'lobby',
  'STEAM-035': 'files',
  'STEAM-036': 'files',
  'STEAM-037': 'files',
  'STEAM-040': 'files',
  'NET-057': 'lobby',
}
const SEGMENT_CLASSES = { root: 'labs-seg', input: 'labs-seg-input', label: 'labs-seg-label', indicator: 'labs-seg-mark' }

interface Props {
  dir: string | null
  lock: string | null
  reloadKey: unknown
  writeConf: WriteConf
  busy: Busy | null
  failure: Failure | null
  onBrowse: (() => void) | undefined
}

export default function LabsPane({ dir, lock, reloadKey, writeConf, busy, failure, onBrowse }: Props) {
  const t = useT()
  const { rows, unread, unchanged, choose, retry } = useBetaStates({ dir, locked: lock !== null, reloadKey, writeConf })
  const gameless = isSentinel(unread?.error, NOT_A_GAME_DIR)

  const line = ({ id, mode, locked, records_only }: BetaState) => (
    <Fragment key={id}>
      <Row label={t(`labs.name.${id}`)} info={t(`labs.tip.${id}`)} hint={<span className="mono">{id}</span>}>
        {locked || records_only ? (
          <span className="field-hint">{locked ? t('labs.offInConf') : t('labs.recordsOnly')}</span>
        ) : (
          <SegmentedControl<BetaChoice>
            size="xs"
            aria-label={t(`labs.name.${id}`)}
            data-mode={mode}
            classNames={SEGMENT_CLASSES}
            data={[
              { value: 'observe', label: t('labs.observe') },
              { value: 'enforce', label: t('labs.enforce') },
            ]}
            value={mode === 'enforce' ? 'enforce' : 'observe'}
            onChange={(value) => choose(id, value)}
          />
        )}
      </Row>
      {unchanged[id] && (
        <p className="panel-sub failure" role="alert">
          <strong>{t('labs.unchanged')}</strong> {errorText(unchanged[id].error)}
        </p>
      )}
    </Fragment>
  )
  return (
    <Panel title={t('labs.title')} intro={t('labs.intro')}>
      {lock ? (
        <>
          <PaneNote action={t('action.chooseFolder')} busy={busyProps(busy, 'browse')} onAction={onBrowse}>
            {lock}
          </PaneNote>
          {onBrowse && <FailureText className="panel-sub" failure={failure} of={['browse']} />}
        </>
      ) : unread ? (
        <PaneNote error={!gameless} action={t('action.retry')} onAction={retry}>
          {gameless ? t('settings.notGameFolder') : t('labs.unread', { reason: errorText(unread.error) })}
        </PaneNote>
      ) : (
        !rows && <Text className="panel-sub field-hint">{t('labs.reading')}</Text>
      )}
      {rows &&
        GROUPS.map((group) => (
          <section key={group}>
            <h3 className="panel-group">{t(`labs.group.${group}`)}</h3>
            {rows.filter((row) => GROUP_OF[row.id] === group).map(line)}
          </section>
        ))}
    </Panel>
  )
}
