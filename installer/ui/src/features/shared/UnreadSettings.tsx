// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { Button, Group, Text } from '@mantine/core'
import { useT } from '../../i18n'

export default function UnreadSettings({ onRetry }: { onRetry: () => void }) {
  const t = useT()
  return (
    <Group component="span" gap="sm" justify="space-between" wrap="nowrap">
      <Text span inherit>
        {t('settings.unread')}
      </Text>
      <Button size="xs" onClick={onRetry}>
        {t('action.retry')}
      </Button>
    </Group>
  )
}
