// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { useState } from 'react'
import { Button } from '@mantine/core'
import { useTimeout } from '@mantine/hooks'
import { IconCheck, IconCopy } from '@tabler/icons-react'
import type { MantineSize } from '@mantine/core'
import type { ReactNode } from 'react'
import { copyText } from '../lib/clipboard'
import { useT } from '../i18n'

type OnCopy = (value: string) => unknown

/**
 * Compared strictly: an onCopy that forgets to return its result shows "Copy failed", never a false
 * "Copied". Module-level: React Compiler 1.0 cannot compile a conditional inside a try.
 */
async function attemptCopy(onCopy: OnCopy | undefined, text: string) {
  try {
    return onCopy ? (await onCopy(text)) === true : await copyText(text)
  } catch {
    return false
  }
}

type CopyButtonProps = ({ value: string; onCopy?: OnCopy | undefined } | { value?: undefined; onCopy: OnCopy }) & {
  label?: ReactNode
  ariaLabel?: string
  size?: MantineSize
  disabled?: boolean
  icon?: boolean
}

export default function CopyButton({ value, label, ariaLabel, onCopy, icon = true, ...button }: CopyButtonProps) {
  const t = useT()
  const [state, setState] = useState<'idle' | 'copied' | 'failed'>('idle')
  const idle = useTimeout(() => setState('idle'), 1200)

  const onClick = async () => {
    const ok = await attemptCopy(onCopy, value ?? '')
    setState(ok ? 'copied' : 'failed')
    idle.clear()
    idle.start()
  }

  return (
    <Button
      {...button}
      aria-label={ariaLabel}
      leftSection={icon && (state === 'copied' ? <IconCheck size={16} aria-hidden /> : <IconCopy size={16} aria-hidden />)}
      onClick={onClick}
    >
      {state === 'copied' ? t('action.copied') : state === 'failed' ? t('action.copyFailed') : (label ?? t('action.copy'))}
    </Button>
  )
}
