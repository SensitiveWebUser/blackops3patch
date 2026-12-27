// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { useEffect, useState } from 'react'
import { Code, Group, Text, VisuallyHidden } from '@mantine/core'
import * as ipc from '../../lib/ipc'
import type { AppInfo, OpenTarget } from '../../lib/ipc'
import type { CSSProperties } from 'react'
import { useT } from '../../i18n'
import { Button } from '@mantine/core'
import { PanelTable } from '../../ui/Panel'
import { useLatestAsk } from './useLatestAsk'

const WRAP: CSSProperties = { whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }

export default function LogFiles({ info, dir, locked, elevated }: { info: AppInfo; dir: string | null; locked: boolean; elevated: boolean }) {
  const t = useT()
  const [tail, setTail] = useState<{ file: string; text: string } | null>(null)
  const [error, setError] = useState<string | null>(null)
  const showAsk = useLatestAsk(dir)
  const openAsk = useLatestAsk(dir)

  useEffect(() => {
    setTail(null)
    setError(null)
  }, [dir])

  const show = async (target: OpenTarget, file: string) => {
    const mine = showAsk.next()
    try {
      const text = await ipc.readLogTail(dir, target)
      if (showAsk.isCurrent(mine)) {
        setTail({ file, text })
        setError(null)
      }
    } catch (e) {
      if (showAsk.isCurrent(mine)) {
        setTail(null)
        setError(ipc.errorText(e))
      }
    }
  }
  const open = async (target: OpenTarget) => {
    const mine = openAsk.next()
    try {
      await ipc.openTarget(dir, target)
      if (openAsk.isCurrent(mine)) setError(null)
    } catch (e) {
      if (openAsk.isCurrent(mine)) setError(ipc.errorText(e))
    }
  }

  const logs: [OpenTarget, string, boolean][] = [
    ['TraceLog', info.trace_log, false],
    ['CrashLog', info.crash_log, false],
    ['InstallerLog', info.installer_log, true],
  ]
  const rows = logs.map(([target, file, always]) => ({
    id: target,
    file: (
      <Text span ff="monospace" fz="var(--fs-hint)">
        {file}
      </Text>
    ),
    actions: (
      <Group gap="xs" justify="flex-end" wrap="nowrap">
        <Button disabled={locked && !always} aria-label={t('diag.show', { file })} onClick={() => show(target, file)}>
          {t('action.show')}
        </Button>
        {!elevated && (
          <Button disabled={locked && !always} aria-label={t('diag.open', { file })} onClick={() => open(target)}>
            {t('action.open')}
          </Button>
        )}
      </Group>
    ),
  }))

  return (
    <>
      <PanelTable
        columns={[
          { key: 'file', label: t('diag.logFile') },
          { key: 'actions', label: <VisuallyHidden component="span">{t('diag.actions')}</VisuallyHidden>, align: 'end' },
        ]}
        rows={rows}
      />
      {error && (
        <p className="panel-sub panel-error" role="alert">
          {error}
        </p>
      )}
      {tail && (
        <div className="panel-sub">
          <Code block className="diag-tail" role="group" aria-label={tail.file} tabIndex={0} aria-live="off" color="var(--bg)" mah="14rem" bd="1px solid var(--line)" style={WRAP}>
            {tail.text === '' ? t('diag.empty') : tail.text}
          </Code>
        </div>
      )}
    </>
  )
}
