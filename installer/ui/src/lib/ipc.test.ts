// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect, afterEach } from 'bun:test'
import { readdirSync, readFileSync } from 'node:fs'
import { join, relative } from 'node:path'
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks'

import { fakeBackend } from '../testing/fakeBackend'
import { commands } from '../gen/bindings'
import * as ipc from './ipc.ts'
import en from '../i18n/en'
import { UpdateCheckError } from './updates'
import { useDom, nth } from '../testing/dom'

useDom()
afterEach(() => clearMocks())

function record(result: unknown = undefined) {
  const calls: { cmd: string; args: unknown }[] = []
  mockIPC((cmd, args) => {
    calls.push({ cmd, args })
    if (result instanceof Error || typeof result === 'string') throw result
    return result
  })
  return calls
}

test('every command sends the name and argument shape Rust declares, and there is none beyond this list', async () => {
  const calls = record()
  await ipc.locateGames()
  await ipc.steamStarts('/games/bo3')
  await ipc.appInfo()
  await ipc.licenceTexts()
  await ipc.loadConfig('/games/bo3')
  await ipc.saveConfig('/games/bo3', { playername: 'Tester' })
  await ipc.install('/games/bo3')
  await ipc.uninstall('/games/bo3')
  await ipc.launchGame('/games/bo3')
  await ipc.openTarget('/games/bo3', 'GameFolder')
  await ipc.readLogTail('/games/bo3', 'TraceLog')
  await ipc.linuxLaunchOption()
  await ipc.elevate('C:\\Games\\BO3\\', 'uninstall', false)
  await ipc.startupArgs()
  await ipc.installState('/games/bo3')
  await ipc.listModAnswers('/games/bo3')
  await ipc.lastSession('/games/bo3')
  await ipc.crashLog('/games/bo3')
  await ipc.clearModAnswer('/games/bo3', 'ab'.repeat(32))
  await ipc.clearModAnswers('/games/bo3')
  await ipc.betaStates('/games/bo3')
  await ipc.setBetaChoice('/games/bo3', 'NET-042', 'enforce')
  await ipc.loadPrefs()
  await ipc.savePrefs({ theme: 'dark' })
  await ipc.openReleasePage('v1.2.3')

  expect(calls).toEqual([
    { cmd: 'locate_games', args: {} },
    { cmd: 'steam_starts', args: { dir: '/games/bo3' } },
    { cmd: 'app_info', args: {} },
    { cmd: 'licence_texts', args: {} },
    { cmd: 'load_config', args: { dir: '/games/bo3' } },
    { cmd: 'save_config', args: { dir: '/games/bo3', cfg: { playername: 'Tester' } } },
    { cmd: 'install', args: { dir: '/games/bo3' } },
    { cmd: 'uninstall', args: { dir: '/games/bo3' } },
    { cmd: 'launch_game', args: { dir: '/games/bo3' } },
    { cmd: 'open_target', args: { dir: '/games/bo3', target: 'GameFolder' } },
    { cmd: 'read_log_tail', args: { dir: '/games/bo3', target: 'TraceLog' } },
    { cmd: 'linux_launch_option', args: {} },
    { cmd: 'elevate', args: { dir: 'C:\\Games\\BO3\\', resume: 'uninstall', settingsUnsaved: false } },
    { cmd: 'startup_args', args: {} },
    { cmd: 'install_state', args: { dir: '/games/bo3' } },
    { cmd: 'list_mod_answers', args: { dir: '/games/bo3' } },
    { cmd: 'last_session', args: { dir: '/games/bo3' } },
    { cmd: 'crash_log', args: { dir: '/games/bo3' } },
    { cmd: 'clear_mod_answer', args: { dir: '/games/bo3', sha256: 'ab'.repeat(32) } },
    { cmd: 'clear_mod_answers', args: { dir: '/games/bo3' } },
    { cmd: 'beta_states', args: { dir: '/games/bo3' } },
    { cmd: 'set_beta_choice', args: { dir: '/games/bo3', id: 'NET-042', choice: 'enforce' } },
    { cmd: 'load_prefs', args: {} },
    { cmd: 'save_prefs', args: { prefs: { theme: 'dark' } } },
    { cmd: 'open_release_page', args: { tag: 'v1.2.3' } },
  ])
  expect(new Set(calls.map(({ cmd }) => cmd)).size).toBe(Object.keys(commands).length)
})

test('a command hands back whatever Rust returned, untouched', async () => {
  const report = { displaced_dsound: 'dsound.dll.before-blackops3patch', older_backup: null }
  record(report)
  expect(await ipc.install('/games/bo3')).toEqual(report)
})

