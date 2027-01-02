// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect } from 'bun:test'
import { act } from 'react'
import en from '../../i18n/en'
import { t } from '../../i18n'
import { render, within } from '../../testing/render'
import { useDom, expectAbsent, expectSame, nth, openTab, panelNamed, panelOf, recordClipboard, describedTexts } from '../../testing/dom'
import { STATES, INFO, formOf, checkedReport, crashEntry } from '../../testing/fixtures'
import { fakeBackend, fails } from '../../testing/fakeBackend'
import type { InstallState } from '../../lib/ipc'
import DebuggingPanel from './DebuggingPanel'

const { mountApp, settle, advance, user } = useDom({ fakeTimers: true })

const debugging = (host: HTMLElement) => panelNamed(host, en['advanced.debugging'])

test('the log rows list trace, crashes and the installer log, with Show and Open each, and no dsound row', async () => {
  const { host } = await mountApp({ state: STATES.full, located: '/game' })
  await openTab(user, host, 'advanced')
  const rows = within(debugging(host)).getAllByRole('group', { name: /\.log$/ })
  const names = rows.map((r) => r.querySelector('.field-label')!.textContent!)
  expect(names).toEqual(['blackops3patch.log', 'crash.log', 'blackops3patch-installer-error.log'])
  expect(rows.map((r) => r.querySelector('.field-hint')!.textContent)).toEqual([en['diag.traceHint'], en['diag.crashHint'], en['diag.installerHint']])
  for (const [i, file] of names.entries()) {
    expect(within(nth(rows, i)).getByRole('button', { name: `Show ${file}` }).textContent).toBe(en['action.show'])
    expect(within(nth(rows, i)).getByRole('button', { name: `Open ${file}` }).textContent).toBe(en['action.open'])
  }
})

test('Show asks core by enum and opens the tail under its own row, Hide closes it; a missing log is a sentence', async () => {
  const { host, backend: fake } = await mountApp({ state: STATES.full, located: '/game' })
  await openTab(user, host, 'advanced')
  await user.click(within(host).getByRole('button', { name: 'Show crash.log' }))
  await settle()
  expect(fake.callsOf('read_log_tail')).toEqual([{ dir: '/game', target: 'CrashLog' }])
  const tail = debugging(host).querySelector<HTMLElement>('pre.diag-tail')!
  expect(tail.getAttribute('aria-live')).toBe('off')
  expect(tail.tabIndex).toBe(0)
  expect(tail.getAttribute('aria-label')).toBe('crash.log')
  expect(tail.textContent).toBe('log line\n')
  const hide = within(host).getByRole('button', { name: 'Hide crash.log' })
  expect(hide.textContent).toBe(en['action.hide'])
  expect([hide.getAttribute('aria-expanded'), hide.getAttribute('aria-controls')]).toEqual(['true', tail.id])
  expectSame(tail.previousElementSibling, hide.closest('.panel-row'))
  await user.click(hide)
  expectAbsent(host.querySelector('pre.diag-tail'))
  expect(fake.callsOf('read_log_tail')).toHaveLength(1)
  fake.on('read_log_tail', fails('LOG_MISSING'))
  await user.click(within(host).getByRole('button', { name: 'Show crash.log' }))
  await settle()
  expect(host.textContent).toContain(en['error.LOG_MISSING'])
  expectAbsent(host.querySelector('pre.diag-tail'))
})

test('a shown log is scrolled to its newest line and into view, and another Show replaces it', async () => {
  const seen: Element[] = []
  const height = Object.getOwnPropertyDescriptor(Element.prototype, 'scrollHeight')!
  const scroll = Element.prototype.scrollIntoView
  Object.defineProperty(Element.prototype, 'scrollHeight', { configurable: true, get: () => 900 })
  Element.prototype.scrollIntoView = function () {
    seen.push(this)
  }
  try {
    const { host } = await mountApp({ state: STATES.full, located: '/game' })
    await openTab(user, host, 'advanced')
    for (const file of ['crash.log', 'blackops3patch.log']) {
      await user.click(within(host).getByRole('button', { name: `Show ${file}` }))
      await settle()
      const tail = host.querySelector('pre.diag-tail')!
      expect(tail.getAttribute('aria-label')).toBe(file)
      expect(tail.scrollTop).toBe(900)
      expectSame(seen.at(-1), tail)
      expect(host.querySelectorAll('pre.diag-tail')).toHaveLength(1)
    }
  } finally {
    Object.defineProperty(Element.prototype, 'scrollHeight', height)
    Element.prototype.scrollIntoView = scroll
  }
})

