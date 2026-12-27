// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect, afterEach } from 'bun:test'
import en from '../i18n/en'
import { t, __setCataloguesForTest, setSystemLocaleSource, setLocale, type MessageKey } from '../i18n'
import type { InstallState } from '../lib/ipc'
import { pseudoCatalogue } from '../testing/pseudo'
import { act } from 'react'
import { fireEvent, within } from '../testing/render'
import { useDom, expectAbsent, expectSame, openTab, asFetch, nth } from '../testing/dom'
import { CFG, INFO, PREFS, STATES, ANSWERED } from '../testing/fixtures'
import type { Args } from '../testing/fakeBackend'
import { latestReply } from '../testing/releases'

const { mountApp, unmount, settle, advance, user } = useDom({ fakeTimers: true })

const UNTRIMMED = {
  ...CFG,
  playername: ' Bob\t',
  networkpassword: '\t pass word  ',
}

const field = (host: HTMLElement, label: string) => within(host).getByLabelText<HTMLInputElement>(label)

test('blurring the name and password fields trims them, and the debounced save sends the trimmed values', async () => {
  const { host, backend: fake } = await mountApp({ cfg: UNTRIMMED })
  await openTab(user, host, 'basic')

  const name = field(host, t('online.playerName'))
  const password = field(host, t('online.password'))
  expect(name.value).toBe(' Bob\t')
  expect(password.value).toBe('\t pass word  ')

  await user.click(name)
  await user.click(password)
  await user.click(document.body)
  expect(name.value).toBe('Bob')
  expect(password.value).toBe('pass word')
  expect(fake.saves).toEqual([])

  await advance(750)
  expect(fake.saves.length).toBe(1)
  expect(nth(fake.saves, 0).dir).toBe('/game')
  expect(nth(fake.saves, 0).cfg).toEqual({ ...UNTRIMMED, playername: 'Bob', networkpassword: 'pass word' })
})

test('closing the window saves a name still waiting for the debounce, trimmed, before it closes', async () => {
  const { host, backend: fake } = await mountApp({ cfg: CFG })
  await openTab(user, host, 'basic')
  const name = field(host, t('online.playerName'))
  await user.clear(name)
  await user.type(name, 'Late ')
  expect(fake.saves).toEqual([])
  await act(() => fake.closeWindow())
  expect(fake.saves.map((s) => s.cfg.playername)).toEqual(['Late'])
})

test('an unmounted app no longer holds the close', async () => {
  const { host, backend: fake } = await mountApp({ cfg: CFG })
  expect(fake.closeListeners()).toBe(1)
  unmount(host)
  await settle()
  expect(fake.closeListeners()).toBe(0)
})

test('a save that never answers holds the window open for a few seconds at most', async () => {
  const { host, backend: fake } = await mountApp({ cfg: CFG, overrides: { save_config: () => new Promise(() => {}) } })
  await openTab(user, host, 'basic')
  await user.type(field(host, t('online.playerName')), 'x')
  let closed = false
  act(() => {
    void fake.closeWindow().then(() => {
      closed = true
    })
  })
  await advance(3400)
  expect(closed).toBe(false)
  await advance(200)
  expect(closed).toBe(true)
})

test('the window title is set from the catalogue', async () => {
  const { backend: fake } = await mountApp({})
  expect(fake.titles.at(-1)).toBe(en['app.title'])
})

test('a blur on a value that is already trimmed schedules no save', async () => {
  const { host, backend: fake } = await mountApp({ cfg: { ...UNTRIMMED, playername: 'a b', networkpassword: 'c d' } })
  await openTab(user, host, 'basic')
  await user.click(field(host, t('online.playerName')))
  await user.click(field(host, t('online.password')))
  await user.click(document.body)
  await advance(750)
  expect(fake.saves).toEqual([])
})

test('typing keeps the outer space in the field but the debounced save sends it trimmed', async () => {
  const { host, backend: fake } = await mountApp({ cfg: CFG })
  await openTab(user, host, 'basic')
  const password = field(host, t('online.password'))
  await user.clear(password)
  await user.type(password, 'pass ')
  expect(password.value).toBe('pass ')
  await advance(750)
  expect(password.value).toBe('pass ')
  expect(fake.saves.length).toBe(1)
  expect(nth(fake.saves, 0).cfg.networkpassword).toBe('pass')
  expect(nth(fake.saves, 0).cfg.playername).toBe('Bob')
})

test('installing into a folder without a conf sends trimmed values without any blur', async () => {
  const { host, backend: fake } = await mountApp({ state: STATES.notInstalled, cfg: UNTRIMMED, overrides: { install: () => ({ exports_verified: 2 }) } })
  await openTab(user, host, 'advanced')
  await user.click(within(within(host).getByRole('tabpanel')).getByRole('button', { name: t('action.install') }))
  expect(fake.saves.length).toBe(1)
  expect(nth(fake.saves, 0).cfg).toEqual({ ...UNTRIMMED, playername: 'Bob', networkpassword: 'pass word' })
})

