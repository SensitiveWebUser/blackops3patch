// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import type { Busy, Failure } from '../../app/useInstaller'
import { errorText, type ModAnswer } from '../../lib/ipc'
import { useT } from '../../i18n'
import ActionButton from '../../ui/ActionButton'
import CopyButton from '../../ui/CopyButton'
import PaneNote from '../../ui/PaneNote'
import { Panel, Row } from '../../ui/Panel'
import { busyProps } from '../shared/busyProps'
import FailureText from '../shared/FailureText'

interface Props {
  answers: ModAnswer[]
  error: unknown
  onRetry: () => void
  failure: Failure | null
  onClear: (sha256: string) => void
  onClearAll: () => void
  busy: Busy | null
}

export default function ModAnswersPanel({ answers, error, onRetry, failure, onClear, onClearAll, busy }: Props) {
  const t = useT()
  const wait = busyProps(busy, 'mods')
  return (
    <Panel
      title={t('mods.title')}
      info={t('mods.info')}
      actions={
        answers.length > 0 && (
          <ActionButton size="xs" {...wait} onClick={onClearAll}>
            {t('mods.clearAll')}
          </ActionButton>
        )
      }
    >
      <FailureText className="panel-sub" failure={failure} of={['mods']} />
      {error !== undefined ? (
        <PaneNote error action={t('action.retry')} onAction={onRetry}>
          {t('mods.loadFailed', { reason: errorText(error) })}
        </PaneNote>
      ) : (
        answers.length === 0 && <p className="panel-sub field-hint">{t('mods.empty')}</p>
      )}
      {answers.map((a) => {
        const name = a.name || t('mods.unnamed')
        const allowed = a.answer === 'allow'
        return (
          <Row
            key={a.sha256}
            label={<span className={a.name ? 'mono mod-file' : undefined}>{name}</span>}
            hint={<span data-tone={allowed ? 'ok' : undefined}>{allowed ? t('mods.allowed') : t('mods.denied')}</span>}
          >
            <CopyButton size="xs" icon={false} value={a.sha256} label={t('mods.copyHash')} ariaLabel={t('mods.copyHashNamed', { name })} />
            <ActionButton size="xs" {...wait} aria-label={t('mods.forgetNamed', { name })} onClick={() => onClear(a.sha256)}>
              {t('mods.forget')}
            </ActionButton>
          </Row>
        )
      })}
    </Panel>
  )
}
