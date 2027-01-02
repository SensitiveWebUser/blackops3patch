// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { useState } from 'react'
import { Button, PasswordInput } from '@mantine/core'
import { useT } from '../../i18n'
import { focusLeft } from '../../lib/focus'
import { clipboardWriteSecret } from '../../lib/ipc'
import { generatePassword, isShortPassword } from '../../lib/password'
import { utf8Length } from '../../lib/trim'
import CopyButton from '../../ui/CopyButton'
import { Row } from '../../ui/Panel'
import type { SettingsForm } from './form'
import { nearCap, useByteCap } from './useByteCap'

const SECRET = { innerInput: { fontFamily: 'var(--font-mono)', fontSize: 'var(--fs-xs)' } }
const SECRET_MASKED = { innerInput: { ...SECRET.innerInput, letterSpacing: '0.16em' } }

/** Keeps `text` out of the clipboard history. Must never fall back to a plain copy. */
const copySecret = (text: string) => clipboardWriteSecret(text).then(() => true)

export default function PasswordField({ form: { cfg, edit, trimField, limits, off } }: { form: SettingsForm }) {
  const t = useT()
  const max = limits?.password_max
  const { ref: capRef, onValueChange } = useByteCap(max, (v) => edit({ networkpassword: v }))
  const [visible, setVisible] = useState(false)
  const value = cfg.networkpassword ?? ''
  const used = utf8Length(value)
  const hint = max && nearCap(used, max) ? t('field.counter', { used, max }) : isShortPassword(value) ? t('online.passwordShort') : t('online.passwordHint')
  const generate = () => {
    edit({ networkpassword: generatePassword() }, { now: true })
    setVisible(true)
  }
  return (
    <Row wide label={t('online.password')} info={t('online.passwordInfo')}>
      {(id) => (
        <PasswordInput
          id={id}
          className="field-input"
          ref={capRef}
          description={hint}
          value={value}
          placeholder={off ? undefined : t('online.passwordNone')}
          disabled={off}
          visible={visible}
          onVisibilityChange={setVisible}
          visibilityToggleFocusable
          visibilityToggleButtonProps={{ 'aria-label': visible ? t('action.hide') : t('action.show'), 'aria-pressed': undefined }}
          autoComplete="off"
          autoCorrect="off"
          autoCapitalize="none"
          spellCheck={false}
          styles={value === '' ? {} : visible ? SECRET : SECRET_MASKED}
          onChange={(e) => onValueChange(e.currentTarget.value)}
          inputContainer={(input) => (
            <div
              className="row-ctl"
              onBlur={(e) => {
                if (focusLeft(e)) trimField('networkpassword')
              }}
            >
              {input}
              <Button disabled={off} onClick={generate}>
                {t('action.generate')}
              </Button>
              <CopyButton value={value} onCopy={copySecret} disabled={off || value === ''} icon={false} />
            </div>
          )}
        />
      )}
    </Row>
  )
}
