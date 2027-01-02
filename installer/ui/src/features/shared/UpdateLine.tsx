// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { Button, Group, Text } from '@mantine/core'
import type { UpdateResult } from '../../app/useUpdateCheck'
import * as ipc from '../../lib/ipc'
import { useT } from '../../i18n'

interface Props {
  update: UpdateResult
  version: string | undefined
  onOpenRelease: (() => void) | undefined
}

export default function UpdateLine({ update, version = '', onOpenRelease }: Props) {
  const t = useT()
  const reason = ipc.errorText(update.error)
  return (
    <div className="update-line" role="status">
      {update.status === 'available' && (
        <Group gap="sm" justify="space-between">
          <Text inherit>{t('update.available', { tag: update.tag })}</Text>
          {onOpenRelease && (
            <Button size="xs" onClick={onOpenRelease}>
              {t('update.openRelease')}
            </Button>
          )}
        </Group>
      )}
      {update.status === 'current' && t('update.upToDate', { version })}
      {update.error != null && <p className="failure">{update.status === 'error' ? t('update.failed', { reason }) : t('update.openFailed', { reason })}</p>}
    </div>
  )
}
