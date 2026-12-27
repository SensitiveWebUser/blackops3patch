// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { Accordion, Alert, Code, Text } from '@mantine/core'
import type { GameBuild } from '../../lib/ipc'
import CopyButton from '../../ui/CopyButton'
import { formatBuildReport } from '../../lib/format'
import { useT } from '../../i18n'

interface Props {
  build: GameBuild | null | undefined
  quiet?: boolean
  onCopy?: ((text: string) => unknown) | undefined
}

const SMALL = { fz: 'xs' } as const
const REPORT_STYLES = {
  control: { fontSize: 'var(--fs-xs)' },
  content: { display: 'flex', alignItems: 'flex-start', gap: 'var(--sp-2)', minWidth: 0 },
}

export default function BuildNotice({ build, quiet = false, onCopy }: Props) {
  const t = useT()
  if (!build) return null
  if (build.supported) {
    return quiet ? (
      <Text c="var(--text-2)" fz="var(--fs-hint)">
        {t('build.supported')}
      </Text>
    ) : null
  }
  const report = formatBuildReport(build) ?? ''
  return (
    <Alert className="build-warn" color="warn" role="note" title={t('build.unsupportedTitle')} py="sm" miw={0}>
      <Text className="build-warn-body" {...SMALL} mb="xs">
        {t('build.unsupportedBody')}
      </Text>
      <Accordion chevronPosition="left" chevronIconSize={12} styles={REPORT_STYLES}>
        <Accordion.Item value="report">
          <Accordion.Control>{t('build.reportDetails')}</Accordion.Control>
          <Accordion.Panel>
            <Code block flex={1} miw={0} p={0} bg="transparent" c="inherit" {...SMALL} style={{ whiteSpace: 'pre', userSelect: 'text' }}>
              {report}
            </Code>
            <CopyButton size="xs" value={report} onCopy={onCopy} />
          </Accordion.Panel>
        </Accordion.Item>
      </Accordion>
    </Alert>
  )
}
