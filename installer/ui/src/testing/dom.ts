// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { beforeEach, afterEach, jest } from 'bun:test'
import { act, createElement, type ReactElement } from 'react'
import userEvent from '@testing-library/user-event'
import { cleanup, configure, fireEvent, getConfig, render, renderHook, within } from './render'
import { fakeBackend, restoreFakeBackends, type FakeOptions } from './fakeBackend'
import { t, type Message } from '../i18n'
import type { TabId } from '../app/tabs'
import { latestReply } from './releases'
import { noticeText, type Notify, type Tone } from '../app/useNotices'
import { setClipboardWriter } from '../lib/clipboard'
import { clipboardWriteText } from '../lib/ipc'

async function drain() {
  for (let i = 0; i < 50; i += 1) await Promise.resolve()
}

const realFetch = globalThis.fetch
const unmounts = new WeakMap<Element, () => void>()

export function useDom({ fakeTimers = false }: { fakeTimers?: boolean } = {}) {
  if (fakeTimers)
    beforeEach(() => {
      jest.useFakeTimers()
    })

  afterEach(() => {
    cleanup()
    restoreFakeBackends()
    globalThis.fetch = realFetch
    setClipboardWriter({ writeText: clipboardWriteText })
    if (fakeTimers) {
      jest.advanceTimersByTime(0)
      jest.clearAllTimers()
      jest.useRealTimers()
    }
  })

  function mount(element: ReactElement) {
    const { container, unmount } = render(element)
    unmounts.set(container, unmount)
    return container
  }

  function unmount(host: Element) {
    unmounts.get(host)?.()
    unmounts.delete(host)
    host.remove()
  }

  async function advance(ms: number) {
    if (!fakeTimers) throw new Error('advance(ms) needs useDom({ fakeTimers: true })')
    await act(async () => {
      jest.advanceTimersByTime(ms)
      await drain()
    })
  }

  const settle = () => act(drain)

  async function actUser(action: () => Promise<unknown>) {
    const { asyncWrapper } = getConfig()
    configure({ asyncWrapper: async (cb) => cb() })
    try {
      await act(async () => {
        await action()
        await drain()
      })
    } finally {
      configure({ asyncWrapper })
    }
  }

  async function mountApp(opts: FakeOptions & { setup?: 'auto' | 'closed' } = {}) {
    const { default: App } = await import('../app/App')
    const backend = fakeBackend(opts)
    const host = mount(createElement(App, { setupAtStart: opts.setup === 'auto' ? 'auto' : 'closed' }))
    await settle()
    return { host, backend }
  }

  const session = userEvent.setup(fakeTimers ? { advanceTimers: jest.advanceTimersByTime } : {})
  const user: typeof session = fakeTimers
    ? new Proxy(session, {
        get(target, key, receiver) {
          const value: unknown = Reflect.get(target, key, receiver)
          if (typeof value !== 'function' || key === 'setup') return value
          return (...args: unknown[]) => actUser(() => value.apply(target, args))
        },
      })
    : session

  return { mount, unmount, advance, settle, renderHook, mountApp, user }
}

export function nth<T>(list: ArrayLike<T>, i: number): T {
  const item = list[i]
  if (item === undefined) throw new Error(`expected an item at ${i}, found ${list.length} items`)
  return item
}

const norm = (s: string | null | undefined) =>
  String(s ?? '')
    .replace(/\s+/g, ' ')
    .trim()

export const text = (el: Node | null) => norm(el!.textContent)

function describeNode(node: unknown) {
  if (node === null) return 'null'
  if (node === undefined) return 'undefined'
  if (typeof node !== 'object' || !(node instanceof Element)) return String(node)
  const id = node.id ? `#${node.id}` : ''
  const label = node.getAttribute('aria-label')
  return `<${node.tagName.toLowerCase()}${id}${label ? ` aria-label="${label}"` : ''}>`
}

export function expectAbsent(node: unknown, what = 'element') {
  if (node === null) return
  const html = node instanceof Element ? node.outerHTML.slice(0, 200) : describeNode(node)
  throw new Error(`expected no ${what}, found ${html}`)
}

export function expectSame(a: unknown, b: unknown) {
  if (a === b) return
  throw new Error(`expected the same node: got ${describeNode(a)}, wanted ${describeNode(b)}`)
}

type User = ReturnType<typeof userEvent.setup>

export const openTab = (user: User, host: HTMLElement, id: TabId) => user.click(within(host).getByRole('tab', { name: t(`tab.${id}`) }))

export const panelNamed = (host: HTMLElement, title: string) => within(host).getByRole('region', { name: title })

export function panelOf(host: HTMLElement, id: string) {
  const tab = host.querySelector(`[role="tab"][id$="-tab-${id}"]`)
  if (!tab) throw new Error(`panelOf(${id}): no such tab`)
  const panel = host.ownerDocument.getElementById(tab.getAttribute('aria-controls') ?? '')
  if (!panel) throw new Error(`panelOf(${id}): no panel`)
  return panel
}

export const compose = (el: Element, value: string) =>
  act(async () => {
    fireEvent.compositionStart(el, { data: '' })
    for (let i = 1; i <= value.length; i += 1) fireEvent.change(el, { target: { value: value.slice(0, i) } })
    fireEvent.compositionEnd(el, { data: value })
    await drain()
  })

/** The window loses the focus and gets it back. */
export const comeBack = (backend: { focusWindow: (...changes: boolean[]) => void }) =>
  act(async () => {
    backend.focusWindow(false, true)
    await drain()
  })

export const statusCard = (host: HTMLElement) => host.querySelector<HTMLElement>('.basic-status')!

export const field = (host: HTMLElement, label: string) => within(host).getByLabelText<HTMLInputElement>(label)

export function noticeRecorder() {
  const lines: { topic: string; text: string; tone: Tone; error?: unknown }[] = []
  const notify: Notify = (tone, message, { topic, error }) => {
    lines.push({ topic, text: noticeText({ text: [message].flat() as Message[], error }, t), tone, ...(error !== undefined && { error }) })
  }
  const over: string[] = []
  const settled = (topic: string) => over.push(topic)
  return { lines, over, notify, settled }
}

/** Answers every request and lists the addresses asked for. `useDom` puts the real fetch back. */
export function spyFetch(answer: () => Promise<unknown> = async () => latestReply('v9.9.9')): string[] {
  const urls: string[] = []
  globalThis.fetch = asFetch((url) => {
    urls.push(String(url))
    return answer()
  })
  return urls
}

/** Collects every text that is copied. `useDom` puts the real writer back. */
export function recordClipboard(): string[] {
  const written: string[] = []
  setClipboardWriter({ writeText: async (value) => void written.push(value) })
  return written
}

/** One text for each id in `aria-describedby`. */
export const describedTexts = (el: Element) =>
  (el.getAttribute('aria-describedby') ?? '')
    .split(' ')
    .filter(Boolean)
    .map((id) => el.ownerDocument.getElementById(id)!.textContent)

export const asFetch = (fn: (url: RequestInfo | URL, init?: RequestInit) => Promise<unknown>) => fn as unknown as typeof fetch
