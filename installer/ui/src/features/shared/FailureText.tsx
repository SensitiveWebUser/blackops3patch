// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import clsx from 'clsx'
import { useEffect, useRef } from 'react'
import type { FailedAction, Failure } from '../../app/useInstaller'
import { useT, type Translate } from '../../i18n'
import { errorText } from '../../lib/ipc'

function reasonOf(t: Translate, { error, elevation }: Failure) {
  if (elevation === 'refused') return t('error.elevateRefused')
  if (elevation === 'failed') return t('error.elevateFailed', { reason: errorText(error) })
  return errorText(error)
}

interface Props {
  failure: Failure | null
  of?: readonly FailedAction[]
  className?: string
}

/** `of`: the only actions whose failure is shown here. */
export default function FailureText({ failure, of, className }: Props) {
  const t = useT()
  const box = useRef<HTMLParagraphElement>(null)
  useEffect(() => {
    box.current?.scrollIntoView({ block: 'nearest' })
  }, [failure])
  if (!failure || (of && !of.includes(failure.action))) return null
  return (
    <p ref={box} className={clsx('failure', className)} role="alert">
      <strong>{t(`failed.${failure.action}`)}</strong> {reasonOf(t, failure)}
    </p>
  )
}
