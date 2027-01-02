// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { Fragment, useEffect, useId, useRef, useState } from 'react'
import { Button } from '@mantine/core'
import * as ipc from '../../lib/ipc'
import { errorText, type AppInfo, type OpenTarget } from '../../lib/ipc'
import { useT } from '../../i18n'
import { Row } from '../../ui/Panel'
import TextBlock from '../../ui/TextBlock'
import { useLatestAsk } from './useLatestAsk'

function LogTail({ id, file, text }: { id: string; file: string; text: string }) {
  const t = useT()
  const box = useRef<HTMLPreElement>(null)
  useEffect(() => {
    const el = box.current
    if (!el) return
    el.scrollTop = el.scrollHeight
    el.scrollIntoView({ block: 'nearest' })
  }, [text])
  return (
    <TextBlock ref={box} id={id} label={file} className="diag-tail" aria-live="off" mx="var(--pad)" mb="md">
      {text === '' ? t('diag.empty') : text}
    </TextBlock>
  )
}

const keptAfterRemoval = <T extends { target: OpenTarget }>(shown: T | null) => (shown?.target === 'InstallerLog' ? shown : null)

type Props = { info: AppInfo; dir: string | null; locked: boolean; removed: boolean }

/** An elevated copy must have no Open buttons. `removed`: the patch is not in the folder; only the installer's own log stays open. */
export default function LogFiles({ info, dir, locked, removed }: Props) {
  const t = useT()
  const [tail, setTail] = useState<{ target: OpenTarget; text: string } | null>(null)
  const [failed, setFailed] = useState<{ target: OpenTarget; error: unknown } | null>(null)
  const tailId = useId()
  const showAsk = useLatestAsk(dir)
  const openAsk = useLatestAsk(dir)

  useEffect(() => {
    if (!removed) return
    setTail(keptAfterRemoval)
    setFailed(keptAfterRemoval)
  }, [removed])

  const show = async (target: OpenTarget) => {
    const mine = showAsk.next()
    const [text, failure] = await ipc.readLogTail(dir, target).then(
      (text) => [{ target, text }, null] as const,
      (error: unknown) => [null, { target, error }] as const,
    )
    if (!showAsk.isCurrent(mine)) return
    setTail(text)
    setFailed(failure)
  }
  const hide = () => {
    showAsk.next()
    setTail(null)
  }
  const open = async (target: OpenTarget) => {
    const mine = openAsk.next()
    const failure = await ipc.openTarget(dir, target).then(
      () => null,
      (error: unknown) => ({ target, error }),
    )
    if (openAsk.isCurrent(mine)) setFailed(failure)
  }

  const logs: [OpenTarget, string, string, boolean][] = [
    ['TraceLog', info.trace_log, t('diag.traceHint'), false],
    ['CrashLog', info.crash_log, t('diag.crashHint'), false],
    ['InstallerLog', info.installer_log, t('diag.installerHint'), true],
  ]
  return (
    <>
      {logs.map(([target, file, hint, always]) => {
        const shown = tail?.target === target
        return (
          <Fragment key={target}>
            <Row label={<span className="mono">{file}</span>} hint={hint}>
              <Button
                size="xs"
                disabled={locked && !always && !shown}
                aria-expanded={shown}
                aria-controls={shown ? tailId : undefined}
                aria-label={shown ? t('diag.hide', { file }) : t('diag.show', { file })}
                onClick={() => (shown ? hide() : show(target))}
              >
                {shown ? t('action.hide') : t('action.show')}
              </Button>
              {!info.elevated && (
                <Button size="xs" disabled={locked && !always} aria-label={t('diag.open', { file })} onClick={() => open(target)}>
                  {t('action.open')}
                </Button>
              )}
            </Row>
            {shown && <LogTail id={tailId} file={file} text={tail.text} />}
            {failed?.target === target && (
              <p className="panel-sub failure" role="alert">
                {errorText(failed.error)}
              </p>
            )}
          </Fragment>
        )
      })}
    </>
  )
}