test('a rejection reaches the caller as the bare string Rust sent', async () => {
  record(ipc.NEEDS_ELEVATION)
  expect(await ipc.install('/games/bo3').catch((e: unknown) => e)).toBe('NEEDS_ELEVATION')
})

test('a sentinel matches only itself, exactly', () => {
  expect(ipc.isSentinel('NEEDS_ELEVATION', ipc.NEEDS_ELEVATION)).toBe(true)
  expect(ipc.isSentinel('GAME_IS_RUNNING', ipc.NEEDS_ELEVATION)).toBe(false)
  expect(ipc.isSentinel('NEEDS_ELEVATION:x', ipc.NEEDS_ELEVATION)).toBe(false)
})

test('a sentinel is never matched by substring', () => {
  for (const nearly of [
    'Install failed: NEEDS_ELEVATION',
    'NEEDS_ELEVATION ',
    ' NEEDS_ELEVATION',
    'needs_elevation',
    'NEEDS_ELEVATION_NOW',
    'That folder needs administrator rights.',
  ]) {
    expect([nearly, ipc.isSentinel(nearly, ipc.NEEDS_ELEVATION)]).toEqual([nearly, false])
  }
})

test('only a bare string can be a sentinel', () => {
  expect(ipc.isSentinel(new Error('NEEDS_ELEVATION'), ipc.NEEDS_ELEVATION)).toBe(false)
  expect(ipc.isSentinel({ message: 'NEEDS_ELEVATION' }, ipc.NEEDS_ELEVATION)).toBe(false)
  expect(ipc.isSentinel(null, ipc.NEEDS_ELEVATION)).toBe(false)
  expect(ipc.isSentinel(undefined, ipc.NEEDS_ELEVATION)).toBe(false)
})

test('errorText maps every code to its catalogue sentence', () => {
  for (const c of ipc.ERROR_CODES) expect([c, ipc.errorText(c)]).not.toEqual([c, `error.${c}`])
  expect(ipc.errorText('ACCESS_DENIED')).toBe(en['error.ACCESS_DENIED'])
  expect(
    ipc
      .errorText('ACCESS_DENIED')
      .split(/[.!?](\s|$)/)
      .filter((s) => s && s.trim()).length,
  ).toBe(1)
  expect(ipc.errorText('ACCESS_DENIED')).not.toMatch(/write to the game folder/)
  expect(ipc.errorText('GAME_IS_RUNNING')).toBe(en['error.GAME_IS_RUNNING'])
  expect(ipc.errorText('IO_OTHER:5')).toBe('The system reported error 5.')
  expect(ipc.errorText('EMBEDDED_PAYLOAD_INVALID:blackops3patch_activate')).toBe(en['error.EMBEDDED_PAYLOAD_INVALID'].replace('{detail}', 'blackops3patch_activate'))
  expect(ipc.errorText('Permission denied (os error 13)')).toBe('Unexpected error: Permission denied (os error 13)')
  expect(ipc.errorText(new Error('boom'))).toBe('Something went wrong inside this tool: boom')
  expect(ipc.errorText(new UpdateCheckError('UPDATE_HTTP', { status: 502 }))).toBe('GitHub answered with HTTP 502.')
  expect(ipc.errorText('NOT_A_GAME_DIR')).toBe(en['error.NOT_A_GAME_DIR'])
})

test('a code whose sentence needs a detail it did not get never shows a raw hole', () => {
  expect(ipc.errorText('IO_OTHER')).toBe('Unexpected error: IO_OTHER')
  expect(ipc.errorText(new UpdateCheckError('UPDATE_HTTP'))).toBe('Unexpected error: UPDATE_HTTP')
  expect(ipc.errorText('IO_OTHER:')).toBe('Unexpected error: IO_OTHER')
  expect(ipc.errorText('EMBEDDED_PAYLOAD_INVALID:')).toBe('Unexpected error: EMBEDDED_PAYLOAD_INVALID')
})

