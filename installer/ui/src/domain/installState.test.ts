// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect } from 'bun:test'
import {
  protectionOf,
  patchDone,
  fileNames,
  primaryActionOf,
  PRIMARY_LABEL,
  setupStepsOf,
  setupNeeded,
  SETUP_STEPS,
  playGate,
  formLockOf,
  buildLabel,
  autoLaunchAllowed,
  launchOptionConfirmed,
  withLaunchConfirmation,
  withKnownGaps,
  SESSION_KEYS,
  START_KEYS,
  currentChecklist,
  statusOf,
  protectionStatus,
  patchFilesOf,
  PATCH_FILES,
} from './installState'
import { STATES, checkedReport } from '../testing/fixtures'
import en from '../i18n/en'
import type { Args, Catalogue, Message, MessageKey } from '../i18n/index'
import type { InstallState, LastSessionReport, StartOutcome } from '../lib/ipc'
import type { Action, FolderState, Gap, Level, PatchFiles, PrimaryAction, Protection, SetupStep, Tone } from './installState'

const N = { patch: 'P.dll', proxy: 'D.dll' }
const EN: Catalogue = en
const m = (key: MessageKey, args?: Args): Message => ({ key, args })
type StateName = keyof typeof STATES
type Verdict = Pick<LastSessionReport, 'session' | 'launch_option_confirmed'> & Partial<LastSessionReport>

test.each<[string | null, InstallState, Level, Message | null, Message | null, Action]>([
  [null, STATES.noFolder, 'none', m('state.noFolder'), m('protection.actionBrowse'), 'browse'],
  ['/x', STATES.notGameDir, 'none', m('state.notGameDir'), m('protection.actionBrowse'), 'browse'],
  ['/g', STATES.notInstalled, 'none', m('state.notInstalled'), m('protection.actionInstall'), 'install'],
  ['/g', { ...STATES.notInstalled, foreign_dsound: true }, 'none', m('state.notInstalled'), m('protection.actionInstall'), 'install'],
  ['/x', STATES.wrongFolder, 'partial', m('protection.wrongFolder'), m('protection.actionBrowse'), 'browse'],
  ['/g', STATES.foreign, 'partial', m('protection.foreignBlocked'), m('protection.actionMoveAside'), 'install'],
  ['/g', STATES.proxyOnly, 'partial', m('protection.halfInstalled', { file: 'P.dll' }), m('protection.actionRepair'), 'install'],
  ['/g', STATES.patchOnly, 'partial', m('protection.halfInstalled', { file: 'D.dll' }), m('protection.actionRepair'), 'install'],
  ['/g', STATES.unsupported, 'partial', m('build.unsupportedTitle'), null, 'none'],
  ['/g', STATES.full, 'full', null, null, 'launch'],
  ['/g', STATES.fullNoConf, 'full', null, null, 'launch'],
])('protectionOf(%p, …)', (dir, s, level, text, hint, action) => expect(protectionOf(dir, s, N)).toEqual({ level, text, hint, action }))

test('a stale file is partial with a Repair action, never full', () => {
  for (const k of ['patch_matches_payload', 'dsound_matches_payload']) {
    const p = protectionOf('/g', { ...STATES.full, [k]: false }, N)
    expect(p).toMatchObject({ level: 'partial', text: { key: 'protection.stale' }, action: 'install' })
    expect(primaryActionOf(p, true)).toBe('repair')
  }
})

test('unknown (null) never demotes', () => expect(protectionOf('/g', { ...STATES.full, patch_matches_payload: null, dsound_matches_payload: null }, N).level).toBe('full'))

test('a half install stays half-installed, not stale', () =>
  expect(protectionOf('/g', { ...STATES.proxyOnly, dsound_matches_payload: false }, N).text?.key).toBe('protection.halfInstalled'))

test('an unreadable game file keeps Play without a confirm, but never starts by itself', () => {
  const p = protectionOf('/g', STATES.unreadable, N)
  expect(p).toEqual({ level: 'warn', text: null, hint: m('build.unreadableTip'), action: 'launch', filesComplete: true, gap: 'unreadable' })
  expect(playGate(p)).toBe('go')
  expect(primaryActionOf(p, true)).toBe('play')
  expect(autoLaunchAllowed({ level: p.level, isLinux: false })).toBe(false)
})

