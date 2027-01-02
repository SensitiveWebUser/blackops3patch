// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { Group, Stack, Text } from '@mantine/core'
import type { LastSessionReport } from '../../lib/ipc'
import { useT } from '../../i18n'
import { SESSION_KEYS, START_KEYS, currentChecklist } from '../../domain/installState'
import InfoTip from '../../ui/InfoTip'

export default function LastSession({ report }: { report: LastSessionReport }) {
  const t = useT()
  const s = report.session
  const start = report.last_start
  if (start && !currentChecklist(report)) {
    return (
      <Stack gap="xs">
        <Text>{t(START_KEYS[start.outcome])}</Text>
        {start.outcome === 'degraded' && <Text>{t('protection.startDegradedTip')}</Text>}
      </Stack>
    )
  }
  if (s.kind !== 'checked') return <Text>{t(SESSION_KEYS[s.kind])}</Text>
  const { not_active: notActive, not_active_count: missing } = s
  const installed = report.installed_secs
  return (
    <Stack gap="xs">
      <Text>{missing === 0 ? t('session.allActive', { count: s.counted }) : t('session.someNotActive', { count: missing, total: s.counted })}</Text>
      {notActive.length > 0 && (
        <Stack component="ul" gap="xs" m={0} p={0} style={{ listStyle: 'none' }}>
          {notActive.map(({ id, reason }) => (
            <Group component="li" key={id} gap="sm" wrap="nowrap" miw={0}>
              <Text span ff="monospace" fz="sm" flex={1} miw={0}>
                {id}
              </Text>
              <InfoTip topic={id}>{reason}</InfoTip>
            </Group>
          ))}
        </Stack>
      )}
      {s.rows_missing && <Text>{t('session.rowsMissing')}</Text>}
      {installed != null && !report.launch_option_confirmed && <Text>{(report.log_modified_secs ?? 0) < installed ? t('session.beforeInstall') : t('session.stale')}</Text>}
    </Stack>
  )
}
