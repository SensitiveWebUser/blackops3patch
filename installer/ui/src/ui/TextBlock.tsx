// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { Code } from '@mantine/core'
import type { ComponentProps, CSSProperties } from 'react'

const WRAP: CSSProperties = { whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }

export default function TextBlock({ label, ...rest }: ComponentProps<typeof Code> & { label: string }) {
  return <Code block role="group" aria-label={label} tabIndex={0} color="var(--bg)" mah="14rem" bd="1px solid var(--line)" style={WRAP} {...rest} />
}