test.each<[StateName, boolean | null, SetupStep | null]>([
  ['noFolder', null, 'folder'],
  ['notGameDir', null, 'folder'],
  ['wrongFolder', true, 'folder'],
  ['notInstalled', null, 'settings'],
  ['notInstalled', false, 'install'],
  ['proxyOnly', true, 'install'],
  ['foreign', false, 'install'],
  ['fullNoConf', true, null],
  ['fullNoConf', null, 'settings'],
  ['full', null, 'settings'],
  ['full', true, null],
  ['full', false, null],
])('setupStepsOf(STATES.%s, checkupdatesonlaunch=%p): the first step to do is %p', (name, upd, todo) => {
  const steps = setupStepsOf(STATES[name], { checkupdatesonlaunch: upd })
  expect(steps.find((s) => !s.done)?.id ?? null).toBe(todo)
  expect(steps.map((s) => s.id)).toEqual([...SETUP_STEPS])
})

test('the setup flow has three steps: folder, settings, install', () => {
  expect(SETUP_STEPS).toEqual(['folder', 'settings', 'install'])
})

test('a prefs object without the key counts as unanswered', () => {
  expect(
    setupStepsOf(STATES.full, {})
      .filter((s) => !s.done)
      .map((s) => s.id),
  ).toEqual(['settings'])
})

test('setup opens by itself with no game folder, no install, or an unanswered update choice', () => {
  expect(setupNeeded(STATES.noFolder, { checkupdatesonlaunch: true })).toBe(true)
  expect(setupNeeded(STATES.notInstalled, { checkupdatesonlaunch: false })).toBe(true)
  expect(setupNeeded(STATES.full, { checkupdatesonlaunch: null })).toBe(true)
  expect(setupNeeded(STATES.full, { checkupdatesonlaunch: false })).toBe(false)
  expect(setupNeeded(STATES.fullNoConf, { checkupdatesonlaunch: true })).toBe(false)
})

test("an elevated copy ignores the preferences: they may be another account's", () => {
  expect(setupNeeded(STATES.full, { checkupdatesonlaunch: null }, { elevated: true })).toBe(false)
  expect(setupNeeded(STATES.notInstalled, { checkupdatesonlaunch: null }, { elevated: true })).toBe(true)
  expect(setupNeeded(STATES.noFolder, {}, { elevated: true })).toBe(true)
})

test('patchDone excludes a foreign dsound', () => {
  expect(patchDone(STATES.full)).toBe(true)
  expect(patchDone(STATES.foreign)).toBe(false)
  expect(patchDone(STATES.proxyOnly)).toBe(false)
})

test('fileNames falls back per field while app_info is missing', () => {
  expect(fileNames(null)).toEqual({ patch: '', proxy: 'dsound.dll' })
  expect(fileNames({ patch_dll: 'a.dll', proxy_dll: 'b.dll' })).toEqual({ patch: 'a.dll', proxy: 'b.dll' })
})

test.each<[Pick<Protection, 'level' | 'action'>, boolean, PrimaryAction]>([
  [{ level: 'none', action: 'browse' }, false, 'checking'],
  [{ level: 'full', action: 'launch' }, false, 'checking'],
  [{ level: 'none', action: 'browse' }, true, 'browse'],
  [{ level: 'none', action: 'install' }, true, 'install'],
  [{ level: 'partial', action: 'browse' }, true, 'browse'],
  [{ level: 'partial', action: 'install' }, true, 'repair'],
  [{ level: 'partial', action: 'none' }, true, 'none'],
  [{ level: 'full', action: 'launch' }, true, 'play'],
])('primaryActionOf(%o, %p) is %p', (prot, probed, want) => {
  expect(primaryActionOf(prot, probed)).toBe(want)
})

test('every primary action but checking and none has a label key that exists', () => {
  expect(Object.keys(PRIMARY_LABEL).sort()).toEqual(['browse', 'install', 'play', 'repair'])
  for (const k of Object.values(PRIMARY_LABEL)) expect(EN[k]).toBeDefined()
})

