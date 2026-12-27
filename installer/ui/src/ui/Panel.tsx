// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { useId } from 'react'
import { Group, Paper, Table, Text } from '@mantine/core'
import type { TableProps } from '@mantine/core'
import type { CSSProperties, Key, ReactNode } from 'react'
import InfoTip from './InfoTip'
import './Panel.css'

const HEAD: CSSProperties = { borderBottom: '1px solid var(--line)' }
const TABLE: NonNullable<TableProps['styles']> = {
  th: { fontSize: 'var(--fs-xs)', fontWeight: 600, letterSpacing: '0.05em', textTransform: 'uppercase', color: 'var(--text-3)' },
  td: { overflowWrap: 'anywhere' },
}
const END: CSSProperties = { textAlign: 'end', whiteSpace: 'nowrap' }

interface PanelProps {
  title: string
  info?: ReactNode
  actions?: ReactNode
  className?: string
  children?: ReactNode
}

export function Panel({ title, info, actions, className, children }: PanelProps) {
  const id = useId()
  return (
    <Paper component="section" className={className} aria-labelledby={id} radius="lg" bd="1px solid var(--line)" bg="var(--surface)" miw={0}>
      <Group className="panel-head" gap="sm" wrap="nowrap" mih={36} px="md" style={HEAD}>
        <Text component="h2" id={id} m={0} py={9} fz={12} fw={600} lts="0.06em" tt="uppercase" c="var(--text-2)">
          {title}
        </Text>
        {info && <InfoTip topic={title}>{info}</InfoTip>}
        {actions && (
          <Group gap="sm" ml="auto" fz="var(--fs-hint)" c="var(--text-2)">
            {actions}
          </Group>
        )}
      </Group>
      {children}
    </Paper>
  )
}

export function PanelRow({ label, info, children }: { label: string; info?: ReactNode; children: ReactNode }) {
  const id = useId()
  return (
    <div className="panel-row" role="group" aria-labelledby={id}>
      <div className="field-label">
        <span className="row-label" id={id}>
          {label}
        </span>
        {info && <InfoTip topic={label}>{info}</InfoTip>}
      </div>
      <div className="row-body">{children}</div>
    </div>
  )
}

export interface Column<K extends string> {
  key: K
  label: ReactNode
  align?: 'end'
}

export type Row<K extends string> = { id: Key } & Record<K, ReactNode>

interface PanelTableProps<K extends string> {
  columns: Column<K>[]
  rows: Row<K>[]
  empty?: ReactNode
  className?: string | undefined
}

export function PanelTable<K extends string>({ columns, rows, empty, className }: PanelTableProps<K>) {
  return (
    <Table className={className} fz="md" verticalSpacing={7} horizontalSpacing="md" borderColor="var(--line)" styles={TABLE}>
      <Table.Thead>
        <Table.Tr>
          {columns.map((c) => (
            <Table.Th key={c.key} scope="col" style={c.align === 'end' ? END : undefined}>
              {c.label}
            </Table.Th>
          ))}
        </Table.Tr>
      </Table.Thead>
      <Table.Tbody>
        {rows.length === 0 ? (
          <Table.Tr>
            <Table.Td colSpan={columns.length} c="dimmed" fz="var(--fs-hint)">
              {empty}
            </Table.Td>
          </Table.Tr>
        ) : (
          rows.map((row) => (
            <Table.Tr key={row.id}>
              {columns.map((c) => (
                <Table.Td key={c.key} style={c.align === 'end' ? END : undefined}>
                  {row[c.key]}
                </Table.Td>
              ))}
            </Table.Tr>
          ))
        )}
      </Table.Tbody>
    </Table>
  )
}
