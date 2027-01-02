// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { Switch, type SwitchProps } from '@mantine/core'
import type { ReactNode } from 'react'
import clsx from 'clsx'
import { Row, type RowProps } from './Panel'

type Props = Omit<SwitchProps, 'label' | 'description' | 'onChange'> &
  Pick<RowProps, 'hint' | 'info'> & {
    label: string
    onValueChange?: ((on: boolean) => void) | undefined
    children?: ReactNode
    'data-pref'?: boolean
  }

export function SwitchField({ label, hint, info, onValueChange, children, 'aria-describedby': describedBy, ...rest }: Props) {
  return (
    <Row label={label} info={info} hint={hint}>
      {(id, hintId) => (
        <>
          {children}
          <Switch id={id} aria-describedby={clsx(hintId, describedBy) || undefined} onChange={(event) => onValueChange?.(event.currentTarget.checked)} {...rest} />
        </>
      )}
    </Row>
  )
}