const showButton = (host: HTMLElement) => within(host).getByRole('button', { name: t('action.show') })

test('moving focus from the password to its own Show button does not trim the field', async () => {
  const { host, backend: fake } = await mountApp({ cfg: CFG })
  await openTab(user, host, 'basic')
  const password = field(host, t('online.password'))
  await user.clear(password)
  await user.type(password, 'correct horse ')
  const show = showButton(host)
  await user.tab()
  expectSame(document.activeElement, show)
  expect(password.value).toBe('correct horse ')
  await user.tab({ shift: true })
  expectSame(document.activeElement, password)
  expect(password.value).toBe('correct horse ')
  await user.clear(password)
  await user.type(password, 'correct horse battery')
  await advance(750)
  expect(fake.saves.at(-1)?.cfg.networkpassword).toBe('correct horse battery')
})

test('focus leaving the password control from one of its buttons does trim the field', async () => {
  const { host } = await mountApp({ cfg: UNTRIMMED })
  await openTab(user, host, 'basic')
  const password = field(host, t('online.password'))
  const show = showButton(host)
  await user.click(password)
  await user.tab()
  expectSame(document.activeElement, show)
  expect(password.value).toBe('\t pass word  ')
  await user.click(field(host, t('online.playerName')))
  expect(password.value).toBe('pass word')
})

test('the window losing focus does not trim the name or the password', async () => {
  const { host } = await mountApp({ cfg: UNTRIMMED })
  await openTab(user, host, 'basic')
  const doc = host.ownerDocument
  const name = field(host, t('online.playerName'))
  const password = field(host, t('online.password'))
  doc.hasFocus = () => false
  try {
    await act(async () => {
      fireEvent.focusOut(name, { relatedTarget: null })
    })
    await act(async () => {
      fireEvent.focusOut(password, { relatedTarget: null })
    })
  } finally {
    delete (doc as Partial<Document>).hasFocus
  }
  expect(name.value).toBe(' Bob\t')
  expect(password.value).toBe('\t pass word  ')
})

const openOnline = (host: HTMLElement) => openTab(user, host, 'basic')
const openDedicated = (host: HTMLElement) => openTab(user, host, 'advanced')

async function tipText(host: HTMLElement, label: string) {
  const button = within(host).getByRole('button', { name: t('info.more', { topic: label }) })
  await user.hover(button)
  return host.ownerDocument.getElementById(button.getAttribute('aria-describedby') ?? '')?.textContent
}

test('advanced_section_shows_dedicated_toggle_on_by_default', async () => {
  const { host } = await mountApp({ cfg: CFG })
  await openDedicated(host)
  const box = field(host, t('online.allowDedicated'))
  expect(box.type).toBe('checkbox')
  expect(box.checked).toBe(true)
  expect(box.hasAttribute('aria-describedby')).toBe(false)
  expect(await tipText(host, t('online.allowDedicated'))).toBe(t('online.allowDedicatedInfo'))
})

test('toggle_writes_conf', async () => {
  const { host, backend: fake } = await mountApp({ cfg: CFG })
  await openDedicated(host)
  await user.click(field(host, t('online.allowDedicated')))
  await advance(750)
  expect(fake.saves.length).toBe(1)
  expect(nth(fake.saves, 0).cfg).toEqual({ ...CFG, allowdedicatedservers: false })
})

test('a file with the exemption off shows it off and keeps it off', async () => {
  const { host, backend: fake } = await mountApp({ cfg: { ...CFG, allowdedicatedservers: false } })
  await openDedicated(host)
  const box = field(host, t('online.allowDedicated'))
  expect(box.checked).toBe(false)
  await user.click(box)
  await advance(750)
  expect(nth(fake.saves, 0).cfg.allowdedicatedservers).toBe(true)
})

test('the voice switch is off by default, explains itself and saves allowincomingvoice', async () => {
  const { host, backend: fake } = await mountApp({ cfg: CFG })
  await openDedicated(host)
  const box = field(host, t('online.incomingVoice'))
  expect(box.checked).toBe(false)
  expect(await tipText(host, t('online.incomingVoice'))).toBe(t('online.incomingVoiceInfo'))
  await user.click(box)
  await advance(750)
  expect(fake.saves.length).toBe(1)
  expect(nth(fake.saves, 0).cfg).toEqual({ ...CFG, allowincomingvoice: true })
})

test('the privacy mode box explains itself in its tip and saves privacymode', async () => {
  const { host, backend: fake } = await mountApp({ cfg: CFG })
  await openOnline(host)
  const box = field(host, t('online.privacyMode'))
  expect(box.type).toBe('checkbox')
  expect(box.checked).toBe(false)
  const tip = await tipText(host, t('online.privacyMode'))
  expect(tip).toBe(t('online.privacyModeInfo'))
  expect(tip).toContain(t('online.friendsOnly'))
  await user.click(box)
  await advance(750)
  expect(fake.saves.length).toBe(1)
  expect(nth(fake.saves, 0).cfg).toEqual({ ...CFG, privacymode: true })
})

