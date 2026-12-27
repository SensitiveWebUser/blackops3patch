// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { Badge, Button, Group, Text, VisuallyHidden } from '@mantine/core'
import { IconCheck } from '@tabler/icons-react'
import type { CSSProperties } from 'react'
import type { ModAnswer } from '../../lib/ipc'
import { useT } from '../../i18n'
import CopyButton from '../../ui/CopyButton'
import { Panel, PanelTable } from '../../ui/Panel'

const DIVIDER: CSSProperties = { borderTop: '1px solid var(--line)' }

interface Props {
  answers: ModAnswer[]
  modifiedMs?: number | null
  confirm: (text: string) => Promise<boolean>
  onClear: (sha256: string) => void
  onClearAll: () => void
  onCopyHash?: (text: string) => unknown
  busy?: string | null
}

export default function ModAnswersPanel({ answers, modifiedMs = null, confirm, onClear, onClearAll, onCopyHash, busy = null }: Props) {
  const t = useT()
  const wait = { loading: busy === 'mods', disabled: busy !== null && busy !== 'mods' }
  const clearAll = async () => {
    if (await confirm(t('mods.clearAllConfirm', { count: answers.length }))) onClearAll()
  }
  const rows = answers.map((a) => {
    const name = a.name || t('mods.unnamed')
    return {
      id: a.sha256,
      library: a.name ? (
        <Text span className="mod-file" ff="monospace" fz="var(--fs-hint)">
          {name}
        </Text>
      ) : (
        <Text span c="dimmed">
          {name}
        </Text>
      ),
      answer:
        a.answer === 'allow' ? (
          <Badge color="var(--ok-text)" miw="max-content" leftSection={<IconCheck size={12} aria-hidden />}>
            {t('mods.allowed')}
          </Badge>
        ) : (
          <Badge color="var(--text-2)" miw="max-content">
            {t('mods.denied')}
          </Badge>
        ),
      actions: (
        <Group className="mod-actions" gap="xs" justify="flex-end">
          <CopyButton icon={false} value={a.sha256} label={t('mods.copyHash')} ariaLabel={t('mods.copyHashNamed', { name })} onCopy={onCopyHash} />
          <Button {...wait} aria-label={t('mods.forgetNamed', { name })} onClick={() => onClear(a.sha256)}>
            {t('mods.forget')}
          </Button>
        </Group>
      ),
    }
  })
  return (
    <Panel
      title={t('mods.title')}
      info={t('mods.info')}
      actions={
        answers.length > 0 && (
          <Button {...wait} onClick={clearAll}>
            {t('mods.clearAll')}
          </Button>
        )
      }
    >
      <PanelTable
        columns={[
          { key: 'library', label: t('mods.library') },
          { key: 'answer', label: t('mods.answer') },
          { key: 'actions', label: <VisuallyHidden component="span">{t('mods.actions')}</VisuallyHidden>, align: 'end' },
        ]}
        rows={rows}
        empty={t('mods.empty')}
      />
      {answers.length > 0 && modifiedMs != null && (
        <Text className="panel-sub" c="dimmed" fz="var(--fs-hint)" pt="sm" style={DIVIDER}>
          {t('mods.lastChanged', { when: t.relative(modifiedMs, Date.now()) })}
        </Text>
      )}
    </Panel>
  )
}
