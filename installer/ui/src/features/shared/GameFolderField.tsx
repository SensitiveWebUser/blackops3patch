// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { Button, Radio, Stack, TextInput } from '@mantine/core'
import type { ReactNode } from 'react'
import { useT } from '../../i18n'
import { Field } from '../../ui/Fields'

const PATH_RADIO = {
  body: { minWidth: 0 },
  labelWrapper: { minWidth: 0 },
  label: { overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap', fontFamily: 'var(--font-mono)', fontSize: 'var(--fs-xs)' },
} as const

interface Props {
  dir: string | null
  onBrowse: () => void
  busy: string | null | undefined
  primary?: boolean
  candidates?: string[]
  onChoose?: ((dir: string) => void) | undefined
  row?: boolean
  extra?: ReactNode
}

export default function GameFolderField({ dir, onBrowse, busy, primary = false, candidates = [], onChoose, row = false, extra = null }: Props) {
  const t = useT()
  return (
    <>
      <Field row={row} label={t('install.gameFolder')}>
        {(id) => (
          <TextInput
            id={id}
            value={dir ?? ''}
            placeholder={t('install.gameFolderPlaceholder')}
            title={dir ?? ''}
            readOnly
            data-monospace
            onFocus={(e) => e.currentTarget.select()}
            inputContainer={(input) => (
              <div className="row-ctl">
                {input}
                <Button variant={primary ? 'filled' : 'default'} onClick={onBrowse} loading={busy === 'browse'} disabled={busy != null && busy !== 'browse'}>
                  {t('action.browse')}
                </Button>
                {extra}
              </div>
            )}
          />
        )}
      </Field>

      {candidates.length > 1 && (
        <Radio.Group
          className={row ? 'panel-sub' : undefined}
          miw={0}
          label={t('folder.choose')}
          description={t('folder.foundMany', { count: candidates.length })}
          value={dir ?? ''}
          onChange={(c) => {
            if (busy == null) onChoose?.(c)
          }}
        >
          <Stack gap="xs" mt="xs">
            {candidates.map((c) => (
              <Radio key={c} size="md" value={c} label={<span title={c}>{c}</span>} styles={PATH_RADIO} />
            ))}
          </Stack>
        </Radio.Group>
      )}
    </>
  )
}
