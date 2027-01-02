// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { TextInput } from '@mantine/core'
import { useT } from '../../i18n'
import { copyText } from '../../lib/clipboard'
import CopyButton from '../../ui/CopyButton'
import { Row } from '../../ui/Panel'

interface Props {
  value: string | null
  proxy: string
  primary?: boolean
  onCopied?: () => void
}

export default function LaunchOptionField({ value, proxy, primary = false, onCopied }: Props) {
  const t = useT()
  const copy = async (text: string) => {
    const ok = await copyText(text)
    if (ok) onCopied?.()
    return ok
  }
  if (!value) return null
  return (
    <Row wide label={t('install.launchOption')} info={t('install.launchOptionInfo', { proxy })}>
      {(id) => (
        <TextInput
          id={id}
          className="field-input"
          description={t('install.launchOptionHint')}
          value={value}
          readOnly
          data-monospace
          onFocus={(e) => e.currentTarget.select()}
          inputContainer={(input) => (
            <div className="row-ctl">
              {input}
              <CopyButton value={value} variant={primary ? 'filled' : 'default'} onCopy={copy} />
            </div>
          )}
        />
      )}
    </Row>
  )
}