const PRIMARY: Record<StateName, PrimaryAction> = {
  noFolder: 'browse',
  notGameDir: 'browse',
  notInstalled: 'install',
  wrongFolder: 'browse',
  foreign: 'repair',
  proxyOnly: 'repair',
  patchOnly: 'repair',
  unsupported: 'none',
  unreadable: 'play',
  full: 'play',
  fullNoConf: 'play',
}

test.each(Object.keys(STATES) as StateName[])('STATES.%s maps to its primary action', (name) => {
  expect(primaryActionOf(protectionOf('/game', STATES[name], N), true)).toBe(PRIMARY[name])
})

test('the stepper never contradicts the status panel: protected folders have a done install step', () => {
  for (const [name, s] of Object.entries(STATES)) {
    if (protectionOf('/g', s, { patch: 'p', proxy: 'd' }).level !== 'full') continue
    expect(setupStepsOf(s, { checkupdatesonlaunch: true }).find((x) => x.id === 'install')?.done, name).toBe(true)
  }
})

test('playGate only lets a full install through', () => {
  expect(playGate({ level: 'full', action: 'launch' })).toBe('go')
  for (const l of ['partial', 'none', 'warn'] as const) expect(playGate({ level: l })).toBe('confirm')
})

test('formLockOf locks the form unless the folder is the game folder', () => {
  expect(formLockOf(null, STATES.noFolder)).toEqual({ key: 'settings.needFolder' })
  expect(formLockOf('/x', STATES.notGameDir)).toEqual({ key: 'settings.notGameFolder' })
  expect(formLockOf('/x', STATES.wrongFolder)).toEqual({ key: 'settings.notGameFolder' })
  expect(formLockOf('/game', STATES.notInstalled)).toBe(null)
  expect(formLockOf('/game', STATES.full)).toBe(null)
  expect(formLockOf('/game', undefined)).toEqual({ key: 'settings.notGameFolder' })
  for (const k of ['settings.needFolder', 'settings.notGameFolder']) expect(EN[k]).toBeDefined()
})

test('formLockOf locks the form while an uninstall runs, and only then', () => {
  expect(formLockOf('/game', STATES.full, { uninstalling: true })).toEqual({ key: 'settings.uninstalling' })
  expect(formLockOf('/game', STATES.full, { asking: true })).toBe(null)
  expect(formLockOf(null, STATES.noFolder, { uninstalling: true })).toEqual({ key: 'settings.needFolder' })
})

test('while the uninstall question is open the form is locked, but nothing says it runs', () => {
  expect(formLockOf('/game', STATES.full, { uninstalling: true, asking: true })).toEqual({ key: 'settings.asking' })
})

test('buildLabel is the two header ids in fixed-width hex (core sends no name)', () => {
  expect(buildLabel({ time_date_stamp: 0x6a7b6355, size_of_image: 0x1d75bc00, entry_point: 0, supported: true })).toBe('6A7B6355-1D75BC00')
  expect(buildLabel({ time_date_stamp: 1, size_of_image: 2, entry_point: 0, supported: true })).toBe('00000001-00000002')
  expect(buildLabel(null)).toBe(null)
  expect(buildLabel(undefined)).toBe(null)
})

test('autoLaunchAllowed: only a full install, and on Linux only once the launch option is confirmed', () => {
  expect(autoLaunchAllowed({ level: 'full', isLinux: false })).toBe(true)
  expect(autoLaunchAllowed({ level: 'partial', isLinux: false })).toBe(false)
  expect(autoLaunchAllowed({ level: 'none', isLinux: false })).toBe(false)
  expect(autoLaunchAllowed({ level: 'warn', isLinux: true, launchOptionConfirmed: false })).toBe(false)
  expect(autoLaunchAllowed({ level: 'full', isLinux: true, launchOptionConfirmed: false })).toBe(false)
  expect(autoLaunchAllowed({ level: 'full', isLinux: true })).toBe(false)
  expect(autoLaunchAllowed({ level: 'full', isLinux: true, launchOptionConfirmed: true })).toBe(true)
  expect(autoLaunchAllowed({ level: undefined, isLinux: false })).toBe(false)
})