test('privacy mode shows what the file says and forces the Friends only box on', async () => {
  const { host } = await mountApp({ cfg: { ...UNTRIMMED, isfriendsonly: false, privacymode: true } })
  await openOnline(host)
  expect(field(host, t('online.privacyMode')).checked).toBe(true)
  const friends = field(host, t('online.friendsOnly'))
  expect(friends.checked).toBe(true)
  expect(friends.disabled).toBe(true)
  const note = host.ownerDocument.getElementById(friends.getAttribute('aria-describedby') ?? '')
  expect(note?.textContent).toBe(t('online.friendsOnlyForced'))
})

test("with privacy mode off the Friends only box is the file's value and can be changed", async () => {
  const { host, backend: fake } = await mountApp({ cfg: { ...CFG, isfriendsonly: false } })
  await openOnline(host)
  const friends = field(host, t('online.friendsOnly'))
  expect(friends.checked).toBe(false)
  expect(friends.disabled).toBe(false)
  await user.click(friends)
  await advance(750)
  expect(fake.saves.length).toBe(1)
  expect(nth(fake.saves, 0).cfg.isfriendsonly).toBe(true)
})

test('the Advanced tab lists mod library answers and Forget clears that one, then re-reads', async () => {
  const A = 'ab'.repeat(32)
  const B = 'cd'.repeat(32)
  let answers = [
    { sha256: A, answer: 'allow', name: 'T7Overcharged.dll' },
    { sha256: B, answer: 'deny', name: 'other.dll' },
  ]
  const { host, backend: fake } = await mountApp({
    cfg: UNTRIMMED,
    overrides: {
      list_mod_answers: () => ({ entries: answers, modified_secs: null }),
      clear_mod_answer: ({ sha256 }) => {
        answers = answers.filter((a) => a.sha256 !== sha256)
        return true
      },
    },
  })
  await openTab(user, host, 'advanced')
  const names = () => [...host.querySelectorAll('.mod-file')].map((n) => n.textContent)
  expect(names()).toEqual(['T7Overcharged.dll', 'other.dll'])
  const before = fake.callsOf('list_mod_answers').length
  await user.click(within(host).getByRole('button', { name: t('mods.forgetNamed', { name: 'T7Overcharged.dll' }) }))
  await settle()
  expect(fake.callsOf('clear_mod_answer')).toEqual([{ dir: '/game', sha256: A }])
  expect(fake.callsOf('list_mod_answers').length).toBe(before + 1)
  expect(names()).toEqual(['other.dll'])
})

test("Check now compares the latest release with this tool's own version and asks the configured repo", async () => {
  const urls: string[] = []
  const realFetch = globalThis.fetch
  globalThis.fetch = asFetch(async (url) => {
    urls.push(String(url))
    return latestReply('v1.0.0')
  })
  try {
    const { host } = await mountApp({ cfg: UNTRIMMED, info: { ...INFO, update_repo: 'acme/proj' } })
    await openTab(user, host, 'advanced')
    await user.click(within(host).getByRole('button', { name: t('action.checkNow') }))
    await settle()
    expect(urls).toEqual(['https://api.github.com/repos/acme/proj/releases/latest'])
    expect(host.textContent).toContain(t('update.available', { tag: 'v1.0.0' }))
  } finally {
    globalThis.fetch = realFetch
  }
})

test('the Advanced tab shows the licence and the source address from app_info', async () => {
  const { host } = await mountApp({ cfg: UNTRIMMED })
  const about = host.querySelector<HTMLElement>('section.about')!
  expect(about).not.toBeNull()
  expect(about.textContent).toContain('AGPL-3.0-or-later')
  expect(about.querySelector<HTMLElement>('.about-url')!.textContent).toBe(INFO.source_url)
})

test('App shows the version and the default player name that app_info sends', async () => {
  const { host } = await mountApp({
    state: STATES.full,
    info: { ...INFO, version: '9.9.9' },
    overrides: {
      load_config: () => {
        throw 'unreadable'
      },
    },
  })
  await openOnline(host)
  expect(host.textContent).toContain(t('app.version', { version: '9.9.9' }))
  expect(within(host).getByLabelText<HTMLInputElement>(t('online.playerName')).value).toBe(INFO.default_playername)
})

test('App names the missing file with the name app_info sends', async () => {
  const { host } = await mountApp({ state: STATES.proxyOnly, info: { ...INFO, patch_dll: 'custom.dll' } })
  expect(host.querySelector<HTMLElement>('.basic-status [role="status"]')!.textContent).toContain(t('protection.halfInstalled', { file: 'custom.dll' }))
})

test('Generate fills the password and saves it at once', async () => {
  const { host, backend: fake } = await mountApp({ cfg: { ...CFG, networkpassword: '' } })
  await openOnline(host)
  await user.click(within(host).getByRole('button', { name: t('action.generate') }))
  const value = within(host).getByLabelText<HTMLInputElement>(t('online.password')).value
  expect(value).toHaveLength(32)
  await settle()
  expect(fake.saves.at(-1)?.cfg.networkpassword).toBe(value)
})

