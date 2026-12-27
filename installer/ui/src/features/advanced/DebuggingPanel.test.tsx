// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect } from 'bun:test'
import { act, useState } from 'react'
import en from '../../i18n/en'
import { t } from '../../i18n'
import { within } from '../../testing/render'
import { useDom, expectAbsent, expectSame } from '../../testing/dom'
import { CFG, STATES, INFO } from '../../testing/fixtures'
import { fakeBackend } from '../../testing/fakeBackend'
import { setClipboardWriter } from '../../lib/clipboard'
import * as ipc from '../../lib/ipc'
import DebuggingPanel from './DebuggingPanel'

const { mount, mountApp, settle, advance, user } = useDom({ fakeTimers: true })

const panelNamed = (host: HTMLElement, title: string) => within(host).getByRole('region', { name: title })
const debugging = (host: HTMLElement) => panelNamed(host, en['advanced.debugging'])
const openAdvanced = (host: HTMLElement) => user.click(within(host).getByRole('tab', { name: 'Advanced' }))

test('the log table lists trace, crashes and the installer log, with Show and Open each, and no dsound row', async () => {
  const { host } = await mountApp({ state: STATES.full, located: '/game' })
  await openAdvanced(host)
  const table = debugging(host).querySelector<HTMLElement>('table')!
  expect([...table.querySelectorAll('th')].map((th) => th.textContent)).toEqual([en['diag.logFile'], en['diag.actions']])
  const names = [...table.querySelectorAll<HTMLElement>('tbody tr')].map((tr) => tr.querySelector<HTMLElement>('td')!.textContent)
  expect(names).toEqual(['trace.log', 'crashes.log', 'blackops3patch-installer-error.log'])
  for (const file of names) {
    expect(within(table).getByRole('button', { name: `Show ${file}` }).textContent).toBe(en['action.show'])
    expect(within(table).getByRole('button', { name: `Open ${file}` }).textContent).toBe(en['action.open'])
  }
})