test('autoLaunchAllowed: never when Steam starts a different copy than the adopted one', () => {
  expect(autoLaunchAllowed({ level: 'full', isLinux: false, otherCopy: true })).toBe(false)
  expect(autoLaunchAllowed({ level: 'full', isLinux: false, otherCopy: false })).toBe(true)
})

test("launchOptionConfirmed reads core's verdict only", () => {
  expect(launchOptionConfirmed({ session: { kind: 'checked' }, launch_option_confirmed: true } as LastSessionReport)).toBe(true)
  expect(launchOptionConfirmed({ session: { kind: 'checked' }, launch_option_confirmed: false } as LastSessionReport)).toBe(false)
  expect(launchOptionConfirmed(null)).toBe(false)
  expect(launchOptionConfirmed(undefined)).toBe(false)
})

test('an unconfirmed Linux install is not green, and Play does not ask', () => {
  const full = protectionOf('/game', STATES.full, N)
  const p = withLaunchConfirmation(full, { isLinux: true, confirmed: false })
  expect(p).toMatchObject({ level: 'warn', action: 'launch', gap: 'launch' })
  expect(p.text).toBeUndefined()
  expect(p.hint).toBeUndefined()
  expect(primaryActionOf(p, true)).toBe('play')
  expect(playGate(p)).toBe('go')
  expect(withLaunchConfirmation(full, { isLinux: true, confirmed: true })).toBe(full)
  expect(withLaunchConfirmation(full, { isLinux: false, confirmed: false })).toBe(full)
  const half = protectionOf('/game', STATES.proxyOnly, N)
  expect(withLaunchConfirmation(half, { isLinux: true, confirmed: false })).toBe(half)
})

const checked = (n: number, confirmed = true) => checkedReport({ not_active_count: n }, { launch_option_confirmed: confirmed })
test.each<[string, boolean, Verdict | null, Level, Gap | undefined, Message | null]>([
  ['plain full', false, null, 'full', undefined, null],
  ['all active', false, checked(0), 'full', undefined, null],
  ['other copy', true, null, 'warn', 'otherCopy', m('protection.otherCopyTip')],
  ['other copy beats not active', true, checked(2), 'warn', 'otherCopy', m('protection.otherCopyTip')],
  ['not active', false, checked(2), 'warn', 'notActive', m('protection.notActiveTip')],
  ['not active, unconfirmed', false, checked(2, false), 'full', undefined, null],
  ['no log', false, { session: { kind: 'no_log' }, launch_option_confirmed: false }, 'full', undefined, null],
])('withKnownGaps: %s', (_, otherCopy, report, level, gap, hint) => {
  const full = protectionOf('/b', STATES.full, N)
  const p = withKnownGaps(full, { otherCopy, steam: '/a', report })
  expect(p.level).toBe(level)
  expect(p.gap).toEqual(gap)
  expect(p.text ?? null).toBe(null)
  expect(p.hint).toEqual(hint)
  expect(primaryActionOf(p, true)).toBe('play')
  expect(playGate(p)).toBe('go')
})

test('withKnownGaps leaves anything short of full alone', () => {
  for (const s of [STATES.proxyOnly, STATES.unsupported, STATES.notInstalled]) {
    const p = protectionOf('/b', s, N)
    expect(withKnownGaps(p, { otherCopy: true, steam: '/a', report: checked(3) })).toBe(p)
  }
  const warn = withLaunchConfirmation(protectionOf('/b', STATES.full, N), { isLinux: true, confirmed: false })
  expect(withKnownGaps(warn, { otherCopy: false, report: checked(3) })).toBe(warn)
  for (const k of ['protection.otherCopyTip', 'protection.notActiveTip']) expect(EN[k]).toBeDefined()
})