const CARD: [InstallState, string | null, string, MessageKey, string, string, string | null][] = [
  [STATES.noFolder, null, 'neutral', 'footer.notInstalled', t('state.noFolder'), t('protection.actionBrowse'), t('action.chooseFolder')],
  [STATES.notGameDir, '/x', 'warn', 'footer.notGameDir', t('state.notGameDir'), t('protection.actionBrowse'), t('action.chooseFolder')],
  [STATES.notInstalled, '/game', 'neutral', 'footer.notInstalled', t('state.notInstalled'), t('protection.actionInstall'), t('action.install')],
  [STATES.wrongFolder, '/x', 'danger', 'footer.notProtected', t('protection.wrongFolder'), t('protection.actionBrowse'), t('action.chooseFolder')],
  [STATES.foreign, '/game', 'warn', 'footer.needsAttention', t('protection.foreignBlocked'), t('protection.actionMoveAside'), t('action.repair')],
  [STATES.proxyOnly, '/game', 'warn', 'footer.needsAttention', t('protection.halfInstalled', { file: 'blackops3patch.dll' }), t('protection.actionRepair'), t('action.repair')],
  [STATES.patchOnly, '/game', 'warn', 'footer.needsAttention', t('protection.halfInstalled', { file: 'dsound.dll' }), t('protection.actionRepair'), t('action.repair')],
  [STATES.unsupported, '/game', 'danger', 'footer.notProtected', t('build.unsupportedBadge'), '', null],
  [STATES.full, '/game', 'ok', 'footer.protected', t('basic.installedInSupported', { folder: '/game' }), '', t('action.play')],
  [{ ...STATES.full, patch_matches_payload: false }, '/game', 'warn', 'footer.needsAttention', t('state.detailStale'), '', t('action.repair')],
]
for (const [s, located, tone, word, text, hint, button] of CARD) {
  test(`status panel for ${text}`, async () => {
    const { host } = await mountApp({ state: s, located })
    const card = host.querySelector<HTMLElement>('.basic-status')!
    expect(card.dataset.tone).toBe(tone)
    const live = card.querySelector<HTMLElement>('[role="status"]')!
    expect(live.querySelector<HTMLElement>('.basic-status-title')!.textContent).toBe(t(word))
    expect(live.textContent).toContain([text, hint].filter(Boolean).join(' '))
    expect(live.querySelector<HTMLElement>('.basic-status-detail')!.textContent.trim()).toBe([text, hint].filter(Boolean).join(' '))
    const buttons = [...card.querySelectorAll('.basic-status-main button:not(.infotip-btn)')].map((b) => b.textContent)
    expect(buttons).toEqual(button ? [button] : [])
    expect(host.querySelector<HTMLElement>('.foot-status')!.textContent).toBe(t(word))
  })
}

test('before the first probe resolves, the panel says it is checking and offers no button', async () => {
  const { host } = await mountApp({ overrides: { install_state: () => new Promise(() => {}) } })
  const card = host.querySelector<HTMLElement>('.basic-status')!
  expect(card.dataset.tone).toBe('checking')
  expect(card.textContent).toContain(t('status.checking'))
  expectAbsent(card.querySelector<HTMLElement>('button')!)
  expectAbsent(card.querySelector<HTMLElement>('.basic-status-detail')!)
})

test('a fully protected folder says so, where it is installed, and offers a Play button that launches the game', async () => {
  const { host, backend: fake } = await mountApp({ state: STATES.full })
  const card = host.querySelector<HTMLElement>('.basic-status')!
  expect(card.textContent).toContain(t('footer.protected'))
  expect(card.textContent).toContain(t('basic.installedInSupported', { folder: '/game' }))
  await user.click(within(card).getByRole('button', { name: 'Play' }))
  expect(fake.callsOf('launch_game')).toHaveLength(1)
})

test('a Linux full install is not green while the platform is unknown', async () => {
  const linux = { ...INFO, os: 'linux' }
  for (const linux_launch_option of [
    () => new Promise(() => {}),
    () => {
      throw 'IO_OTHER'
    },
  ]) {
    const { host } = await mountApp({ state: STATES.full, info: linux, overrides: { linux_launch_option } })
    await settle()
    const card = host.querySelector<HTMLElement>('.basic-status')!
    expect(card.dataset.tone).not.toBe('ok')
    expect(host.textContent).not.toContain(t('footer.protected'))
  }
})

