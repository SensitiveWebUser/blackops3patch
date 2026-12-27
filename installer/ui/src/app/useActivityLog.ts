// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { useReducer, useRef } from 'react'
import { copyText } from '../lib/clipboard'
import { t, msg, type Args, type Message, type MessageKey } from '../i18n'
import { errorText } from '../lib/ipc'

export type Tone = 'info' | 'success' | 'error'
export type Descriptor = Message
export type Entry = { id: number; at: number; tone: Tone; key?: MessageKey; args?: Args | undefined; text?: string; error?: unknown }
export type Toast = { id: number; entry: Entry; repeat: number }
export type LogOptions = { tone?: Tone; error?: unknown }
export type Log = (message: string | Descriptor, opts?: LogOptions) => void
type Translate = (key: MessageKey, args?: Args) => string
type State = { entries: Entry[]; toasts: Toast[]; unreadErrors: number }
type Action = { type: 'log'; entry: Entry } | { type: 'dismiss'; id: number } | { type: 'seen' } | { type: 'clear' }

const MAX_ENTRIES = 500

const isDescriptor = (v: unknown): v is Descriptor => v !== null && typeof v === 'object' && typeof (v as { key?: unknown }).key === 'string'

export function entryText(entry: Entry, tr: Translate = t): string {
  if (!entry.key) return entry.text ?? ''
  const args: Record<string, Args[string]> = { ...entry.args }
  for (const [name, value] of Object.entries(args)) if (isDescriptor(value)) args[name] = tr(value.key, value.args)
  if (entry.error !== undefined) args.reason = errorText(entry.error)
  return tr(entry.key, args)
}

export const MAX_TOASTS = 3

export const INITIAL: State = { entries: [], toasts: [], unreadErrors: 0 }

const TOASTED = new Set(['success', 'error'])

export const isToasted = (entry: Entry) => TOASTED.has(entry.tone)

export function activityReducer(state: State, action: Action): State {
  switch (action.type) {
    case 'log': {
      const { entry } = action
      const entries = [...state.entries, entry].slice(-MAX_ENTRIES)
      if (!isToasted(entry)) return { ...state, entries }
      const words = entryText(entry)
      const same = state.toasts.findIndex((toast) => entryText(toast.entry) === words)
      if (same !== -1) {
        const toasts = state.toasts.map((toast, i) => (i === same ? { ...toast, repeat: toast.repeat + 1 } : toast))
        return { ...state, entries, toasts }
      }
      return {
        entries,
        toasts: [...state.toasts, { id: entry.id, entry, repeat: 1 }].slice(-MAX_TOASTS),
        unreadErrors: state.unreadErrors + (entry.tone === 'error' ? 1 : 0),
      }
    }
    case 'dismiss': {
      if (!state.toasts.some((toast) => toast.id === action.id)) return state
      return { ...state, toasts: state.toasts.filter((toast) => toast.id !== action.id) }
    }
    case 'seen':
      return state.unreadErrors === 0 ? state : { ...state, unreadErrors: 0 }
    case 'clear':
      return { ...state, entries: [], unreadErrors: 0 }
  }
}

export function useActivityLog() {
  const [state, dispatch] = useReducer(activityReducer, INITIAL)
  const nextId = useRef(1)

  const log: Log = (message, { tone, error } = {}) => {
    const id = nextId.current
    nextId.current = id + 1
    const entry: Entry = { id, at: Date.now(), tone: tone ?? (error === undefined ? 'info' : 'error') }
    if (isDescriptor(message)) {
      entry.key = message.key
      entry.args = message.args
    } else entry.text = message
    if (error !== undefined) entry.error = error
    dispatch({ type: 'log', entry })
  }

  const clear = () => dispatch({ type: 'clear' })
  const dismiss = (id: number) => dispatch({ type: 'dismiss', id })
  const markSeen = () => dispatch({ type: 'seen' })

  const copyAndLog = async (text: string, what: string | Descriptor) => {
    const ok = await copyText(text)
    if (ok) log(what, { tone: 'success' })
    else log(msg('action.copyFailed'), { tone: 'error' })
    return ok
  }

  const { entries, toasts, unreadErrors } = state
  return { entries, log, clear, copyAndLog, toasts, unreadErrors, dismiss, markSeen }
}
