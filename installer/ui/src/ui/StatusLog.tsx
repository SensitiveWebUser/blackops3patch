// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { useEffect, useId, useMemo, useRef, useState } from 'react'
import type { ComponentPropsWithoutRef, Ref } from 'react'
import { Button, Collapse, UnstyledButton, VisuallyHidden } from '@mantine/core'
import { useUncontrolled } from '@mantine/hooks'
import { useNotifications } from '@mantine/notifications'
import { entryText, isToasted } from '../app/useActivityLog'
import { useT } from '../i18n'
import './StatusLog.css'

type Entry = Parameters<typeof entryText>[0] & { id: number; at: number }

type StatusLogProps = Omit<ComponentPropsWithoutRef<'div'>, 'onClear'> & {
  ref?: Ref<HTMLButtonElement>
  entries?: Entry[]
  unread?: number
  open?: boolean
  onOpenChange?: (open: boolean) => void
  onClear?: () => void
}

export default function StatusLog({
  ref,
  entries = [],
  unread = 0,
  open: openProp,
  onOpenChange,
  onClear,
  ...rest
}: StatusLogProps) {
  const t = useT()
  const panelId = useId()
  const [open, setOpen] = useUncontrolled({
    ...(openProp !== undefined && { value: openProp }),
    ...(onOpenChange && { onChange: onOpenChange }),
    finalValue: false,
  })
  const body = useRef<HTMLDivElement>(null)
  const pinned = useRef(true)

  const latest = entries.length ? entries[entries.length - 1] : null
  const rendered = useMemo(
    () =>
      entries.map((entry) => (
        <div className="log-line" key={entry.id}>
          <span className="log-time">{t.time(entry.at)}</span>
          <span className="log-text">{entryText(entry, t)}</span>
        </div>
      )),
    [entries, t],
  )

  const { queue } = useNotifications()
  const queued = !!latest && queue.some((n) => n.id === String(latest.id))

  const [announced, setAnnounced] = useState<{ id: number | null; text: string; queued: boolean }>({ id: null, text: '', queued: false })
  if (latest && (latest.id !== announced.id || (queued && !announced.queued))) {
    setAnnounced({ id: latest.id, text: isToasted(latest) && !queued ? '' : entryText(latest, t), queued })
  }

  useEffect(() => {
    const node = body.current
    if (!node || !pinned.current) return
    node.scrollTop = node.scrollHeight
  }, [latest, open])

  return (
    <>
      <VisuallyHidden component="p" aria-live="polite" aria-atomic="true"><span key={announced.id}>{announced.text}</span></VisuallyHidden>

      <div className="log" {...rest}>
        <UnstyledButton
          ref={ref}
          className="log-summary"
          aria-expanded={open}
          aria-controls={panelId}
          onClick={() => setOpen(!open)}
        >
          <span>{t('status.title')}</span>
          <span>{t('status.count', { count: entries.length })}</span>
          {unread > 0 && <span className="log-unread">{t('status.unreadErrors', { count: unread })}</span>}
        </UnstyledButton>

        <Collapse id={panelId} className="log-panel" expanded={open} transitionDuration={0} keepMountedMode="display-none">
          {onClear && entries.length > 0 && (
            <div className="log-head">
              <Button variant="subtle" color="gray" size="compact-xs" onClick={onClear}>{t('status.clear')}</Button>
            </div>
          )}

          <div
            ref={body}
            className="log-body"
            tabIndex={0}
            onScroll={(event) => {
              const el = event.currentTarget
              pinned.current = el.scrollHeight - el.scrollTop - el.clientHeight < 8
            }}
          >
            {entries.length === 0 ? <p className="log-empty">{t('status.empty')}</p> : rendered}
          </div>
        </Collapse>
      </div>
    </>
  )
}
