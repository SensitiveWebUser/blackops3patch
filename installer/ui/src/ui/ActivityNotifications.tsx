// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { useEffect, useRef } from 'react'
import { Button } from '@mantine/core'
import { useMediaQuery } from '@mantine/hooks'
import { Notifications, notifications, notificationsStore } from '@mantine/notifications'
import { useT } from '../i18n'
import { entryText, MAX_TOASTS, type Toast } from '../app/useActivityLog'
import './ActivityNotifications.css'

export const NOTIFY_MS = 4000

export const NARROW_QUERY = '(max-width: 48em)'

export const TOP_QUERY = '(max-width: 480px)'

const REFOCUS = '[role="tab"][aria-selected="true"], [aria-current="step"] h2[tabindex]'

export const refocus = () => document.querySelector<HTMLElement>(REFOCUS)?.focus()

type Props = { toasts: Toast[]; onDismiss: (id: number) => void; onShowLog: () => void }

export default function ActivityNotifications({ toasts, onDismiss, onShowLog }: Props) {
  const t = useT()
  const narrow = useMediaQuery(NARROW_QUERY, undefined, { getInitialValueInEffect: false })
  const top = useMediaQuery(TOP_QUERY, undefined, { getInitialValueInEffect: false })
  const shown = useRef(new Set<string>())

  useEffect(() => {
    const live = new Set(toasts.map((toast) => String(toast.id)))
    for (const id of shown.current) if (!live.has(id)) notifications.hide(id)
    for (const { id, entry, repeat } of toasts) {
      const error = entry.tone === 'error'
      const data = {
        id: String(id),
        color: error ? 'var(--danger-text)' : 'var(--ok-text)',
        autoClose: error ? false : NOTIFY_MS,
        withBorder: true,
        'data-tone': entry.tone,
        closeButtonProps: { 'aria-label': t('toast.dismiss') },
        onClose: () => {
          if (document.activeElement?.closest('[role="alert"]')) refocus()
          onDismiss(id)
        },
        message: (
          <>
            <span className="notify-text">{entryText(entry, t)}</span>
            {repeat > 1 && <span className="notify-repeat">{t('toast.repeat', { count: repeat })}</span>}
            {error && (
              <Button
                variant="subtle"
                size="compact-sm"
                className="notify-details"
                onClick={() => {
                  onShowLog()
                  notifications.hide(String(id))
                }}
              >
                {t('toast.showLog')}
              </Button>
            )}
          </>
        ),
      }
      if (shown.current.has(data.id)) notifications.update(data)
      else notifications.show(data)
    }
    shown.current = live
  }, [toasts, t])

  useEffect(
    () => () => {
      notifications.clean()
      shown.current = new Set()
    },
    [],
  )

  useEffect(() => {
    notifications.updateState(notificationsStore, (all) => all)
  }, [narrow])

  return <Notifications position={top ? 'top-center' : 'bottom-right'} limit={narrow ? 1 : MAX_TOASTS} className="notify-root" />
}