test('a full install that Steam does not start is a warning, never Protected', async () => {
  const { host } = await mountApp({ state: STATES.full, candidates: ['/a/BO3', '/b/BO3'] })
  expect(host.querySelector<HTMLElement>('.basic-status')!.dataset.tone).toBe('ok')
  await openTab(user, host, 'advanced')
  await user.click(within(host).getByRole('radio', { name: '/b/BO3' }))
  await settle()
  const card = host.querySelector<HTMLElement>('.basic-status')!
  expect(card.dataset.tone).toBe('warn')
  expect(card.textContent).toContain(t('footer.needsAttention'))
  expect(card.textContent).toContain(t('state.detailOtherCopy', { steam: '/a/BO3' }))
  expect(card.textContent).toContain(t('protection.otherCopyTip'))
  expect(host.textContent).not.toContain(t('footer.protected'))
  await openTab(user, host, 'basic')
  expect(within(card).getByRole('button', { name: t('action.play') })).toBeTruthy()
})

test('a confirmed last session with protections not active is a warning with the count', async () => {
  const lastSession = {
    session: { kind: 'checked' as const, at: null, counted: 20, off: 0, not_active_count: 2, not_active: [], online_refused: false, rows_missing: false },
    log_modified_secs: null,
    installed_secs: null,
    launch_option_confirmed: true,
  }
  const { host } = await mountApp({ state: STATES.full, lastSession })
  const card = host.querySelector<HTMLElement>('.basic-status')!
  expect(card.dataset.tone).toBe('warn')
  expect(card.textContent).toContain(t('footer.needsAttention'))
  expect(card.textContent).toContain(t('state.detailNotActive', { count: 2 }))
  expect(host.textContent).not.toContain(t('footer.protected'))
  const ok = { ...lastSession, session: { ...lastSession.session, not_active_count: 0 } }
  const { host: green } = await mountApp({ state: STATES.full, lastSession: ok })
  expect(green.querySelector<HTMLElement>('.basic-status')!.dataset.tone).toBe('ok')
})

test('an elevated copy offers no Play, and says to play from the normal window', async () => {
  const { host, backend: fake } = await mountApp({ state: STATES.full, info: { ...INFO, elevated: true } })
  const card = host.querySelector<HTMLElement>('.basic-status')!
  expect(card.textContent).toContain(t('play.elevated'))
  expectAbsent(within(card).queryByRole('button', { name: t('action.play') }))
  expectAbsent(within(host).queryByRole('button', { name: t('action.play') }))
  expect(fake.callsOf('launch_game')).toEqual([])
})

test('the status panel Install button installs', async () => {
  const { host, backend: fake } = await mountApp({ state: STATES.notInstalled, overrides: { install: () => ({ exports_verified: 7 }) } })
  await user.click(within(host.querySelector<HTMLElement>('.basic-status')!).getByRole('button', { name: t('action.install') }))
  expect(fake.callsOf('install')).toEqual([{ dir: '/game' }])
})

test('the status panel Repair button installs', async () => {
  const { host, backend: fake } = await mountApp({ state: STATES.proxyOnly, overrides: { install: () => ({ exports_verified: 7 }) } })
  await user.click(within(host.querySelector<HTMLElement>('.basic-status')!).getByRole('button', { name: t('action.repair') }))
  expect(fake.callsOf('install')).toEqual([{ dir: '/game' }])
})

test('the status panel Choose folder button opens the folder picker', async () => {
  const { host, backend: fake } = await mountApp({ located: null, picked: '/picked' })
  await user.click(within(host.querySelector<HTMLElement>('.basic-status')!).getByRole('button', { name: t('action.chooseFolder') }))
  expect(fake.callsOf('install_state')).toContainEqual({ dir: '/picked' })
})

const selectedTabId = (host: HTMLElement) =>
  within(host)
    .getAllByRole('tab')
    .find((e) => e.getAttribute('aria-selected') === 'true')?.id

test('a set-up folder opens on the Basic tab', async () => {
  const { host } = await mountApp({ state: STATES.full })
  expect(selectedTabId(host)).toMatch(/-tab-basic$/)
})

test('an unfinished folder still lets the user edit the player name on Basic', async () => {
  const { host } = await mountApp({ state: STATES.notInstalled })
  expect(selectedTabId(host)).toMatch(/-tab-basic$/)
  await openOnline(host)
  expect(field(host, t('online.playerName')).disabled).toBe(false)
})

test('no folder found opens on Basic and says where to choose one', async () => {
  const { host } = await mountApp({ located: null })
  expect(selectedTabId(host)).toMatch(/-tab-basic$/)
  expect(host.textContent).toContain(t('log.gameFolderNotFound'))
})

test('an edit still waiting when Uninstall runs is dropped, so it cannot write the conf back', async () => {
  const { host, backend: fake } = await mountApp({ state: STATES.full, overrides: { uninstall: () => ({}) } })
  fake.confirmAnswers(true)
  await openTab(user, host, 'basic')
  await user.clear(field(host, t('online.password')))
  await user.type(field(host, t('online.password')), 'secret')
  await openTab(user, host, 'advanced')
  await user.click(within(host).getByRole('button', { name: t('install.uninstall') }))
  expect(fake.callsOf('uninstall')).toEqual([{ dir: '/game' }])
  await advance(750)
  expect(fake.callsOf('save_config')).toEqual([])
})

