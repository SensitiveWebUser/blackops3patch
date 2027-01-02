// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { useEffect, useRef } from 'react'
import { Notifications, notifications } from '@mantine/notifications'
import { noticeText, type Notice, type Tone } from '../app/useNotices'
import { useT } from '../i18n'
import { refocus } from '../lib/focus'
import './Notices.css'

export const NOTIFY_MS = 4000

const COLOR: Record<Tone, string> = { success: 'var(--ok-text)', warn: 'var(--warn-text)', error: 'var(--danger-text)' }

const holdsFocus = (id: string) => document.getElementById(id)?.contains(document.activeElement) === true

export default function Notices({ notices, onDismiss }: { notices: Notice[]; onDismiss: (id: number) => void }) {
  const t = useT()
  const shown = useRef(new Set<string>())

  useEffect(() => {
    const live = new Set(notices.map((n) => String(n.id)))
    const replaced = [...live].some((id) => !shown.current.has(id))
    if ([...shown.current].some((id) => holdsFocus(id) && (replaced || !live.has(id)))) refocus()
    for (const id of shown.current) if (!live.has(id)) notifications.hide(id)
    for (const notice of notices) {
      const id = String(notice.id)
      const data = {
        id,
        priority: notice.id,
        color: COLOR[notice.tone],
        autoClose: notice.tone === 'success' && NOTIFY_MS,
        withBorder: true,
        'data-tone': notice.tone,
        closeButtonProps: { 'aria-label': t('notice.dismiss') },
        onClose: () => {
          if (holdsFocus(id)) refocus()
          onDismiss(notice.id)
        },
        message: noticeText(notice, t),
      }
      if (shown.current.has(id)) notifications.update(data)
      else notifications.show(data)
    }
    shown.current = live
  }, [notices, t])

  useEffect(
    () => () => {
      notifications.clean()
      shown.current = new Set()
    },
    [],
  )

  return <Notifications position="bottom-center" limit={1} withinPortal={false} className="notices" />
}
