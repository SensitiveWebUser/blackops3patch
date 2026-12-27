// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { useId } from 'react'
import type { BetaChoice, BetaId, LastSessionReport } from '../../lib/ipc'
import { Alert, Badge, Group, SegmentedControl, Stack, Text, VisuallyHidden } from '@mantine/core'
import { useT } from '../../i18n'
import { lastSessionCounts, type SessionCount } from '../../domain/labs'
import InfoTip from '../../ui/InfoTip'
import { Panel, PanelTable } from '../../ui/Panel'
import { useBetaStates } from './useBetaStates'
import type { Log } from '../../app/useActivityLog'
import './LabsPane.css'

type T = ReturnType<typeof useT>

const CHOICES: { value: BetaChoice; label: (t: T) => string }[] = [
  { value: 'observe', label: (t) => t('labs.observe') },
  { value: 'enforce', label: (t) => t('labs.enforce') },
]
const VERBS: Record<SessionCount['verb'], (t: T, count: number) => string> = {
  blocked: (t, count) => t('labs.lastBlocked', { count }),
  would: (t, count) => t('labs.lastWould', { count }),
  recorded: (t, count) => t('labs.lastRecorded', { count }),
}

const QUIET = { c: 'dimmed', fz: 'var(--fs-hint)' }

function LastSessionCell({ counts }: { counts: SessionCount[] | null }) {
  const t = useT()
  if (!counts) {
    return (
      <Text span className="labs-last" {...QUIET}>
        <span aria-hidden="true">—</span> <VisuallyHidden component="span">{t('labs.lastNone')}</VisuallyHidden>
      </Text>
    )
  }
  return (
    <Text span className="labs-last" {...QUIET}>
      {counts.map(({ verb, count }) => VERBS[verb](t, count)).join(', ')}
    </Text>
  )
}

const SEGMENT_CLASSES = { root: 'labs-seg', input: 'labs-seg-input', label: 'labs-seg-label' }

interface Props {
  dir: string | null
  lock?: string | null
  reloadKey?: unknown
  lastSession?: LastSessionReport | null
  beforeWrite?: () => Promise<unknown>
  log: Log
}

export default function LabsPane({ dir, lock = null, reloadKey, lastSession = null, beforeWrite = async () => {}, log }: Props) {
  const t = useT()
  const uid = useId()
  const { rows, choose } = useBetaStates({ dir, locked: lock !== null, reloadKey, log, beforeWrite })

  const tableRows = (rows ?? []).map((row) => {
    const { id } = row
    const nameId = `${uid}-${id}-name`
    return {
      id,
      protection: (
        <Stack gap={2} miw={0} data-beta={id}>
          <Group gap={6} wrap="nowrap" miw={0}>
            <Text span className="labs-name" id={nameId} miw={0}>
              {t(`labs.name.${id}`)}
            </Text>
            <InfoTip topic={t(`labs.name.${id}`)}>{t(`labs.tip.${id}`)}</InfoTip>
          </Group>
          <Text span className="labs-id" ff="monospace" style={{ whiteSpace: 'nowrap' }} {...QUIET}>
            {id}
          </Text>
        </Stack>
      ),
      mode: row.locked ? (
        <Badge color="var(--text-3)">{t('labs.offInConf')}</Badge>
      ) : (
        <SegmentedControl<BetaChoice>
          size="xs"
          aria-labelledby={nameId}
          name={`${uid}-${id}`}
          classNames={SEGMENT_CLASSES}
          data={CHOICES.map(({ value, label }) => ({ value, label: label(t) }))}
          value={row.mode === 'enforce' ? 'enforce' : 'observe'}
          onChange={(value) => choose(id, value)}
        />
      ),
      last: <LastSessionCell counts={lastSessionCounts(row, lastSession)} />,
    }
  })
  return (
    <Panel
      title={t('labs.title')}
      actions={
        <Text span {...QUIET}>
          {t('labs.intro')}
        </Text>
      }
    >
      {lock && (
        <Alert className="pane-lock" color="warn" role="note" mx="md" my="sm" py="sm">
          {lock}
        </Alert>
      )}
      {rows && (
        <PanelTable
          className="labs-table"
          columns={[
            { key: 'protection', label: t('labs.colProtection') },
            { key: 'mode', label: t('labs.colMode') },
            { key: 'last', label: t('labs.colLast') },
          ]}
          rows={tableRows}
        />
      )}
    </Panel>
  )
}