test('withKnownGaps: another copy outranks an unconfirmed launch option', () => {
  const warn = withLaunchConfirmation(protectionOf('/b', STATES.full, N), { isLinux: true, confirmed: false })
  expect(withKnownGaps(warn, { otherCopy: true, steam: '/a' })).toMatchObject({ level: 'warn', gap: 'otherCopy', hint: { key: 'protection.otherCopyTip' } })
})

test('SESSION_KEYS names a sentence for each kind that is not a checklist', () => {
  expect(SESSION_KEYS).toEqual({ no_log: 'session.noLog', no_checklist: 'session.noChecklist', unknown_format: 'session.unknownFormat' })
  for (const k of Object.values(SESSION_KEYS)) expect(EN[k]).toBeDefined()
})

type Facts = Partial<Parameters<typeof protectionStatus>[3]>
const seen = (dir: string | null, s: FolderState, facts: Facts = {}) =>
  protectionStatus(dir, s, N, { isLinux: false, otherCopy: false, steam: '/a', report: checked(0), probed: true, ...facts })

test.each<[StateName, string | null, Tone, MessageKey]>([
  ['noFolder', null, 'neutral', 'status.notInstalled'],
  ['notGameDir', '/x', 'warn', 'status.notGameDir'],
  ['notInstalled', '/g', 'neutral', 'status.notInstalled'],
  ['wrongFolder', '/x', 'danger', 'status.notProtected'],
  ['foreign', '/g', 'warn', 'status.needsAttention'],
  ['proxyOnly', '/g', 'warn', 'status.needsAttention'],
  ['patchOnly', '/g', 'warn', 'status.needsAttention'],
  ['unsupported', '/g', 'danger', 'status.notProtected'],
  ['unreadable', '/g', 'warn', 'status.needsAttention'],
  ['full', '/g', 'ok', 'status.protected'],
  ['fullNoConf', '/g', 'ok', 'status.protected'],
])('statusOf over STATES.%s', (name, dir, tone, word) => {
  const r = seen(dir, STATES[name]).status
  expect(r.tone).toBe(tone)
  expect(r.word.key).toBe(word)
  expect(r.detail === null || typeof r.detail.key === 'string').toBe(true)
  if (tone === 'warn') expect(r.detail).not.toBeNull()
  if (tone !== 'ok') expect(r.word.key).not.toBe('status.protected')
})

test('statusOf: a chosen folder that is not the game is its own warning', () => {
  expect(seen('/x', STATES.notGameDir).status).toEqual({
    tone: 'warn',
    word: m('status.notGameDir'),
    detail: m('state.notGameDir'),
  })
  expect(seen(null, STATES.noFolder).status).toMatchObject({ tone: 'neutral', word: { key: 'status.notInstalled' } })
})

test('statusOf: out of date is a warning with its own sentence', () => {
  const r = seen('/g', { ...STATES.full, patch_matches_payload: false }).status
  expect(r).toMatchObject({ tone: 'warn', word: { key: 'status.needsAttention' }, detail: { key: 'protection.stale' } })
})

test('statusOf: Linux with the launch option unconfirmed is neutral "Installed" and names the launch option', () => {
  const r = seen('/g', STATES.full, { isLinux: true, report: checked(0, false) }).status
  expect(r).toEqual({ tone: 'neutral', word: m('status.installed'), detail: m('state.detailLaunchOption') })
  expect(seen('/g', STATES.full, { isLinux: true }).status.tone).toBe('ok')
  expect(seen('/g', STATES.full).status.tone).toBe('ok')
})

test('statusOf: a log that could not be read is said, on both systems, and never clears or adds a verdict', () => {
  for (const isLinux of [false, true]) {
    const { prot, status } = seen('/g', STATES.full, { isLinux, report: null, sessionUnread: true })
    expect(status).toEqual({ tone: 'neutral', word: m('status.installed'), detail: m('state.detailSessionUnread') })
    expect([playGate(prot), autoLaunchAllowed({ level: prot.level, isLinux })]).toEqual(['go', !isLinux])
  }
  for (const s of [STATES.proxyOnly, STATES.notInstalled, STATES.unsupported]) {
    expect(seen('/g', s, { report: null, sessionUnread: true }).status).toEqual(seen('/g', s, { report: null }).status)
  }
})

