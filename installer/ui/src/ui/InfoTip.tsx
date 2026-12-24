// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { ActionIcon, HoverCard } from '@mantine/core'
import { IconInfoCircle } from '@tabler/icons-react'
import type { ReactNode } from 'react'
import { useT } from '../i18n'
import './InfoTip.css'

export default function InfoTip({ topic, children }: { topic: string; children: ReactNode }) {
  const t = useT()
  return (
    <HoverCard role="tooltip" interactive withArrow events={{ hover: true, focus: true, touch: true }}>
      <HoverCard.Target>
        <ActionIcon variant="transparent" size={24} className="infotip-btn" aria-label={t('info.more', { topic })}>
          <IconInfoCircle size={22} aria-hidden />
        </ActionIcon>
      </HoverCard.Target>
      <HoverCard.Dropdown className="infotip-pop">{children}</HoverCard.Dropdown>
    </HoverCard>
  )
}
