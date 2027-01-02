// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { Alert, Group } from '@mantine/core'
import type { ReactNode } from 'react'
import ActionButton from './ActionButton'

interface Props {
  children: ReactNode
  error?: boolean
  action?: string
  busy?: { loading: boolean; disabled: boolean }
  onAction?: (() => void) | undefined
}

export default function PaneNote({ children, error = false, action, busy, onAction }: Props) {
  return (
    <Alert className="pane-lock" color={error ? 'danger' : 'warn'} role={error ? 'alert' : 'note'} py="sm">
      <Group gap="sm" justify="space-between" wrap="nowrap">
        <span>{children}</span>
        {onAction && (
          <ActionButton size="xs" {...busy} onClick={onAction}>
            {action}
          </ActionButton>
        )}
      </Group>
    </Alert>
  )
}
