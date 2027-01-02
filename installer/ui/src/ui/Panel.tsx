// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { useId, type ReactNode } from 'react'
import { Group, Paper, Text } from '@mantine/core'
import clsx from 'clsx'
import InfoTip from './InfoTip'
import './Panel.css'

interface PanelProps {
  title: string
  info?: ReactNode
  intro?: ReactNode
  actions?: ReactNode
  className?: string
  children?: ReactNode
}

export function Panel({ title, info, intro, actions, className, children }: PanelProps) {
  const id = useId()
  return (
    <Paper component="section" className={className} aria-labelledby={id} radius="lg" bd="1px solid var(--line)" bg="var(--surface)" miw={0}>
      <Group className="panel-head" gap="xs" wrap="nowrap">
        <h2 className="panel-title" id={id} tabIndex={-1}>
          {title}
        </h2>
        {info && <InfoTip topic={title}>{info}</InfoTip>}
        {actions && (
          <Group gap="sm" ml="auto">
            {actions}
          </Group>
        )}
      </Group>
      {intro && <Text className="panel-sub field-hint">{intro}</Text>}
      {children}
    </Paper>
  )
}

export interface RowProps {
  label: ReactNode
  info?: ReactNode
  hint?: ReactNode
  wide?: boolean
  className?: string | undefined
  children?: ReactNode | ((id: string, hintId: string | undefined) => ReactNode)
}

/** Children given as a function get the id the label points at; otherwise the row is a named group. */
export function Row({ label, info, hint, wide = false, className, children }: RowProps) {
  const id = useId()
  const labelId = `${id}-label`
  const hintId = hint ? `${id}-hint` : undefined
  const field = typeof children === 'function'
  return (
    <div className={clsx('panel-row', wide && 'wide-row', className)} {...(!field && { role: 'group', 'aria-labelledby': labelId })}>
      <div className="field-label">
        {field ? (
          <label id={labelId} htmlFor={id}>
            {label}
          </label>
        ) : (
          <span id={labelId}>{label}</span>
        )}
        {info && <InfoTip topic={String(label)}>{info}</InfoTip>}
      </div>
      {hint && (
        <div className="field-hint" id={hintId}>
          {hint}
        </div>
      )}
      <div className="row-ctl">{field ? children(id, hintId) : children}</div>
    </div>
  )
}