test('a successful Show clears an earlier failed Open', async () => {
  const { host, backend: fake } = await mountApp({
    state: STATES.full,
    located: '/game',
    overrides: {
      open_target: fails('OPEN_FAILED'),
    },
  })
  await openTab(user, host, 'advanced')
  await user.click(within(host).getByRole('button', { name: 'Open blackops3patch.log' }))
  await settle()
  expect(fake.callsOf('open_target')).toEqual([{ dir: '/game', target: 'TraceLog' }])
  expect(host.textContent).toContain(en['error.OPEN_FAILED'])
  expect(en['error.OPEN_FAILED']).not.toMatch(/browser/i)
  await user.click(within(host).getByRole('button', { name: 'Show blackops3patch.log' }))
  await settle()
  expect(host.textContent).not.toContain(en['error.OPEN_FAILED'])
})

test('an elevated copy offers no Open buttons but still shows a log', async () => {
  const { host, backend: fake } = await mountApp({ state: STATES.full, located: '/game', info: { ...INFO, elevated: true } })
  await openTab(user, host, 'advanced')
  expectAbsent(within(host).queryByRole('button', { name: 'Open blackops3patch.log' }))
  expectAbsent(within(host).queryByRole('button', { name: en['diag.openFolder'] }))
  await user.click(within(host).getByRole('button', { name: 'Show blackops3patch.log' }))
  expect(fake.callsOf('read_log_tail')).toEqual([{ dir: '/game', target: 'TraceLog' }])
  expect(fake.callsOf('open_target')).toEqual([])
})

test('an empty log says so', async () => {
  const { host, backend: fake } = await mountApp({ state: STATES.full, located: '/game', overrides: { read_log_tail: () => '' } })
  await openTab(user, host, 'advanced')
  await user.click(within(host).getByRole('button', { name: 'Show blackops3patch.log' }))
  await settle()
  expect(host.querySelector<HTMLElement>('pre.diag-tail')!.textContent).toBe(en['diag.empty'])
  expect(fake.callsOf('read_log_tail')).toHaveLength(1)
})

test('without a game folder only the installer log can be opened', async () => {
  const { host } = await mountApp({ state: STATES.noFolder, located: null })
  await openTab(user, host, 'advanced')
  expect((within(host).getByRole('button', { name: 'Show crash.log' }) as HTMLInputElement).disabled).toBe(true)
  expect((within(host).getByRole('button', { name: 'Open blackops3patch-installer-error.log' }) as HTMLInputElement).disabled).toBe(false)
  expect((within(host).getByRole('button', { name: 'Show blackops3patch-installer-error.log' }) as HTMLInputElement).disabled).toBe(false)
  expect(within(host).queryByRole('button', { name: en['diag.copy'] })).not.toBe(null)
})

test('the debug log switch edits the conf, carries its hint, and follows the lock', async () => {
  const { host, backend: fake } = await mountApp({ state: STATES.full, located: '/game' })
  await openTab(user, host, 'advanced')
  const sw = within(debugging(host)).getByLabelText(en['settings.debugLog'])
  expect(sw.getAttribute('role')).toBe('switch')
  expect(describedTexts(sw)).toEqual(['May slow the game while on.'])
  await user.click(sw)
  await advance(750)
  expect(fake.saves.at(-1)!.cfg.debuglog).toBe(true)
  const locked = await mountApp({ state: STATES.notGameDir, located: '/x' })
  await openTab(user, locked.host, 'advanced')
  expect(within(debugging(locked.host)).getByLabelText<HTMLInputElement>(en['settings.debugLog']).disabled).toBe(true)
  expect(debugging(locked.host).textContent).toContain(en['settings.lockedAbove'])
})