test('Uninstall waits for a save already on its way', async () => {
  let finish: (v: null) => void = () => {}
  const { host, backend: fake } = await mountApp({
    state: STATES.full,
    confirms: [true],
    overrides: {
      save_config: () =>
        new Promise((resolve) => {
          finish = resolve
        }),
      uninstall: () => ({}),
    },
  })
  await openTab(user, host, 'advanced')
  await user.click(field(host, t('settings.debugLog')))
  expect(fake.callsOf('save_config')).toHaveLength(1)
  await user.click(within(host).getByRole('button', { name: t('install.uninstall') }))
  expect(fake.lastConfirmText()).toBe(t('uninstall.confirmBody', { folder: '/game' }))
  expect(fake.callsOf('uninstall')).toEqual([])
  finish(null)
  await settle()
  expect(fake.callsOf('uninstall')).toEqual([{ dir: '/game' }])
})

test('an edit waiting when the uninstall confirm is declined is still saved', async () => {
  const { host, backend: fake } = await mountApp({ state: STATES.full, overrides: { uninstall: () => ({}) } })
  fake.confirmAnswers(false)
  await openTab(user, host, 'basic')
  await user.clear(field(host, t('online.password')))
  await user.type(field(host, t('online.password')), 'secret')
  await openTab(user, host, 'advanced')
  await user.click(within(host).getByRole('button', { name: t('install.uninstall') }))
  await advance(750)
  expect(fake.callsOf('save_config')).toHaveLength(1)
})

test('loading a conf writes no preferences', async () => {
  const { backend: fake } = await mountApp({ cfg: CFG })
  expect(fake.prefSaves).toEqual([])
})

test('the preference rows bind to the preferences file, not the conf', async () => {
  const { host, backend: fake } = await mountApp({ prefs: { ...PREFS, checkupdatesonlaunch: true } })
  await openTab(user, host, 'advanced')
  const check = field(host, t('settings.checkOnLaunch'))
  expect(check.checked).toBe(true)
  await user.click(check)
  await advance(750)
  expect(fake.prefSaves.at(-1)).toEqual(ANSWERED)
  expect(fake.saves).toEqual([])
})

test('without a game folder the debug-log row is disabled and the preference rows are not', async () => {
  const { host } = await mountApp({ state: STATES.notGameDir, located: '/x' })
  await openTab(user, host, 'advanced')
  expect(field(host, t('settings.debugLog')).disabled).toBe(true)
  expect(field(host, t('settings.checkOnLaunch')).disabled).toBe(false)
})

test('a newer release is remembered in the preferences file, not the conf', async () => {
  const realFetch = globalThis.fetch
  globalThis.fetch = asFetch(async () => latestReply('v1.0.0'))
  try {
    const { host, backend: fake } = await mountApp({ info: { ...INFO, update_repo: 'acme/proj' } })
    await openTab(user, host, 'advanced')
    await user.click(within(host).getByRole('button', { name: t('action.checkNow') }))
    await advance(750)
    expect(fake.prefSaves).toEqual([{ ...PREFS, lastseentag: 'v1.0.0' }])
    expect(fake.saves).toEqual([])
  } finally {
    globalThis.fetch = realFetch
  }
})

const confFor = ({ dir }: Args) => ({ ...CFG, playername: dir === '/b' ? 'Bea' : 'Bob' })

test('browsing to another folder loads its conf, and the next save goes there with its values', async () => {
  const { host, backend: fake } = await mountApp({ picked: '/b', overrides: { load_config: confFor } })
  await openTab(user, host, 'advanced')
  await user.click(within(host).getByRole('button', { name: t('action.browse') }))
  await settle()
  expect(fake.callsOf('load_config')).toEqual([{ dir: '/game' }, { dir: '/b' }])
  await openDedicated(host)
  await user.click(field(host, t('online.allowDedicated')))
  await advance(750)
  expect(fake.saves).toEqual([{ dir: '/b', cfg: { ...CFG, playername: 'Bea', allowdedicatedservers: false } }])
})

test('picking the same folder again re-reads its conf', async () => {
  let name = 'Bob'
  const { host, backend: fake } = await mountApp({ picked: '/game', overrides: { load_config: () => ({ ...CFG, playername: name }) } })
  name = 'Edited elsewhere'
  await openTab(user, host, 'advanced')
  await user.click(within(host).getByRole('button', { name: t('action.browse') }))
  await settle()
  expect(fake.callsOf('load_config')).toEqual([{ dir: '/game' }, { dir: '/game' }])
  await openOnline(host)
  expect(field(host, t('online.playerName')).value).toBe('Edited elsewhere')
})

afterEach(() => {
  __setCataloguesForTest(null)
  setSystemLocaleSource(null)
  setLocale(null)
})

const XX = () => ({ en, xx: { ...pseudoCatalogue(en), 'locale.name.xx': 'Xx' } })

