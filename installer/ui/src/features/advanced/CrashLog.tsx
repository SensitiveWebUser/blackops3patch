// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { Box, Group, Stack, Text } from '@mantine/core'
import type { CSSProperties } from 'react'
import type { CrashEntry, CrashLogReport } from '../../lib/ipc'
import { useT } from '../../i18n'
import { CULPRIT_NONE } from '../../lib/ipc'

const QUIET = { c: 'var(--text-2)', fz: 'var(--fs-hint)' }
const LIST: CSSProperties = { overflow: 'auto', listStyle: 'none' }
const FIELDS: CSSProperties = { display: 'grid', gridTemplateColumns: 'max-content minmax(0, 1fr)', gap: '2px var(--sp-2)' }

export default function CrashLog({ report, now = Date.now() }: { report: CrashLogReport | null; now?: number }) {
  const t = useT()
  if (!report) return null
  const entries = report.entries ?? []
  if (entries.length === 0) return <Text>{t('crash.none')}</Text>
  return (
    <Stack gap="xs">
      <Stack component="ol" aria-label={t('diag.crashes')} tabIndex={0} gap="sm" mah="16rem" m={0} p={0} style={LIST}>
        {entries.map((e, i) => (
          <Stack component="li" key={i} className="crash-entry" gap={2}>
            <Group component="p" gap="xs" m={0}>
              <Text span fw={500}>
                {headline(t, e)}
              </Text>
              {e.exception && (
                <Text span {...QUIET}>
                  {e.exception}
                </Text>
              )}
            </Group>
            <Text {...QUIET}>
              {e.time_secs != null ? t.relative(e.time_secs * 1000, now) : t('crash.timeUnknown')}
              {e.version && <> · {t('crash.version', { version: e.version })}</>}
            </Text>
            <Box component="dl" m={0} fz="var(--fs-hint)" style={FIELDS}>
              {e.module && <Field label={t('crash.module')} value={e.module} />}
              {e.culprit && <Field label={t('crash.culprit')} value={e.culprit === CULPRIT_NONE ? t('crash.culpritNone') : e.culprit} mono={e.culprit !== CULPRIT_NONE} />}
              {e.script_message && <Field label={t('crash.message')} value={e.script_message} />}
              {e.panic && <Field label={t('crash.message')} value={e.panic} />}
            </Box>
          </Stack>
        ))}
      </Stack>
      {report.more && <Text {...QUIET}>{t('crash.more', { count: entries.length })}</Text>}
    </Stack>
  )
}

function headline(t: ReturnType<typeof useT>, e: CrashEntry) {
  if (e.panic) return t('crash.panic')
  if (e.script === 'Client') return t('crash.scriptClient')
  if (e.script) return t('crash.scriptServer')
  if (e.code) return t('crash.exception', { code: e.code })
  return t('crash.unknown')
}

function Field({ label, value, mono = true }: { label: string; value: string; mono?: boolean }) {
  return (
    <>
      <Box component="dt" c="var(--text-2)">
        {label}
      </Box>
      <Box component="dd" m={0} {...(mono && { ff: 'monospace' })} style={{ overflowWrap: 'anywhere' }}>
        {value}
      </Box>
    </>
  )
}
