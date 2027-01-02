// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { Accordion, Alert, Code, Group, Text } from '@mantine/core'
import { IconCheck } from '@tabler/icons-react'
import type { GameBuild } from '../../lib/ipc'
import CopyButton from '../../ui/CopyButton'
import { formatBuildReport } from '../../lib/format'
import { useT } from '../../i18n'

const REPORT_STYLES = { content: { display: 'flex', alignItems: 'flex-start', gap: 'var(--sp-2)', minWidth: 0 } }

export function SupportedBuild() {
  const t = useT()
  return (
    <Group gap={6} c="var(--text-2)" fz="var(--fs-hint)">
      <IconCheck size={16} color="var(--ok-text)" aria-hidden />
      {t('build.supported')}
    </Group>
  )
}

export default function BuildNotice({ build, untitled = false }: { build: GameBuild | null; untitled?: boolean }) {
  const t = useT()
  if (!build || build.supported) return null
  const report = formatBuildReport(build)
  return (
    <Alert className="build-warn" color="danger" role="note" title={untitled ? undefined : t('build.unsupportedTitle')} py="sm" miw={0}>
      <Text inherit c="var(--text)">
        {t('build.unsupportedBody')}
      </Text>
      <Accordion chevronPosition="left" chevronIconSize={12} mt="sm" styles={REPORT_STYLES}>
        <Accordion.Item value="report">
          <Accordion.Control>{t('build.reportDetails')}</Accordion.Control>
          <Accordion.Panel>
            <Code block flex={1} miw={0} p={0} bg="transparent" c="inherit" fz="xs" style={{ whiteSpace: 'pre', userSelect: 'text' }}>
              {report}
            </Code>
            <CopyButton size="xs" value={report} />
          </Accordion.Panel>
        </Accordion.Item>
      </Accordion>
    </Alert>
  )
}
