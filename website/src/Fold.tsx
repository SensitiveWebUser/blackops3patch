// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import type { ReactNode } from 'react'
import { IconChevronDown } from '@tabler/icons-react'

export default function Fold({ title, children }: { title: string; children: ReactNode }) {
  return (
    <details>
      <summary>
        {title}
        <IconChevronDown size={20} aria-hidden />
      </summary>
      {children}
    </details>
  )
}