test('until the platform is known the launch option is not named, and nothing is called Protected', () => {
  const r = seen('/g', STATES.full, { isLinux: null, report: null }).status
  expect(r).toEqual({ tone: 'neutral', word: m('status.installed'), detail: null })
})

test('statusOf: another copy and a confirmed NOT ACTIVE session are warnings', () => {
  const other = seen('/g', STATES.full, { otherCopy: true }).status
  expect(other).toMatchObject({ tone: 'warn', word: { key: 'status.needsAttention' }, detail: { key: 'state.detailOtherCopy', args: { steam: '/a' } } })
  expect(seen('/g', STATES.full, { isLinux: true, otherCopy: true, report: checked(0, false) }).status).toEqual(other)
  const gap = seen('/g', STATES.full, { report: checked(2) }).status
  expect(gap).toMatchObject({ tone: 'warn', detail: { key: 'state.detailNotActive', args: { count: 2 } } })
})

test('statusOf: with no sign that the game loaded the patch it is "Installed", and Play still works unasked', () => {
  for (const report of [null, checked(2, false), { session: { kind: 'no_log' }, launch_option_confirmed: false, last_start: null } as const]) {
    const { prot, primary, status } = seen('/g', STATES.full, { report })
    expect(status).toEqual({ tone: 'neutral', word: m('status.installed'), detail: m('state.detailUnproven') })
    expect([prot.level, playGate(prot), primary]).toEqual(['full', 'go', 'play'])
  }
})

const started = (outcome: StartOutcome, extra: Partial<LastSessionReport> = {}): LastSessionReport => ({
  ...checked(0),
  log_modified_secs: 50,
  ...extra,
  last_start: { outcome, secs: 100 },
})
test.each<[StartOutcome, Tone, MessageKey, 'go' | 'confirm', PrimaryAction]>([
  ['active', 'ok', 'status.protected', 'go', 'play'],
  ['degraded', 'warn', 'status.needsAttention', 'go', 'play'],
  ['unfinished', 'warn', 'status.needsAttention', 'go', 'play'],
  ['unsupported_build', 'danger', 'status.notProtected', 'confirm', 'play'],
  ['hooking_failed', 'danger', 'status.notProtected', 'confirm', 'repair'],
  ['integrity_failed', 'danger', 'status.notProtected', 'confirm', 'repair'],
])('the last start decides over an older checklist: %s', (outcome, tone, word, gate, action) => {
  const { prot: p, primary, status: r } = seen('/g', STATES.full, { report: started(outcome) })
  expect([r.tone, r.word.key, playGate(p), primary]).toEqual([tone, word, gate, action])
  expect(r.detail?.key).toBe(outcome === 'active' ? 'state.detailActive' : START_KEYS[outcome])
  if (p.hint) expect(EN[p.hint.key]).toBeDefined()
  expect(autoLaunchAllowed({ level: p.level, isLinux: false })).toBe(outcome === 'active')
})

test.each<StartOutcome>(['unsupported_build', 'hooking_failed', 'integrity_failed'])('a failed last start outranks an unconfirmed launch option: %s', (outcome) => {
  const report = started(outcome, { launch_option_confirmed: false })
  const linux = seen('/g', STATES.full, { isLinux: true, report })
  expect(linux).toEqual(seen('/g', STATES.full, { report }))
  expect([linux.status.tone, playGate(linux.prot)]).toEqual(['danger', 'confirm'])
})

test('a checklist counts only when it is from the newest start', () => {
  const old = started('active', { ...checked(3), log_modified_secs: 50 })
  expect(currentChecklist(old)).toBeNull()
  expect(seen('/g', STATES.full, { report: old }).status.tone).toBe('ok')
  const same = started('degraded', { ...checked(3), log_modified_secs: 100 })
  expect(seen('/g', STATES.full, { report: same }).status.detail).toEqual(m('state.detailNotActive', { count: 3 }))
  expect(currentChecklist(started('hooking_failed', { log_modified_secs: 200 }))).toBeNull()
})