test('the debug-log tip names the trace log and the folder app_info sends', async () => {
  const { host } = await mountApp({ state: STATES.full, located: '/game', info: { ...INFO, trace_log: 'custom_trace.log', data_dir: 'custom_dir' } })
  await openTab(user, host, 'advanced')
  const tip = within(debugging(host)).getByRole('button', { name: t('info.more', { topic: en['settings.debugLog'] }) })
  await user.hover(tip)
  await settle()
  expect(describedTexts(tip)).toEqual(['Adds what happens while you play to custom_trace.log, in the custom_dir folder inside the game folder.'])
})

test('the last session is a row of the Debugging panel', async () => {
  const { host } = await mountApp({ state: STATES.full, located: '/game', lastSession: checkedReport({ counted: 22 }) })
  await openTab(user, host, 'advanced')
  const row = within(debugging(host)).getByRole('group', { name: en['diag.lastSession'] })
  expect(row.textContent).toContain('All 22 protections were active last session')
})

const copiedReport = async (host: HTMLElement) => {
  const written = recordClipboard()
  await user.click(within(debugging(host)).getByRole('button', { name: en['diag.copy'] }))
  await settle()
  return written.join()
}

test('a last session that cannot be read says so here, in the status and in the copied report', async () => {
  const { host } = await mountApp({ state: STATES.full, located: '/game', overrides: { last_session: fails('LINKED_FILE') } })
  await openTab(user, host, 'advanced')
  const row = within(debugging(host)).getByRole('group', { name: en['diag.lastSession'] })
  expect(row.textContent).toContain(t('diag.sessionUnread', { reason: en['error.LINKED_FILE'] }))
  expect(panelOf(host, 'basic').textContent).toContain(en['state.detailSessionUnread'])
  expect(await copiedReport(host)).toContain('last session: could not be read')
})

test('the copied report says when no folder is chosen, and when it has not been checked yet', async () => {
  const none = await mountApp({ state: STATES.noFolder, located: null })
  await openTab(user, none.host, 'advanced')
  expect(await copiedReport(none.host)).toContain('game folder: none chosen\n')
  const checking = await mountApp({ overrides: { install_state: () => new Promise(() => {}) } })
  await openTab(user, checking.host, 'advanced')
  expect(await copiedReport(checking.host)).toContain('game folder: not checked\n')
})

test('a shown log can be hidden while the folder is locked, and goes with the files an uninstall deletes', async () => {
  fakeBackend()
  const panel = (state: InstallState) => <DebuggingPanel info={INFO} dir="/game" state={state} checking={false} lastSession={null} sessionUnread={undefined} form={formOf()} />
  const { container: host, rerender } = render(panel(STATES.full))
  const tail = () => host.querySelector('pre.diag-tail')?.getAttribute('aria-label')
  const button = (name: string) => within(host).getByRole<HTMLButtonElement>('button', { name })
  await settle()
  await user.click(button('Show crash.log'))
  await settle()
  rerender(panel({ ...STATES.full, is_game_dir: false }))
  await settle()
  expect([tail(), button('Hide crash.log').disabled]).toEqual(['crash.log', false])
  await user.click(button('Hide crash.log'))
  expect([tail(), button('Show crash.log').disabled]).toEqual([undefined, true])
  for (const [file, left] of [
    ['crash.log', undefined],
    ['blackops3patch.log', undefined],
    ['blackops3patch-installer-error.log', 'blackops3patch-installer-error.log'],
  ] as const) {
    rerender(panel(STATES.full))
    await settle()
    await user.click(button(`Show ${file}`))
    await settle()
    expect(tail()).toBe(file)
    rerender(panel(STATES.notInstalled))
    await settle()
    expect(tail()).toBe(left)
  }
})

