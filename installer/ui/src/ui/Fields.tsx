// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { useId } from 'react'
import { Group, Input, Stack, Switch } from '@mantine/core'
import type { SwitchProps } from '@mantine/core'
import type { ReactNode } from 'react'
import clsx from 'clsx'
import InfoTip from './InfoTip'
import './Fields.css'

interface FieldProps {
  label: string
  info?: ReactNode
  row?: boolean
  labelledBy?: boolean
  className?: string | undefined
  children: (id: string, labelId: string) => ReactNode
}

export function Field({ label, info, row = false, labelledBy = false, className, children }: FieldProps) {
  const id = useId()
  const labelId = `${id}-label`
  const parts = (
    <>
      <Group className="field-label" gap={0} wrap="nowrap" miw={0}>
        <Input.Label
          id={labelId}
          labelElement={labelledBy ? 'div' : 'label'}
          htmlFor={id}
          onClick={labelledBy ? () => document.getElementById(id)?.click() : undefined}
          fz="md"
          fw={400}
          c="var(--text-2)"
        >
          {label}
        </Input.Label>
        {info && <InfoTip topic={label}>{info}</InfoTip>}
      </Group>
      <div className="row-body">{children(id, labelId)}</div>
    </>
  )
  if (row) return <div className={clsx('field', 'panel-row', className)}>{parts}</div>
  return (
    <Stack className={clsx('field', className)} gap="xs" miw={0}>
      {parts}
    </Stack>
  )
}

type SwitchFieldProps = Omit<SwitchProps, 'label' | 'description' | 'onChange'> & {
  label: string
  hint?: ReactNode
  info?: ReactNode
  row?: boolean
  onValueChange?: ((on: boolean) => void) | undefined
  children?: ReactNode
  'data-pref'?: boolean
}

export function SwitchField({ label, hint, info, row = false, className, onValueChange, children, ...rest }: SwitchFieldProps) {
  const onChange: SwitchProps['onChange'] = (event) => onValueChange?.(event.currentTarget.checked)
  if (row) {
    return (
      <Field row labelledBy label={label} info={info} className={className}>
        {(id, labelId) => (
          <Group gap="sm" justify="space-between" wrap="nowrap">
            <Switch id={id} aria-labelledby={labelId} description={hint} onChange={onChange} {...rest} />
            {children}
          </Group>
        )}
      </Field>
    )
  }
  return (
    <Group className={clsx('with-tip', className)} gap={4} wrap="nowrap" align="flex-start">
      <Switch label={label} aria-label={label} description={hint} onChange={onChange} {...rest} />
      {info && <InfoTip topic={label}>{info}</InfoTip>}
      {children}
    </Group>
  )
}