test('errorCode splits a code from its detail, and anything unknown is UNKNOWN or UNEXPECTED', () => {
  expect(ipc.errorCode('DISK_FULL')).toEqual({ code: 'DISK_FULL', detail: null })
  expect(ipc.errorCode('IO_OTHER:5')).toEqual({ code: 'IO_OTHER', detail: '5' })
  expect(ipc.errorCode('EMBEDDED_PAYLOAD_INVALID:a:b')).toEqual({ code: 'EMBEDDED_PAYLOAD_INVALID', detail: 'a:b' })
  expect(ipc.errorCode('disk full')).toEqual({ code: 'UNKNOWN', detail: 'disk full' })
  expect(ipc.errorCode('needs_elevation')).toEqual({ code: 'UNKNOWN', detail: 'needs_elevation' })
  expect(ipc.errorCode(new UpdateCheckError('UPDATE_TIMEOUT'))).toEqual({ code: 'UPDATE_TIMEOUT', detail: null })
  expect(ipc.errorCode({ message: 'boom' })).toEqual({ code: 'UNEXPECTED', detail: 'boom' })
  expect(ipc.errorCode(Object.assign(new Error('nope'), { code: 'ENOENT' }))).toEqual({ code: 'UNEXPECTED', detail: 'nope' })
  expect(ipc.errorCode(42)).toEqual({ code: 'UNKNOWN', detail: '42' })
  expect(ipc.errorCode(null)).toEqual({ code: 'UNKNOWN', detail: 'null' })
})