test('the crashes are a row of the Debugging panel, read from core for the game folder', async () => {
  const crashLog = {
    more: false,
    entries: [crashEntry({ version: '1.2.3', code: 'C0000005', exception: 'access violation', module: 'BlackOps3.exe+0x10', culprit: 'evil.dll+0x20' })],
  }
  const { host, backend: fake } = await mountApp({ state: STATES.full, located: '/game', crashLog })
  await openTab(user, host, 'advanced')
  await settle()
  expect(fake.callsOf('crash_log').at(-1)).toEqual({ dir: '/game' })
  const row = within(debugging(host)).getByRole('group', { name: en['diag.crashes'] })
  expect(row.textContent).toContain('Crash C0000005')
  expect(row.textContent).toContain('evil.dll+0x20')
})

test('no crashes is a sentence; a failed read or no game folder leaves the row out', async () => {
  const { host } = await mountApp({ state: STATES.full, located: '/game' })
  await openTab(user, host, 'advanced')
  await settle()
  expect(within(debugging(host)).getByRole('group', { name: en['diag.crashes'] }).textContent).toContain(en['crash.none'])
  const failed = await mountApp({
    state: STATES.full,
    located: '/game',
    overrides: {
      crash_log: fails('ACCESS_DENIED'),
    },
  })
  await openTab(user, failed.host, 'advanced')
  await settle()
  expectAbsent(within(debugging(failed.host)).queryByRole('group', { name: en['diag.crashes'] }))
  const none = await mountApp({ state: STATES.noFolder, located: null })
  await openTab(user, none.host, 'advanced')
  await settle()
  expect(none.backend.callsOf('crash_log')).toEqual([])
  expectAbsent(within(debugging(none.host)).queryByRole('group', { name: en['diag.crashes'] }))
})

test('a folder change drops the shown log and crashes, and late answers for the old folder', async () => {
  const report = (code: string) => ({
    more: false,
    entries: [crashEntry({ code })],
  })
  const held: Record<string, (value: unknown) => void> = {}
  const fake = fakeBackend()
  const hold = (cmd: string) =>
    fake.on(
      cmd,
      ({ dir }: { dir: string }) =>
        new Promise((r) => {
          held[`${cmd} ${dir}`] = r
        }),
    )
  const pane = (dir: string) => <DebuggingPanel info={INFO} dir={dir} state={STATES.full} checking={false} lastSession={null} sessionUnread={undefined} form={formOf()} />
  hold('crash_log')
  const { container: host, rerender } = render(pane('/a'))
  await settle()
  await user.click(within(host).getByRole('button', { name: 'Show blackops3patch.log' }))
  await settle()
  expect(host.querySelector('pre.diag-tail')?.getAttribute('aria-label')).toBe('blackops3patch.log')
  hold('read_log_tail')
  await user.click(within(host).getByRole('button', { name: 'Show crash.log' }))
  await act(async () => rerender(pane('/b')))
  await settle()
  expectAbsent(host.querySelector('pre.diag-tail'))
  await act(async () => {
    held['read_log_tail /a']!('old folder\n')
    held['crash_log /a']!(report('AAAAAAAA'))
  })
  await settle()
  expectAbsent(host.querySelector('pre.diag-tail'))
  expectAbsent(within(host).queryByRole('group', { name: en['diag.crashes'] }))
  await act(async () => held['crash_log /b']!(report('BBBBBBBB')))
  await settle()
  expect(within(host).getByRole('group', { name: en['diag.crashes'] }).textContent).toContain('Crash BBBBBBBB')
  await act(async () => rerender(pane('/c')))
  await settle()
  expectAbsent(within(host).queryByRole('group', { name: en['diag.crashes'] }))
})

test('Copy diagnostics copies the report, which has no folder path, and reads no log', async () => {
  const { host, backend: fake } = await mountApp({ state: STATES.full, located: '/game' })
  await openTab(user, host, 'advanced')
  const copied = await copiedReport(host)
  expect(fake.callsOf('read_log_tail')).toEqual([])
  expect(copied).toContain('blackops3patch installer 0.0.1 (commit 0123456789ab)')
  expect(copied).not.toContain('/game')
})
