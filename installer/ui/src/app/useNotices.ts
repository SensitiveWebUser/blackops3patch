// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { useRef, useState } from 'react'
import { errorText } from '../lib/ipc'
import type { Message, t } from '../i18n'

export type Tone = 'success' | 'warn' | 'error'
export type Notice = { id: number; topic: string; tone: Tone; text: readonly Message[]; error?: unknown }
export type Notify = (tone: Tone, text: Message | readonly Message[], about: { topic: string; error?: unknown }) => void

export const noticeText = ({ text, error }: Pick<Notice, 'text' | 'error'>, tr: typeof t) =>
  text.map(({ key, args }) => tr(key, error === undefined ? args : { ...args, reason: errorText(error) })).join(' ')

/** A new notice replaces the last one on its topic. `settled` removes it. */
export function useNotices() {
  const [notices, setNotices] = useState<Notice[]>([])
  const nextId = useRef(1)

  const notify: Notify = (tone, text, { topic, error }) => {
    const id = nextId.current
    nextId.current = id + 1
    const notice: Notice = { id, topic, tone, text: [text].flat() as Message[], error }
    setNotices((all) => [...all.filter((n) => n.topic !== topic), notice])
  }
  const without = (gone: (n: Notice) => boolean) => setNotices((all) => (all.some(gone) ? all.filter((n) => !gone(n)) : all))
  const settled = (topic: string) => without((n) => n.topic === topic)
  const dismiss = (id: number) => without((n) => n.id === id)

  return { notices, notify, settled, dismiss }
}