test('choosing a language saves it and re-renders without a reload', async () => {
  __setCataloguesForTest(XX())
  const { host, backend: fake } = await mountApp({})
  await openTab(user, host, 'advanced')
  await user.selectOptions(within(host).getByLabelText<HTMLSelectElement>(en['settings.language']), 'xx')
  await settle()
  expect(within(host).getByRole('tab', { name: `⟦${en['tab.basic']}⟧` })).toBeTruthy()
  expect(fake.prefSaves.at(-1)?.locale).toBe('xx')
  expect(document.documentElement.lang).toBe('xx')
  for (const tab of within(host).getAllByRole('tab')) expect(tab.textContent).toMatch(/^⟦.*⟧$/)
  expect(within(host).queryByText(`⟦${en['status.title']}⟧`)).toBeTruthy()
})

test('a saved locale applies before the first paint', async () => {
  __setCataloguesForTest(XX())
  let release = () => {}
  const { host } = await mountApp({
    prefs: { ...PREFS, locale: 'xx' },
    overrides: {
      load_prefs: () =>
        new Promise((r) => {
          release = () => r({ ...PREFS, locale: 'xx' })
        }),
    },
  })
  expectAbsent(within(host).queryByRole('tab', { name: en['tab.basic'] }))
  release()
  await settle()
  expect(within(host).getByRole('tab', { name: `⟦${en['tab.basic']}⟧` })).toBeTruthy()
})

test('a preferences load failure still renders, in the system language', async () => {
  const { host } = await mountApp({
    overrides: {
      load_prefs: () => {
        throw 'PREFS_DIR_UNAVAILABLE'
      },
    },
  })
  expect(within(host).getByRole('tab', { name: en['tab.basic'] })).toBeTruthy()
})

test('the preferences failure line re-words with the language, reason included', async () => {
  __setCataloguesForTest(XX())
  const { host } = await mountApp({
    overrides: {
      load_prefs: () => {
        throw 'PREFS_DIR_UNAVAILABLE'
      },
    },
  })
  const line = () => t('prefs.loadFailed', { reason: t('error.PREFS_DIR_UNAVAILABLE') })
  expect(host.textContent).toContain(line())
  await openTab(user, host, 'advanced')
  await user.selectOptions(within(host).getByLabelText<HTMLSelectElement>(en['settings.language']), 'xx')
  await settle()
  expect(line()).toMatch(/^⟦/)
  expect(host.textContent).toContain(line())
})

const footer = (host: HTMLElement) => host.querySelector<HTMLElement>('footer.footbar')!
const logToggle = (host: HTMLElement) => footer(host).querySelector<HTMLElement>('.log > [aria-expanded]')!

test('the footer shows the status word, the log toggle and BlackOps3Patch v0.0.1', async () => {
  const { host } = await mountApp({ state: STATES.full })
  const bar = footer(host)
  expect(bar).not.toBe(null)
  expect(bar.querySelector<HTMLElement>('.foot-status')!.textContent).toBe(en['footer.protected'])
  expect(bar.querySelector<HTMLElement>('.foot-status')!.dataset.tone).toBe('ok')
  expect(logToggle(host).tagName).toBe('BUTTON')
  expect(bar.querySelector<HTMLElement>('.foot-version')!.textContent).toBe('BlackOps3Patch v0.0.1')
})

test('the footer word follows the folder: grey Not installed yet, red Not protected', async () => {
  const { host } = await mountApp({ state: STATES.notInstalled })
  const word = footer(host).querySelector<HTMLElement>('.foot-status')!
  expect(word.textContent).toBe(en['footer.notInstalled'])
  expect(word.dataset.tone).toBe('neutral')
  const { host: wrong } = await mountApp({ state: STATES.wrongFolder, located: '/x' })
  expect(footer(wrong).querySelector<HTMLElement>('.foot-status')!.dataset.tone).toBe('danger')
  expect(footer(wrong).querySelector<HTMLElement>('.foot-status')!.textContent).toBe(en['footer.notProtected'])
})

test('a folder that is not the game shows an orange "Not a game folder" in the footer, with Choose folder', async () => {
  const { host, backend: fake } = await mountApp({ state: STATES.notGameDir, located: '/x', picked: '/game', overrides: { steam_starts: () => true } })
  const word = footer(host).querySelector<HTMLElement>('.foot-status')!
  expect(word.textContent).toBe(en['footer.notGameDir'])
  expect(word.dataset.tone).toBe('warn')
  expect(word.querySelector('svg.foot-icon')).not.toBeNull()
  expectAbsent(word.querySelector('.foot-dot'))
  fake.on('install_state', () => STATES.full)
  await user.click(within(footer(host)).getByRole('button', { name: en['action.chooseFolder'] }))
  await settle()
  expect(fake.callsOf('install_state').at(-1)).toEqual({ dir: '/game' })
  expect(footer(host).querySelector<HTMLElement>('.foot-status')!.textContent).toBe(en['footer.protected'])
  expectAbsent(within(footer(host)).queryByRole('button', { name: en['action.chooseFolder'] }))
})