test('Show asks core by enum and puts the tail under the table; a missing log is a sentence', async () => {
  const { host, backend: fake } = await mountApp({ state: STATES.full, located: '/game' })
  await openAdvanced(host)
  await user.click(within(host).getByRole('button', { name: 'Show crashes.log' }))
  await settle()
  expect(fake.callsOf('read_log_tail')).toEqual([{ dir: '/game', target: 'CrashLog' }])
  const tail = debugging(host).querySelector<HTMLElement>('pre.diag-tail')!
  expect(tail.getAttribute('aria-live')).toBe('off')
  expect(tail.tabIndex).toBe(0)
  expectSame(within(host).getByRole('group', { name: 'crashes.log' }), tail)
  expect(tail.textContent).toBe('log line\n')
  expect(debugging(host).querySelector<HTMLElement>('table')!.compareDocumentPosition(tail) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
  fake.on('read_log_tail', () => {
    throw 'LOG_MISSING'
  })
  await user.click(within(host).getByRole('button', { name: 'Show crashes.log' }))
  await settle()
  expect(host.textContent).toContain(en['error.LOG_MISSING'])
  expectAbsent(host.querySelector('pre.diag-tail'))
})

test('a successful Show clears an earlier failed Open', async () => {
  const { host, backend: fake } = await mountApp({
    state: STATES.full,
    located: '/game',
    overrides: {
      open_target: () => {
        throw 'OPEN_FAILED'
      },
    },
  })
  await openAdvanced(host)
  await user.click(within(host).getByRole('button', { name: 'Open trace.log' }))
  await settle()
  expect(fake.callsOf('open_target')).toEqual([{ dir: '/game', target: 'TraceLog' }])
  expect(host.textContent).toContain(en['error.OPEN_FAILED'])
  expect(en['error.OPEN_FAILED']).not.toMatch(/browser/i)
  await user.click(within(host).getByRole('button', { name: 'Show trace.log' }))
  await settle()
  expect(host.textContent).not.toContain(en['error.OPEN_FAILED'])
})

test('an elevated copy offers no Open buttons but still shows a log', async () => {
  const { host, backend: fake } = await mountApp({ state: STATES.full, located: '/game', info: { ...INFO, elevated: true } })
  await openAdvanced(host)
  expectAbsent(within(host).queryByRole('button', { name: 'Open trace.log' }))
  expectAbsent(within(host).queryByRole('button', { name: en['diag.openFolder'] }))
  await user.click(within(host).getByRole('button', { name: 'Show trace.log' }))
  expect(fake.callsOf('read_log_tail')).toEqual([{ dir: '/game', target: 'TraceLog' }])
  expect(fake.callsOf('open_target')).toEqual([])
})

test('an empty log says so', async () => {
  const { host, backend: fake } = await mountApp({ state: STATES.full, located: '/game', overrides: { read_log_tail: () => '' } })
  await openAdvanced(host)
  await user.click(within(host).getByRole('button', { name: 'Show trace.log' }))
  await settle()
  expect(host.querySelector<HTMLElement>('pre.diag-tail')!.textContent).toBe(en['diag.empty'])
  expect(fake.callsOf('read_log_tail')).toHaveLength(1)
})

test('without a game folder only the installer log can be opened', async () => {
  const { host } = await mountApp({ state: STATES.noFolder, located: null })
  await openAdvanced(host)
  expect((within(host).getByRole('button', { name: 'Show crashes.log' }) as HTMLInputElement).disabled).toBe(true)
  expect((within(host).getByRole('button', { name: 'Open blackops3patch-installer-error.log' }) as HTMLInputElement).disabled).toBe(false)
  expect((within(host).getByRole('button', { name: 'Show blackops3patch-installer-error.log' }) as HTMLInputElement).disabled).toBe(false)
  expect(within(host).queryByRole('button', { name: en['diag.copy'] })).not.toBe(null)
})

test('the debug log switch edits the conf, carries its hint, and follows the lock', async () => {
  const { host, backend: fake } = await mountApp({ state: STATES.full, located: '/game' })
  await openAdvanced(host)
  const sw = within(debugging(host)).getByLabelText(en['settings.debugLog'])
  expect(sw.getAttribute('role')).toBe('switch')
  const hint = host.ownerDocument.getElementById(sw.getAttribute('aria-describedby')!)!
  expect(hint.textContent).toBe('May slow the game while on.')
  await user.click(sw)
  await advance(750)
  expect(fake.saves.at(-1)!.cfg.debuglog).toBe(true)
  const locked = await mountApp({ state: STATES.notGameDir, located: '/x' })
  await openAdvanced(locked.host)
  expect(within(debugging(locked.host)).getByLabelText<HTMLInputElement>(en['settings.debugLog']).disabled).toBe(true)
  expect(debugging(locked.host).textContent).toContain(en['settings.notGameFolder'])
})

test('the debug-log tip names the trace log and the folder app_info sends', async () => {
  const { host } = await mountApp({ state: STATES.full, located: '/game', info: { ...INFO, trace_log: 'custom_trace.log', data_dir: 'custom_dir' } })
  await openAdvanced(host)
  const tip = within(debugging(host)).getByRole('button', { name: t('info.more', { topic: en['settings.debugLog'] }) })
  await user.hover(tip)
  await settle()
  expect(host.ownerDocument.getElementById(tip.getAttribute('aria-describedby')!)!.textContent).toBe('Writes custom_trace.log in the custom_dir folder inside the game folder.')
})

test('the last session is a row of the Debugging panel', async () => {
  const report = {
    session: { kind: 'checked' as const, at: null, counted: 22, off: 0, not_active_count: 0, not_active: [], online_refused: false, rows_missing: false },
    log_modified_secs: null,
    installed_secs: null,
    launch_option_confirmed: true,
  }
  const { host } = await mountApp({ state: STATES.full, located: '/game', lastSession: report })
  await openAdvanced(host)
  const row = within(debugging(host)).getByRole('group', { name: en['diag.lastSession'] })
  expect(row.textContent).toContain('All 22 protections were active last session')
})

test('the crashes are a row of the Debugging panel, read from core for the game folder', async () => {
  const crashLog = {
    more: false,
    entries: [
      {
        time_secs: null,
        version: '1.2.3',
        code: 'C0000005',
        exception: 'access violation',
        module: 'BlackOps3.exe+0x10',
        culprit: 'evil.dll+0x20',
        script: null,
        script_message: null,
        panic: null,
        fired: null,
      },
    ],
  }
  const { host, backend: fake } = await mountApp({ state: STATES.full, located: '/game', crashLog })
  await openAdvanced(host)
  await settle()
  expect(fake.callsOf('crash_log').at(-1)).toEqual({ dir: '/game' })
  const row = within(debugging(host)).getByRole('group', { name: en['diag.crashes'] })
  expect(row.textContent).toContain('Crash C0000005')
  expect(row.textContent).toContain('evil.dll+0x20')
  expect(row.compareDocumentPosition(debugging(host).querySelector('table')!) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
})

test('no crashes is a sentence; a failed read or no game folder leaves the row out', async () => {
  const { host } = await mountApp({ state: STATES.full, located: '/game' })
  await openAdvanced(host)
  await settle()
  expect(within(debugging(host)).getByRole('group', { name: en['diag.crashes'] }).textContent).toContain(en['crash.none'])
  const failed = await mountApp({
    state: STATES.full,
    located: '/game',
    overrides: {
      crash_log: () => {
        throw 'ACCESS_DENIED'
      },
    },
  })
  await openAdvanced(failed.host)
  await settle()
  expectAbsent(within(debugging(failed.host)).queryByRole('group', { name: en['diag.crashes'] }))
  const none = await mountApp({ state: STATES.noFolder, located: null })
  await openAdvanced(none.host)
  await settle()
  expect(none.backend.callsOf('crash_log')).toEqual([])
  expectAbsent(within(debugging(none.host)).queryByRole('group', { name: en['diag.crashes'] }))
})

test('a folder change drops the shown log and crashes, and late answers for the old folder', async () => {
  const report = (code: string) => ({
    more: false,
    entries: [{ time_secs: null, version: null, code, exception: null, module: null, culprit: null, script: null, script_message: null, panic: null, fired: null }],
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
  let setDir: (dir: string) => void = () => {}
  function Host() {
    const [dir, set] = useState('/a')
    setDir = set
    return <DebuggingPanel info={INFO} dir={dir} state={STATES.full} cfg={CFG} edit={() => {}} />
  }
  hold('crash_log')
  const host = mount(<Host />)
  await settle()
  await user.click(within(host).getByRole('button', { name: 'Show trace.log' }))
  await settle()
  within(host).getByRole('group', { name: 'trace.log' })
  hold('read_log_tail')
  await user.click(within(host).getByRole('button', { name: 'Show crashes.log' }))
  await act(async () => setDir('/b'))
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
  await act(async () => setDir('/c'))
  await settle()
  expectAbsent(within(host).queryByRole('group', { name: en['diag.crashes'] }))
})

type Opts = Parameters<typeof mountApp>[0]
type Backend = Awaited<ReturnType<typeof mountApp>>['backend']

async function withClipboard(opts: Opts, fn: (host: HTMLElement, written: string[], backend: Backend) => Promise<void>) {
  const written: string[] = []
  setClipboardWriter({
    writeText: async (v: string) => {
      written.push(v)
    },
  })
  try {
    const { host, backend } = await mountApp(opts)
    await openAdvanced(host)
    await fn(host, written, backend)
  } finally {
    setClipboardWriter({ writeText: ipc.clipboardWriteText })
  }
}

test('Copy diagnostics copies the report, which has no folder path, and no dsound section for an empty log', async () => {
  await withClipboard({ state: STATES.full, located: '/game', overrides: { read_log_tail: () => '' } }, async (host, written, fake) => {
    await user.click(within(debugging(host)).getByRole('button', { name: en['diag.copy'] }))
    await settle()
    expect(fake.callsOf('read_log_tail')).toEqual([{ dir: '/game', target: 'DsoundLog' }])
    expect(written).toHaveLength(1)
    expect(written[0]).toContain('blackops3patch installer 0.0.1 (commit 0123456789ab)')
    expect(written[0]).not.toContain('/game')
    expect(written[0]).not.toContain('dsound log')
  })
})

test('Copy diagnostics includes the dsound log tail when it has content', async () => {
  const tail = '--- launch: pid 4, tick 9 ---\r\nLoadLibrary failed: 126.\r\n'
  await withClipboard(
    { state: STATES.full, located: '/game', overrides: { read_log_tail: ({ target }: { target: string }) => (target === 'DsoundLog' ? tail : '') } },
    async (host, written) => {
      await user.click(within(debugging(host)).getByRole('button', { name: en['diag.copy'] }))
      await settle()
      expect(written[0]).toContain('dsound log (tail):\n--- launch: pid 4, tick 9 ---\nLoadLibrary failed: 126.\n')
      within(debugging(host)).getByRole('button', { name: en['action.copied'] })
    },
  )
})

test('Copy diagnostics still copies when the dsound log cannot be read, and reads none without a game folder', async () => {
  await withClipboard(
    {
      state: STATES.full,
      located: '/game',
      overrides: {
        read_log_tail: () => {
          throw 'LOG_MISSING'
        },
      },
    },
    async (host, written) => {
      await user.click(within(debugging(host)).getByRole('button', { name: en['diag.copy'] }))
      await settle()
      expect(written).toHaveLength(1)
      expect(written[0]).not.toContain('dsound log')
    },
  )
  await withClipboard({ state: STATES.noFolder, located: null }, async (host, written, fake) => {
    await user.click(within(debugging(host)).getByRole('button', { name: t('diag.copy') }))
    await settle()
    expect(fake.callsOf('read_log_tail')).toEqual([])
    expect(written).toHaveLength(1)
  })
})
