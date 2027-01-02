// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { TextInput } from '@mantine/core'
import { useT } from '../../i18n'
import { focusLeft } from '../../lib/focus'
import { utf8Length } from '../../lib/trim'
import { Row } from '../../ui/Panel'
import type { SettingsForm } from './form'
import { useByteCap } from './useByteCap'

export default function PlayerNameField({ form: { cfg, edit, trimField, limits, off } }: { form: SettingsForm }) {
  const t = useT()
  const max = limits?.playername_max
  const { ref: capRef, onValueChange } = useByteCap(max, (v) => edit({ playername: v }))
  const value = cfg.playername ?? ''
  return (
    <Row wide label={t('online.playerName')} info={t('online.playerNameInfo')}>
      {(id) => (
        <TextInput
          id={id}
          className="field-input field-count"
          ref={capRef}
          description={max && t('field.counter', { used: utf8Length(value), max })}
          value={value}
          disabled={off}
          onChange={(e) => onValueChange(e.currentTarget.value)}
          onBlur={(e) => {
            if (focusLeft(e)) trimField('playername')
          }}
        />
      )}
    </Row>
  )
}