test('no folder yet stays a grey "Not installed yet" with no footer action', async () => {
  const { host } = await mountApp({ state: STATES.noFolder, located: null })
  const word = footer(host).querySelector<HTMLElement>('.foot-status')!
  expect(word.textContent).toBe(en['footer.notInstalled'])
  expect(word.dataset.tone).toBe('neutral')
  expectAbsent(within(footer(host)).queryByRole('button', { name: en['action.chooseFolder'] }))
})

test('picking a folder that is not the game is announced in the polite live region, outside any tab', async () => {
  const { host, backend: fake } = await mountApp({ state: STATES.full, picked: '/x' })
  await openTab(user, host, 'advanced')
  fake.on('install_state', () => STATES.notGameDir)
  await user.click(within(host).getByRole('button', { name: en['action.browse'] }))
  await settle()
  const live = [...host.ownerDocument.querySelectorAll<HTMLElement>('[aria-live="polite"]')].filter((n) => !n.closest('[role="tabpanel"]'))
  expect(live.map((n) => n.textContent)).toContain(en['state.notGameDir'])
  expect(footer(host).querySelector<HTMLElement>('.foot-status')!.textContent).toBe(en['footer.notGameDir'])
})

test('the footer says it is checking until the first probe answers, and shows no version before app_info', async () => {
  const { host } = await mountApp({ overrides: { install_state: () => new Promise(() => {}), app_info: () => new Promise(() => {}) } })
  expect(footer(host).querySelector<HTMLElement>('.foot-status')!.textContent).toBe(en['footer.checking'])
  expectAbsent(footer(host).querySelector<HTMLElement>('.foot-version')!)
})

test('a Linux install no session has confirmed reads Installed, in grey and with no instruction', async () => {
  const { host } = await mountApp({ state: STATES.full, info: { ...INFO, os: 'linux' }, overrides: { linux_launch_option: () => 'X %command%' } })
  await settle()
  const word = footer(host).querySelector<HTMLElement>('.foot-status')!
  expect(word.textContent).toBe(en['footer.installed'])
  expect(word.dataset.tone).toBe('neutral')
  const card = host.querySelector<HTMLElement>('.basic-status')!
  expect(card.dataset.tone).toBe('neutral')
  expect(card.querySelector<HTMLElement>('.basic-status-title')!.textContent).toBe(en['footer.installed'])
  expect(card.querySelector<HTMLElement>('.basic-status-detail')!.textContent.trim()).toBe(t('basic.installedInSupported', { folder: '/game' }))
})

const headerInstall = (host: HTMLElement) => within(host.querySelector<HTMLElement>('.basic-status')!).getByRole('button', { name: t('action.install') })
const alerts = (host: HTMLElement) => within(host).queryAllByRole('alert')

test('a failed install opens one error notification and counts one unread error; Details opens the log and clears the count', async () => {
  const { host } = await mountApp({
    state: STATES.notInstalled,
    overrides: {
      install: () => {
        throw 'ACCESS_DENIED'
      },
    },
  })
  await user.click(headerInstall(host))
  await settle()
  const toasts = alerts(host)
  expect(toasts.length).toBe(1)
  expect(nth(toasts, 0).textContent).toContain(en['error.ACCESS_DENIED'])
  const summary = logToggle(host)
  expect(summary.textContent).toContain('1 new error')
  await user.click(within(nth(toasts, 0)).getByRole('button', { name: en['toast.showLog'] }))
  expect(summary.getAttribute('aria-expanded')).toBe('true')
  expect(summary.textContent).not.toContain('new error')
  expectSame(host.ownerDocument.activeElement, summary)
  await advance(1000)
  expect(alerts(host).length).toBe(0)
})

test('three failed installs in a row are three log lines, one notification with ×3 and one unread error', async () => {
  const { host, backend: fake } = await mountApp({
    state: STATES.notInstalled,
    overrides: {
      install: () => {
        throw 'ACCESS_DENIED'
      },
    },
  })
  for (let i = 0; i < 3; i++) {
    await user.click(headerInstall(host))
    await settle()
  }
  expect(fake.callsOf('install').length).toBe(3)
  const failed = t('install.failed', { reason: en['error.ACCESS_DENIED'] })
  expect([...host.querySelectorAll('.log-text')].filter((el) => el.textContent === failed).length).toBe(3)
  const toasts = alerts(host)
  expect(toasts.length).toBe(1)
  expect(nth(toasts, 0).textContent).toContain('×3')
  expect(logToggle(host).textContent).toContain('1 new error')
})

test('an error that arrives while the log is open is not counted as unread', async () => {
  const { host } = await mountApp({
    state: STATES.notInstalled,
    overrides: {
      install: () => {
        throw 'ACCESS_DENIED'
      },
    },
  })
  await user.click(logToggle(host))
  await user.click(headerInstall(host))
  await settle()
  expect(alerts(host).length).toBe(1)
  expect(logToggle(host).textContent).not.toContain('new error')
})
