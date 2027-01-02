// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { Accordion, Box, Group, Stack, Text } from '@mantine/core'
import type { CSSProperties } from 'react'
import type { CrashEntry, CrashLogReport } from '../../lib/ipc'
import { useT } from '../../i18n'
import { CULPRIT_NONE, CULPRIT_UNCHECKED, SCRIPT_CLIENT } from '../../lib/ipc'

const QUIET = { c: 'var(--text-2)', fz: 'var(--fs-hint)' }
const LIST: CSSProperties = { listStyle: 'none' }
const FIELDS: CSSProperties = { display: 'grid', gridTemplateColumns: 'max-content minmax(0, 1fr)', gap: '2px var(--sp-2)' }

const OLDER = 5
const FLUSH = { content: { paddingTop: 'var(--sp-2)' } }

function Entry({ entry: e }: { entry: CrashEntry }) {
  const t = useT()
  return (
    <Stack component="li" className="crash-entry" gap={2}>
      <Group component="p" gap="xs" m={0}>
        <Text span fw={600}>
          {headline(t, e)}
        </Text>
        {e.exception && (
          <Text span {...QUIET}>
            {e.exception}
          </Text>
        )}
      </Group>
      <Text {...QUIET}>
        {e.time_secs != null ? t.date(e.time_secs * 1000) : t('crash.timeUnknown')}
        {e.version && <> · {t('crash.version', { version: e.version })}</>}
      </Text>
      <Box component="dl" m={0} fz="var(--fs-hint)" style={FIELDS}>
        {e.module && <Field label={t('crash.module')} value={e.module} />}
        {e.culprit && <Field label={t('crash.culprit')} {...culprit(e.culprit, t)} />}
        {e.script_message && <Field label={t('crash.message')} value={e.script_message} />}
        {e.panic && <Field label={t('crash.message')} value={e.panic} />}
      </Box>
    </Stack>
  )
}

export default function CrashLog({ report }: { report: CrashLogReport }) {
  const t = useT()
  const [newest, ...rest] = report.entries
  if (!newest) return <Text>{t('crash.none')}</Text>
  const older = rest.slice(0, OLDER)
  const more = report.more || rest.length > older.length
  return (
    <Stack gap="sm">
      <Stack component="ol" aria-label={t('diag.crashes')} m={0} p={0} style={LIST}>
        <Entry entry={newest} />
      </Stack>
      {older.length > 0 && (
        <Accordion chevronPosition="left" chevronIconSize={12} styles={FLUSH}>
          <Accordion.Item value="older">
            <Accordion.Control>{t('crash.older', { count: older.length })}</Accordion.Control>
            <Accordion.Panel>
              <Stack component="ol" gap="md" m={0} p={0} style={LIST}>
                {older.map((entry, i) => (
                  <Entry key={i} entry={entry} />
                ))}
              </Stack>
              {more && (
                <Text mt="sm" {...QUIET}>
                  {t('crash.more', { count: older.length + 1 })}
                </Text>
              )}
            </Accordion.Panel>
          </Accordion.Item>
        </Accordion>
      )}
    </Stack>
  )
}

function headline(t: ReturnType<typeof useT>, e: CrashEntry) {
  if (e.panic) return t('crash.panic')
  if (e.script === SCRIPT_CLIENT) return t('crash.scriptClient')
  if (e.script) return t('crash.scriptServer')
  if (e.code) return t('crash.exception', { code: e.code })
  return t('crash.unknown')
}

function culprit(said: string, t: ReturnType<typeof useT>) {
  if (said === CULPRIT_NONE) return { value: t('crash.culpritNone'), mono: false }
  if (said === CULPRIT_UNCHECKED) return { value: t('crash.culpritUnchecked'), mono: false }
  return { value: said }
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
