// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { TextInput } from '@mantine/core'
import { useT } from '../../i18n'
import CopyButton from '../../ui/CopyButton'
import { Field } from '../../ui/Fields'

export default function LaunchOptionField({ value, proxy, row = false }: { value: string | null; proxy: string; row?: boolean }) {
  const t = useT()
  if (!value) return null
  return (
    <Field row={row} label={t('install.launchOption')} info={t('install.launchOptionInfo', { proxy })}>
      {(id) => (
        <TextInput
          id={id}
          description={t('install.launchOptionHint')}
          value={value}
          readOnly
          data-monospace
          onFocus={(e) => e.currentTarget.select()}
          inputContainer={(input) => (
            <div className="row-ctl">
              {input}
              <CopyButton value={value} />
            </div>
          )}
        />
      )}
    </Field>
  )
}
