// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { useState } from 'react'
import { Button, PasswordInput } from '@mantine/core'
import type { PatchConfig } from '../../lib/ipc'
import type { EditOptions } from '../../app/useSettings'
import { useT } from '../../i18n'
import { focusLeft } from '../../lib/focus'
import { generatePassword, isShortPassword } from '../../lib/password'
import { capUtf8, utf8Length } from '../../lib/trim'
import CopyButton from '../../ui/CopyButton'
import { Field } from '../../ui/Fields'
import { nearCap, useByteCap } from './useByteCap'

const SECRET = { innerInput: { fontFamily: 'var(--font-mono)', fontSize: 'var(--fs-xs)' } }
const SECRET_MASKED = { innerInput: { ...SECRET.innerInput, letterSpacing: '0.16em' } }

interface Props {
  cfg: PatchConfig
  onEdit: (patch: PatchConfig, options?: EditOptions) => void
  onTrim: (key: keyof PatchConfig) => void
  onCopy?: ((text: string) => unknown) | undefined
  max?: number | undefined
  disabled?: boolean
  row?: boolean
}

export default function PasswordField({ cfg, onEdit, onTrim, onCopy, max, disabled = false, row = false }: Props) {
  const t = useT()
  const { ref: capRef, onValueChange } = useByteCap(max, (v) => onEdit({ networkpassword: v }))
  const [visible, setVisible] = useState(false)
  const value = cfg.networkpassword ?? ''
  const used = utf8Length(value)
  const nearlyFull = max && nearCap(used, max)
  const note = nearlyFull ? <span className="field-counter">{t('field.counter', { used, max })}</span> : isShortPassword(value) ? t('online.passwordShort') : undefined
  return (
    <Field row={row} label={t('online.password')} info={`${t('online.passwordHint')} ${t('online.passwordInfo')}`}>
      {(id) => (
        <PasswordInput
          id={id}
          ref={capRef}
          description={note}
          classNames={{ description: 'password-note' }}
          value={value}
          disabled={disabled}
          visible={visible}
          onVisibilityChange={setVisible}
          visibilityToggleFocusable
          visibilityToggleButtonProps={{ 'aria-label': visible ? t('action.hide') : t('action.show'), 'aria-pressed': undefined }}
          autoComplete="off"
          autoCorrect="off"
          autoCapitalize="none"
          spellCheck={false}
          styles={visible ? SECRET : SECRET_MASKED}
          onChange={(e) => onValueChange(e.currentTarget.value)}
          inputContainer={(input) => (
            <div
              className="row-ctl"
              onBlur={(e) => {
                if (focusLeft(e)) onTrim('networkpassword')
              }}
            >
              {input}
              <Button
                disabled={disabled}
                onClick={() => {
                  const made = generatePassword()
                  onEdit({ networkpassword: max ? capUtf8(made, max) : made }, { now: true })
                  setVisible(true)
                }}
              >
                {t('action.generate')}
              </Button>
              <CopyButton value={value} onCopy={onCopy} disabled={disabled || value.length === 0} icon={false} />
            </div>
          )}
        />
      )}
    </Field>
  )
}
