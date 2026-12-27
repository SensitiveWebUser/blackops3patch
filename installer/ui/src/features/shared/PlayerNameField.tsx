// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { TextInput } from '@mantine/core'
import type { PatchConfig } from '../../lib/ipc'
import { useT } from '../../i18n'
import { focusLeft } from '../../lib/focus'
import { utf8Length } from '../../lib/trim'
import { Field } from '../../ui/Fields'
import { nearCap, useByteCap } from './useByteCap'

const COUNT_BESIDE = {
  root: { display: 'flex', alignItems: 'center', gap: 10 },
  wrapper: { flex: 1, minWidth: 0 },
  description: { margin: 0 },
} as const

interface Props {
  cfg: PatchConfig
  onEdit: (patch: PatchConfig) => void
  onTrim: (key: keyof PatchConfig) => void
  max?: number | undefined
  disabled?: boolean
  row?: boolean
}

export default function PlayerNameField({ cfg, onEdit, onTrim, max, disabled = false, row = false }: Props) {
  const t = useT()
  const { ref: capRef, onValueChange } = useByteCap(max, (v) => onEdit({ playername: v }))
  const used = utf8Length(cfg.playername ?? '')
  const showCounter = max && (row || nearCap(used, max))
  return (
    <Field row={row} label={t('online.playerName')} info={t('online.playerNameInfo')}>
      {(id) => (
        <TextInput
          id={id}
          ref={capRef}
          description={showCounter ? <span className="field-counter">{t('field.counter', { used, max })}</span> : undefined}
          {...(row && { className: 'field-count', styles: COUNT_BESIDE })}
          value={cfg.playername ?? ''}
          disabled={disabled}
          onChange={(e) => onValueChange(e.currentTarget.value)}
          onBlur={(e) => {
            if (focusLeft(e)) onTrim('playername')
          }}
        />
      )}
    </Field>
  )
}
