// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { useLayoutEffect, useRef, type ComponentPropsWithoutRef } from 'react'
import { Button, type ButtonProps } from '@mantine/core'
import { focusIsLost, refocus } from '../lib/focus'

type Props = ButtonProps & Omit<ComponentPropsWithoutRef<'button'>, keyof ButtonProps>

/** Gets its keyboard focus back after its action. */
export default function ActionButton({ loading = false, disabled = false, ...rest }: Props) {
  const button = useRef<HTMLButtonElement>(null)
  const hadFocus = useRef(false)
  const off = loading || disabled

  useLayoutEffect(() => {
    if (off) {
      hadFocus.current = document.activeElement === button.current
      return
    }
    if (hadFocus.current && focusIsLost()) button.current?.focus()
    hadFocus.current = false
  }, [off])

  useLayoutEffect(() => {
    const el = button.current
    return () => {
      if (!hadFocus.current && document.activeElement !== el) return
      const place = el?.closest('.setup-step, section')
      queueMicrotask(() => {
        if (focusIsLost()) refocus(place)
      })
    }
  }, [])

  return <Button ref={button} loading={loading} disabled={disabled} {...rest} />
}