test('statusOf: before the first probe the answer is checking, never a verdict', () => {
  const r = statusOf(protectionOf(null, STATES.noFolder, N), { probed: false })
  expect(r).toEqual({ tone: 'checking', word: { key: 'status.checking' }, detail: null })
})

test('statusOf: only a full, gap-free install is ever "Protected"; every key exists', () => {
  const all = []
  for (const [name, dir] of <[StateName, string | null][]>[
    ['noFolder', null],
    ['notGameDir', '/x'],
    ['notInstalled', '/g'],
    ['wrongFolder', '/x'],
    ['foreign', '/g'],
    ['proxyOnly', '/g'],
    ['patchOnly', '/g'],
    ['unsupported', '/g'],
    ['unreadable', '/g'],
    ['full', '/g'],
  ]) {
    for (const o of <Facts[]>[{}, { isLinux: true, report: null }, { otherCopy: true }, { isLinux: true, otherCopy: true, report: null }, { report: checked(1) }]) {
      const r = seen(dir, STATES[name], o).status
      all.push(r)
      if (r.word.key === 'status.protected') expect(name).toBe('full')
    }
  }
  for (const r of all) for (const x of [r.word, r.detail]) if (x) expect(EN[x.key]).toBeDefined()
  for (const r of all) if (r.tone === 'ok') expect(r.detail).toEqual(m('state.detailActive'))
})

test.each<[string, InstallState, PatchFiles]>([
  ['noFolder', STATES.noFolder, 'notInstalled'],
  ['notInstalled', STATES.notInstalled, 'notInstalled'],
  ['foreign', STATES.foreign, 'incomplete'],
  ['only a foreign proxy', { ...STATES.notInstalled, foreign_dsound: true }, 'notInstalled'],
  ['proxyOnly', STATES.proxyOnly, 'incomplete'],
  ['patchOnly', STATES.patchOnly, 'incomplete'],
  ['full, not compared', STATES.full, 'installed'],
  ['full, both match', { ...STATES.full, patch_matches_payload: true, dsound_matches_payload: true }, 'upToDate'],
  ['full, one unknown', { ...STATES.full, patch_matches_payload: true, dsound_matches_payload: null }, 'installed'],
  ['full, patch differs', { ...STATES.full, patch_matches_payload: false, dsound_matches_payload: true }, 'outOfDate'],
  ['full, proxy differs', { ...STATES.full, patch_matches_payload: null, dsound_matches_payload: false }, 'outOfDate'],
])('patchFilesOf: %s is %s', (_, s, want) => {
  expect(patchFilesOf(s)).toBe(want)
  expect(PATCH_FILES[want]).toBeDefined()
  expect(EN[PATCH_FILES[want].key]).toBeDefined()
})

test('patchFilesOf: only matching files are ever "Up to date", and only that badge is green', () => {
  for (const s of Object.values(STATES)) expect(patchFilesOf(s)).not.toBe('upToDate')
  expect(
    Object.entries(PATCH_FILES)
      .filter(([, b]) => b.tone === 'ok')
      .map(([k]) => k),
  ).toEqual(['upToDate'])
})

test('the hints beside a Repair button say Repair, not Reinstall', () => {
  const fill = (k: MessageKey, args: Args = {}) => String(EN[k]).replace(/\{(\w+)\}/g, (_, a: string) => String(args[a] ?? ''))
  for (const s of [STATES.foreign, STATES.proxyOnly, STATES.patchOnly]) {
    const p = protectionOf('/g', s, N)
    expect(primaryActionOf(p, true)).toBe('repair')
    const hint = fill(p.hint!.key, p.hint!.args)
    expect(hint).toContain(en['action.repair'])
    expect(hint).not.toMatch(/reinstall/i)
  }
})

test('a folder that could not be checked says so, asks for another and is never a verdict', () => {
  const unread = m('state.unread', { reason: 'x' })
  const r = seen('/g', { ...STATES.noFolder, unread })
  expect(r.status).toEqual({ tone: 'warn', word: m('status.needsAttention'), detail: unread })
  expect(r.primary).toBe('browse')
  expect(formLockOf('/g', { is_game_dir: false, unread })).toEqual(unread)
})