const importedModules = (text: string) => [...text.matchAll(/(?:\bfrom|\bimport|\brequire)\s*\(?\s*['"`]([^'"`]+)['"`]/g)].flatMap((m) => m[1] ?? [])
const isSource = (name: string) => /\.[mc]?[jt]sx?$/.test(name) && !/\.test\.[mc]?[jt]sx?$/.test(name)
const isGen = (spec: string) => /(?:^|\/)gen\//.test(spec)

test('the import scan catches every import form and file extension', () => {
  const forms = [
    "import { invoke } from '@tauri-apps/api/core'",
    'import type { X } from "@tauri-apps/api/core"',
    "export * from '@tauri-apps/api/core'",
    "import '@tauri-apps/api/core'",
    "await import('@tauri-apps/api/core')",
    'await import(`@tauri-apps/api/core`)',
    "const m = require('@tauri-apps/api/core')",
    "import {\n  invoke,\n} from\n  '@tauri-apps/api/core'",
  ]
  for (const f of forms) expect(importedModules(f)).toEqual(['@tauri-apps/api/core'])
  expect(importedModules("import { commands } from '../gen/bindings'").some(isGen)).toBe(true)
  expect(importedModules("const important = 'x'; reimport('y')")).toEqual([])
  for (const n of ['a.ts', 'a.tsx', 'a.js', 'a.jsx', 'a.mjs', 'a.cjs', 'a.mts', 'a.cts']) expect(isSource(n)).toBe(true)
  for (const n of ['a.test.ts', 'a.test.mts', 'a.css', 'a.json', 'a.d.css']) expect(isSource(n)).toBe(false)
})

test('no module but lib/ipc imports @tauri-apps or src/gen', () => {
  const root = new URL('..', import.meta.url).pathname
  const offenders: string[] = []
  let scanned = 0
  const walk = (dir: string) => {
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
      const path = join(dir, entry.name)
      const rel = relative(root, path).split('\\').join('/')
      if (entry.isDirectory()) walk(path)
      else if (isSource(entry.name) && rel !== 'lib/ipc.ts') {
        scanned++
        const mods = importedModules(readFileSync(path, 'utf8'))
        const tauri = mods.filter((m) => m.startsWith('@tauri-apps/'))
        const allowed = rel === 'gen/bindings.ts' ? ['@tauri-apps/api/core'] : rel.startsWith('testing/') ? ['@tauri-apps/api/mocks'] : []
        if (tauri.some((m) => !allowed.includes(m)) || mods.some(isGen)) offenders.push(rel)
      }
    }
  }
  walk(root)
  expect(scanned).toBeGreaterThan(10)
  expect(offenders).toEqual([])
  expect(typeof ipc.clipboardWriteText).toBe('function')
})

type Seen = [string, { title?: string; okLabel?: string; kind?: string; cancelLabel?: string }][]
type DialogApi = ipc.DialogApi

test('setDialogApi routes confirmUser and pickFolder, and returns the API it replaced', async () => {
  const seen: Seen = []
  const api = {
    confirm: async (text: string, opts: Seen[number][1]) => {
      seen.push([text, opts])
      return true
    },
    open: async () => ['not', 'a string'],
  } as DialogApi
  const prev = ipc.setDialogApi(api)
  try {
    expect(await ipc.confirmUser('Remove?', { title: 'T' })).toBe(true)
    expect(nth(seen, 0)[0]).toBe('Remove?')
    expect(nth(seen, 0)[1].title).toBe('T')
    expect(await ipc.pickFolder('x')).toBe(null)
  } finally {
    expect(ipc.setDialogApi(prev)).toBe(api)
  }
})

test('confirmUser always passes translated button labels', async () => {
  const seen: Seen = []
  const previous = ipc.setDialogApi({
    confirm: async (text: string, o: Seen[number][1]) => {
      seen.push([text, o])
      return true
    },
    open: async () => null,
  } as DialogApi)
  try {
    expect(await ipc.confirmUser('Sure?', { title: 'T' })).toBe(true)
    expect(seen[0]).toEqual(['Sure?', { title: 'T', kind: 'warning', okLabel: en['action.ok'], cancelLabel: en['action.cancel'] }])
    await ipc.confirmUser('Sure?', { title: 'T', okLabel: 'Uninstall' })
    expect(nth(seen, 1)[1].okLabel).toBe('Uninstall')
  } finally {
    ipc.setDialogApi(previous)
  }
})

test('without a webview, setWindowTitle rejects instead of throwing', async () => {
  const previous = ipc.setWindowApi(null)
  try {
    let p: Promise<void> | undefined
    expect(() => {
      p = ipc.setWindowTitle('X')
    }).not.toThrow()
    let rejected = false
    await p?.catch(() => {
      rejected = true
    })
    expect(rejected).toBe(true)
  } finally {
    ipc.setWindowApi(previous)
  }
})

test('setWindowTitle goes through the window api', async () => {
  const seen: string[] = []
  const previous = ipc.setWindowApi({
    setTitle: async (s: string) => {
      seen.push(s)
    },
    onClose: async () => () => {},
    onFocus: async () => () => {},
  })
  try {
    await ipc.setWindowTitle('X')
    expect(seen).toEqual(['X'])
  } finally {
    ipc.setWindowApi(previous)
  }
})

test('work that fails before a close does not stop the window closing', async () => {
  let close: () => Promise<void> = async () => {
    throw new Error('no listener')
  }
  const previous = ipc.setWindowApi({
    setTitle: async () => {},
    onClose: async (before) => {
      close = before
      return () => {}
    },
    onFocus: async () => () => {},
  })
  try {
    await ipc.beforeWindowClose(async () => {
      throw new Error('save failed')
    })
    await close()
    await ipc.beforeWindowClose(() => {
      throw new Error('threw before its promise')
    })
    await close()
  } finally {
    ipc.setWindowApi(previous)
  }
})

test("only the main window's own page may make calls, and exactly those it needs, destroying the window on close included", async () => {
  const folder = new URL('../../../src-tauri/capabilities/', import.meta.url)
  expect(readdirSync(folder)).toEqual(['default.json'])
  const capability = await Bun.file(new URL('default.json', folder)).json()
  expect(capability.windows).toEqual(['main'])
  expect(capability.webviews).toBeUndefined()
  expect(capability.remote).toBeUndefined()
  expect(capability.permissions.toSorted()).toEqual([
    'clipboard-manager:allow-write-secret',
    'clipboard-manager:allow-write-text',
    'core:event:allow-listen',
    'core:event:allow-unlisten',
    'core:window:allow-destroy',
    'core:window:allow-set-title',
    'dialog:allow-message',
    'dialog:allow-open',
    'process:allow-exit',
  ])
})

test("the limit on saving at the close is the page's own, not the one after which the window goes anyway", async () => {
  const main = await Bun.file(new URL('../../../src-tauri/src/main.rs', import.meta.url)).text()
  const seconds = /const PAGE_CLOSE_WAIT: Duration = Duration::from_secs\((\d+)\);/.exec(main)?.[1]
  expect(Number(seconds) * 1000).toBeGreaterThanOrEqual(ipc.CLOSE_WAIT_MS + 1000)
})

test('the words of crash.log the window compares are the ones the patch writes', async () => {
  const rust = await Bun.file(new URL('../../../../crates/contracts/src/crashlog.rs', import.meta.url)).text()
  const word = (name: string) => new RegExp(`pub const ${name}: &str = "(.*)";`).exec(rust)?.[1]
  const names = ['CULPRIT_NONE', 'CULPRIT_UNCHECKED', 'SCRIPT_CLIENT'] as const
  expect(names.map(word)).toEqual(names.map((n) => ipc[n]))
})

test('Quit exits once the waiting work ends, also when it fails', async () => {
  const order: string[] = []
  const b = fakeBackend({
    overrides: {
      'plugin:process|exit': () => {
        order.push('exit')
        return null
      },
    },
  })
  try {
    await ipc.exitAppAfter(async () => {
      await Promise.resolve()
      order.push('saved')
    })
    await ipc.exitAppAfter(async () => {
      throw 'DISK_FULL'
    })
    expect(order).toEqual(['saved', 'exit', 'exit'])
  } finally {
    b.restore()
  }
})
