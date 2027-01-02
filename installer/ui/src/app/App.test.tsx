// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect, afterEach } from 'bun:test'
import en from '../i18n/en'
import { t, __setCataloguesForTest, setSystemLocaleSource, setLocale, type MessageKey } from '../i18n'
import { setDialogApi, type InstallState } from '../lib/ipc'
import { pseudoCatalogue } from '../testing/pseudo'
import { act } from 'react'
import { fireEvent, within } from '../testing/render'
import { useDom, expectAbsent, expectSame, openTab, panelNamed, panelOf, spyFetch, nth, comeBack, statusCard, field, describedTexts } from '../testing/dom'
import { fails } from '../testing/fakeBackend'
import { CFG, INFO, PREFS, STATES, ANSWERED, checkedReport } from '../testing/fixtures'
import type { Args } from '../testing/fakeBackend'
import { latestReply } from '../testing/releases'

const { mountApp, unmount, settle, advance, user } = useDom({ fakeTimers: true })

const UNTRIMMED = {
  ...CFG,
  playername: ' Bob\t',
  networkpassword: '\t pass word  ',
}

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

test('closing the window waits for a preference still being written', async () => {
  const written = Promise.withResolvers<null>()
  const { host, backend: fake } = await mountApp({
    overrides: {
      save_prefs: () => written.promise,
    },
  })
  await openTab(user, host, 'advanced')
  await user.click(within(host).getByLabelText(en['settings.checkOnLaunch']))
  expect(fake.prefSaves).toHaveLength(1)
  let closed = false
  act(() => {
    void fake.closeWindow().then(() => {
      closed = true
    })
  })
  await settle()
  expect(closed).toBe(false)
  written.resolve(null)
  await settle()
  expect(closed).toBe(true)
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
  const { host, backend: fake } = await mountApp({ state: STATES.notInstalled, cfg: UNTRIMMED, overrides: { install: () => ({}) } })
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

const openOnline = (host: HTMLElement) => openTab(user, host, 'basic')
const openDedicated = (host: HTMLElement) => openTab(user, host, 'advanced')

async function tipText(host: HTMLElement, label: string) {
  const button = within(host).getByRole('button', { name: t('info.more', { topic: label }) })
  await user.hover(button)
  return describedTexts(button).join()
}

test('advanced_section_shows_dedicated_toggle_on_by_default', async () => {
  const { host } = await mountApp({ cfg: CFG })
  await openDedicated(host)
  const box = field(host, t('online.allowDedicated'))
  expect(box.type).toBe('checkbox')
  expect(box.checked).toBe(true)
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

test.each([
  [true, 0],
  [false, 1],
])('a save looks at the folder again only when it may have made the conf: conf_exists %p', async (conf_exists, looks) => {
  const { host, backend: fake } = await mountApp({ state: { ...STATES.full, conf_exists } })
  fake.calls.length = 0
  await user.click(within(host).getByRole('switch', { name: en['online.friendsOnly'] }))
  await settle()
  expect(fake.callsOf('save_config')).toHaveLength(1)
  expect([fake.callsOf('install_state').length, fake.callsOf('last_session').length]).toEqual([looks, looks])
})

test('outside Windows the first save over a conf looks at the folder again, since the file may change hands', async () => {
  const { host, backend: fake } = await mountApp({
    state: STATES.full,
    info: { ...INFO, os: 'linux' },
    overrides: { linux_launch_option: () => 'X %command%' },
  })
  fake.on('install_state', () => ({ ...STATES.full, conf_hidden_from_owner: fake.saves.length > 0 }))
  fake.calls.length = 0
  await user.click(within(host).getByRole('switch', { name: en['online.friendsOnly'] }))
  await settle()
  expect(fake.callsOf('install_state')).toHaveLength(1)
  expect(host.textContent).toContain(en['state.confHidden'])
  await user.click(within(host).getByRole('switch', { name: en['online.friendsOnly'] }))
  await settle()
  expect(fake.callsOf('save_config')).toHaveLength(2)
  expect(fake.callsOf('install_state')).toHaveLength(1)
})

test('a file with the exemption off shows it off, keeps it off on other saves, and can turn it on', async () => {
  const { host, backend: fake } = await mountApp({ cfg: { ...CFG, allowdedicatedservers: false } })
  await openDedicated(host)
  const box = field(host, t('online.allowDedicated'))
  expect(box.checked).toBe(false)
  await user.click(field(host, t('online.incomingVoice')))
  await advance(750)
  expect(fake.saves.map((s) => s.cfg.allowdedicatedservers)).toEqual([false])
  await user.click(box)
  await advance(750)
  expect(fake.saves.at(-1)?.cfg.allowdedicatedservers).toBe(true)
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
      list_mod_answers: () => answers,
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

test('mod answers that could not be read say so, never that there are none, and Try again reads them', async () => {
  const { host, backend: fake } = await mountApp({ state: STATES.full, overrides: { list_mod_answers: fails('ACCESS_DENIED') } })
  await openTab(user, host, 'advanced')
  const panel = within(panelNamed(host, t('mods.title')))
  expect(panel.getByRole('alert').textContent).toContain(t('mods.loadFailed', { reason: en['error.ACCESS_DENIED'] }))
  expect(panel.queryByText(t('mods.empty'))).toBeNull()
  fake.on('list_mod_answers', () => [])
  await user.click(panel.getByRole('button', { name: t('action.retry') }))
  await settle()
  expect(panel.queryByRole('alert')).toBeNull()
  expect(panel.getByText(t('mods.empty'))).toBeTruthy()
})

test("Check now compares the latest release with this tool's own version and asks the configured repo", async () => {
  const urls = spyFetch(async () => latestReply('v1.0.0'))
  const { host } = await mountApp({ cfg: UNTRIMMED, info: { ...INFO, update_repo: 'acme/proj' } })
  await openTab(user, host, 'advanced')
  await user.click(within(host).getByRole('button', { name: t('action.checkNow') }))
  await settle()
  expect(urls).toEqual(['https://api.github.com/repos/acme/proj/releases/latest'])
  expect(host.textContent).toContain(t('update.available', { tag: 'v1.0.0' }))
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
      load_config: fails('unreadable'),
    },
  })
  await openOnline(host)
  expect(host.textContent).toContain(t('app.version', { version: '9.9.9' }))
  expect(field(host, t('online.playerName')).value).toBe(INFO.default_playername)
})

test('App names the missing file with the name app_info sends', async () => {
  const { host } = await mountApp({ state: STATES.proxyOnly, info: { ...INFO, patch_dll: 'custom.dll' } })
  expect(host.querySelector<HTMLElement>('.basic-status [role="status"]')!.textContent).toContain(t('protection.halfInstalled', { file: 'custom.dll' }))
})

test('Generate fills the password and saves it at once', async () => {
  const { host, backend: fake } = await mountApp({ cfg: { ...CFG, networkpassword: '' } })
  await openOnline(host)
  await user.click(within(host).getByRole('button', { name: t('action.generate') }))
  const value = field(host, t('online.password')).value
  expect(value).toHaveLength(32)
  await settle()
  expect(fake.saves.at(-1)?.cfg.networkpassword).toBe(value)
})

const CARD: [InstallState, string | null, string, MessageKey, string, string, string | null][] = [
  [STATES.noFolder, null, 'neutral', 'status.notInstalled', t('state.noFolder'), t('protection.actionBrowse'), t('action.chooseFolder')],
  [STATES.notGameDir, '/x', 'warn', 'status.notGameDir', t('state.notGameDir'), t('protection.actionBrowse'), t('action.chooseFolder')],
  [STATES.notInstalled, '/game', 'neutral', 'status.notInstalled', t('state.notInstalled'), t('protection.actionInstall'), t('action.install')],
  [STATES.wrongFolder, '/x', 'danger', 'status.notProtected', t('protection.wrongFolder'), t('protection.actionBrowse'), t('action.chooseFolder')],
  [STATES.foreign, '/game', 'warn', 'status.needsAttention', t('protection.foreignBlocked'), t('protection.actionMoveAside'), t('action.repair')],
  [STATES.proxyOnly, '/game', 'warn', 'status.needsAttention', t('protection.halfInstalled', { file: 'blackops3patch.dll' }), t('protection.actionRepair'), t('action.repair')],
  [STATES.patchOnly, '/game', 'warn', 'status.needsAttention', t('protection.halfInstalled', { file: 'dsound.dll' }), t('protection.actionRepair'), t('action.repair')],
  [STATES.unsupported, '/game', 'danger', 'status.notProtected', t('build.unsupportedTitle'), '', null],
  [STATES.full, '/game', 'ok', 'status.protected', t('state.detailActive'), '', t('action.play')],
  [{ ...STATES.full, patch_matches_payload: false }, '/game', 'warn', 'status.needsAttention', t('protection.stale'), '', t('action.repair')],
]
for (const [s, located, tone, word, text, hint, button] of CARD) {
  test(`status panel for ${text}`, async () => {
    const { host } = await mountApp({ state: s, located })
    expect(
      within(host)
        .getByRole('tab', { name: t('tab.basic') })
        .getAttribute('aria-selected'),
    ).toBe('true')
    const card = statusCard(host)
    expect(card.dataset.tone).toBe(tone)
    const live = card.querySelector<HTMLElement>('[role="status"]')!
    expect(live.querySelector<HTMLElement>('.basic-status-title')!.textContent).toBe(t(word))
    expect(live.textContent).toContain([text, hint].filter(Boolean).join(' '))
    expect(live.querySelector<HTMLElement>('.basic-status-detail')!.textContent.trim()).toBe([text, hint].filter(Boolean).join(' '))
    const buttons = [...card.querySelectorAll('.basic-status-main button:not(.infotip-btn)')].map((b) => b.textContent)
    expect(buttons).toEqual(button ? [button] : [])
  })
}

test('before the first probe resolves, the panel says it is checking and offers no button', async () => {
  const { host } = await mountApp({ overrides: { install_state: () => new Promise(() => {}) } })
  const card = statusCard(host)
  expect(card.dataset.tone).toBe('checking')
  expect(card.textContent).toContain(t('status.checking'))
  expectAbsent(card.querySelector<HTMLElement>('button')!)
  expectAbsent(card.querySelector<HTMLElement>('.basic-status-detail')!)
})

test('a Linux full install is not green while the platform is unknown', async () => {
  const linux = { ...INFO, os: 'linux' }
  for (const linux_launch_option of [() => new Promise(() => {}), fails('IO_OTHER')]) {
    const { host } = await mountApp({ state: STATES.full, info: linux, overrides: { linux_launch_option } })
    await settle()
    const card = statusCard(host)
    expect(card.dataset.tone).not.toBe('ok')
    expect(host.textContent).not.toContain(t('status.protected'))
  }
})

test('a full install that Steam does not start is a warning, never Protected', async () => {
  const { host } = await mountApp({ state: STATES.full, candidates: ['/a/BO3', '/b/BO3'] })
  expect(statusCard(host).dataset.tone).toBe('ok')
  await openTab(user, host, 'advanced')
  await user.click(within(host).getByRole('radio', { name: '/b/BO3' }))
  await settle()
  const card = statusCard(host)
  expect(card.dataset.tone).toBe('warn')
  expect(card.textContent).toContain(t('status.needsAttention'))
  expect(card.textContent).toContain(t('state.detailOtherCopy', { steam: '/a/BO3' }))
  expect(card.textContent).toContain(t('protection.otherCopyTip'))
  expect(host.textContent).not.toContain(t('status.protected'))
  await openTab(user, host, 'basic')
  expect(within(card).getByRole('button', { name: t('action.play') })).toBeTruthy()
})

test('a confirmed last session with protections not active is a warning with the count', async () => {
  const lastSession = checkedReport({ not_active_count: 2 })
  const { host } = await mountApp({ state: STATES.full, lastSession })
  const card = statusCard(host)
  expect(card.dataset.tone).toBe('warn')
  expect(card.textContent).toContain(t('status.needsAttention'))
  expect(card.textContent).toContain(t('state.detailNotActive', { count: 2 }))
  expect(host.textContent).not.toContain(t('status.protected'))
  const { host: green } = await mountApp({ state: STATES.full, lastSession: checkedReport() })
  expect(statusCard(green).dataset.tone).toBe('ok')
})

test('an elevated copy offers no Play, and says to play from the normal window', async () => {
  const { host, backend: fake } = await mountApp({ state: STATES.full, info: { ...INFO, elevated: true } })
  const card = statusCard(host)
  expect(card.textContent).toContain(t('play.elevated'))
  expectAbsent(within(card).queryByRole('button', { name: t('action.play') }))
  expectAbsent(within(host).queryByRole('button', { name: t('action.play') }))
  expect(fake.callsOf('launch_game')).toEqual([])
})

test('the status panel Install button installs', async () => {
  const { host, backend: fake } = await mountApp({ state: STATES.notInstalled, overrides: { install: () => ({}) } })
  await user.click(within(statusCard(host)).getByRole('button', { name: t('action.install') }))
  expect(fake.callsOf('install')).toEqual([{ dir: '/game' }])
})

test('the status panel Repair button installs', async () => {
  const { host, backend: fake } = await mountApp({ state: STATES.proxyOnly, overrides: { install: () => ({}) } })
  await user.click(within(statusCard(host)).getByRole('button', { name: t('action.repair') }))
  expect(fake.callsOf('install')).toEqual([{ dir: '/game' }])
})

test('the status panel Choose folder button opens the folder picker', async () => {
  const { host, backend: fake } = await mountApp({ located: null, picked: '/picked' })
  await user.click(within(statusCard(host)).getByRole('button', { name: t('action.chooseFolder') }))
  expect(fake.callsOf('install_state')).toContainEqual({ dir: '/picked' })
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
  const finish = Promise.withResolvers<null>()
  const { host, backend: fake } = await mountApp({
    state: STATES.full,
    confirms: [true],
    overrides: {
      save_config: () => finish.promise,
      uninstall: () => ({}),
    },
  })
  await openTab(user, host, 'advanced')
  await user.click(field(host, t('settings.debugLog')))
  expect(fake.callsOf('save_config')).toHaveLength(1)
  await user.click(within(host).getByRole('button', { name: t('install.uninstall') }))
  expect(fake.lastConfirmText()).toBe(t('uninstall.confirmBody', { folder: '/game' }))
  expect(fake.callsOf('uninstall')).toEqual([])
  finish.resolve(null)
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
})

test('a saved locale applies before the first paint', async () => {
  __setCataloguesForTest(XX())
  const release = Promise.withResolvers<unknown>()
  const { host } = await mountApp({
    prefs: { ...PREFS, locale: 'xx' },
    overrides: {
      load_prefs: () => release.promise,
    },
  })
  expectAbsent(within(host).queryByRole('tab', { name: en['tab.basic'] }))
  release.resolve({ ...PREFS, locale: 'xx' })
  await settle()
  expect(within(host).getByRole('tab', { name: `⟦${en['tab.basic']}⟧` })).toBeTruthy()
})

test('a preferences load failure still renders, in the system language', async () => {
  const { host } = await mountApp({
    overrides: {
      load_prefs: fails('PREFS_DIR_UNAVAILABLE'),
    },
  })
  expect(within(host).getByRole('tab', { name: en['tab.basic'] })).toBeTruthy()
})

test('the preferences failure line re-words with the language, reason included', async () => {
  __setCataloguesForTest(XX())
  const { host } = await mountApp({
    overrides: {
      load_prefs: fails('PREFS_DIR_UNAVAILABLE'),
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

test('a Linux install no session has confirmed reads Installed, in grey, and names the launch option', async () => {
  const { host } = await mountApp({ state: STATES.full, info: { ...INFO, os: 'linux' }, overrides: { linux_launch_option: () => 'X %command%' } })
  await settle()
  const card = statusCard(host)
  expect(card.dataset.tone).toBe('neutral')
  expect(card.querySelector<HTMLElement>('.basic-status-title')!.textContent).toBe(en['status.installed'])
  expect(card.querySelector<HTMLElement>('.basic-status-detail')!.textContent).toBe(en['state.detailLaunchOption'])
})

const alerts = (host: HTMLElement) => within(host).queryAllByRole('alert')

test('the version sits beside the tabs, outside the tab list, once app_info has answered', async () => {
  const { host } = await mountApp({ state: STATES.full })
  const version = host.querySelector('.tabbar > .app-version')!
  expect(version.textContent).toBe('v0.0.1')
  expectAbsent(version.closest('[role="tablist"]'))
  const { host: early } = await mountApp({ overrides: { app_info: () => new Promise(() => {}) } })
  expectAbsent(early.querySelector('.app-version'))
})

test('the version shows in setup too', async () => {
  const { host } = await mountApp({ setup: 'auto', state: STATES.noFolder, located: null })
  expect(host.querySelector('.setup .app-version')?.textContent).toBe('v0.0.1')
})

test('a picked folder that is not the game is said in the status, with Choose folder on every tab', async () => {
  const { host, backend: fake } = await mountApp({ state: STATES.full, picked: '/x', overrides: { steam_starts: () => true } })
  await openTab(user, host, 'advanced')
  fake.on('install_state', () => STATES.notGameDir)
  await user.click(within(host).getByRole('button', { name: en['action.browse'] }))
  await settle()
  within(host).getByRole('button', { name: en['action.browse'] })
  await openTab(user, host, 'labs')
  within(host).getByRole('button', { name: en['action.chooseFolder'] })
  await openTab(user, host, 'basic')
  expect(host.querySelector('.basic-status [role="status"]')?.textContent).toContain(en['status.notGameDir'])
  fake.on('install_state', () => STATES.full)
  await user.click(within(host).getByRole('button', { name: en['action.chooseFolder'] }))
  await settle()
  expect(statusCard(host).dataset.tone).toBe('ok')
})

test('a failed install stays beside its button on Basic and Advanced, with no notice, until one works', async () => {
  const { host, backend: fake } = await mountApp({
    state: STATES.notInstalled,
    overrides: {
      install: fails('ACCESS_DENIED'),
    },
  })
  const install = () => user.click(within(statusCard(host)).getByRole('button', { name: en['action.install'] }))
  await install()
  await advance(60_000)
  expect(alerts(host).map((a) => a.textContent)).toEqual([`${en['failed.install']} ${en['error.ACCESS_DENIED']}`])
  expect(nth(alerts(host), 0).closest('.basic-status')).not.toBeNull()
  await openTab(user, host, 'advanced')
  expect(alerts(host)).toHaveLength(1)
  await openTab(user, host, 'basic')
  fake.on('install', () => ({}))
  await install()
  expect(alerts(host).map((a) => a.textContent)).toEqual([en['install.succeeded']])
})

test('an uninstall that left something behind is one lasting notice', async () => {
  const { host } = await mountApp({ state: STATES.full, confirms: [true], overrides: { uninstall: () => ({ foreign_dsound_left: true }) } })
  await openTab(user, host, 'advanced')
  await user.click(within(host).getByRole('button', { name: t('install.uninstall') }))
  await advance(20_000)
  expect(within(host).getByRole('alert').textContent).toBe(`${t('uninstall.succeeded', { folder: '/game' })} ${t('uninstall.foreignDsoundLeft')}`)
})

test('a newly picked folder is being checked, not Protected, until it answers', async () => {
  const answer = Promise.withResolvers<InstallState>()
  const { host, backend: fake } = await mountApp({ state: STATES.full, picked: '/b' })
  expect(statusCard(host).dataset.tone).toBe('ok')
  fake.on('install_state', () => answer.promise)
  await openTab(user, host, 'advanced')
  await user.click(within(host).getByRole('button', { name: en['action.browse'] }))
  await settle()
  const row = (name: string) => within(host).getByRole('group', { name })
  expect(row(en['install.gameFolder']).querySelector('.field-hint')?.textContent).toBe(`/b${en['status.checking']}`)
  expect(row(en['install.filesTitle']).querySelector('.files-state')?.textContent).toBe(en['status.checking'])
  const acting = [within(row(en['install.filesTitle'])).getByRole('button', { name: en['action.install'] }), within(host).getByRole('button', { name: en['install.uninstall'] })]
  for (const button of acting) {
    expect((button as HTMLButtonElement).disabled).toBe(true)
    await user.click(button)
  }
  expect([fake.callsOf('install'), fake.callsOf('uninstall')]).toEqual([[], []])
  expect([statusCard(host).dataset.tone, statusCard(host).querySelector('.basic-status-title')?.textContent]).toEqual(['checking', en['status.checking']])
  expect(host.textContent).not.toContain(en['settings.notGameFolder'])
  expect(host.textContent).not.toContain(en['state.notGameDir'])
  await act(async () => answer.resolve(STATES.unsupported))
  await settle()
  expect(statusCard(host).dataset.tone).toBe('danger')
})

test('after an uninstall the form shows what is on disk, and the next switch does not write the old password back', async () => {
  const secret = { ...CFG, networkpassword: 'secret' }
  let onDisk = secret
  const { host, backend: fake } = await mountApp({
    state: STATES.full,
    confirms: [true],
    overrides: {
      load_config: () => onDisk,
      uninstall: () => {
        onDisk = { ...CFG, networkpassword: '' }
        return {}
      },
    },
  })
  expect(field(host, t('online.password')).value).toBe('secret')
  fake.on('install_state', () => STATES.notInstalled)
  await openTab(user, host, 'advanced')
  await user.click(within(host).getByRole('button', { name: t('install.uninstall') }))
  await settle()
  await openTab(user, host, 'basic')
  expect(field(host, t('online.password')).value).toBe('')
  await user.click(field(host, t('online.privacyMode')))
  await settle()
  expect(fake.saves.map((s) => s.cfg.networkpassword)).toEqual([''])
})

test('after an uninstall the form stays locked until the file has been read again', async () => {
  const { host, backend: fake } = await mountApp({ state: STATES.full, confirms: [true], cfg: { ...CFG, networkpassword: 'secret' }, overrides: { uninstall: () => ({}) } })
  fake.on('load_config', () => new Promise(() => {}))
  await openTab(user, host, 'advanced')
  await user.click(within(host).getByRole('button', { name: t('install.uninstall') }))
  await settle()
  expect(field(host, t('online.privacyMode')).disabled).toBe(true)
  expect(host.textContent).toContain(t('settings.loading'))
})

test('coming back to the window shows an edit made in the file, and the next switch keeps it', async () => {
  let onDisk = CFG
  let mode = 'observe'
  const { host, backend: fake } = await mountApp({
    state: STATES.full,
    overrides: { load_config: () => onDisk, beta_states: () => [{ id: 'NET-042', mode, locked: false, records_only: false }] },
  })
  onDisk = { ...CFG, playername: 'Edited' }
  mode = 'enforce'
  await comeBack(fake)
  expect(field(host, t('online.playerName')).value).toBe('Edited')
  expect(within(panelOf(host, 'labs')).getByRole<HTMLInputElement>('radio', { name: en['labs.enforce'], hidden: true }).checked).toBe(true)
  await user.click(field(host, t('online.privacyMode')))
  await settle()
  expect(fake.saves.map((s) => s.cfg.playername)).toEqual(['Edited'])
})

test('a save that failed says Not saved until one works, and Try again saves what the form shows', async () => {
  const { host, backend: fake } = await mountApp({
    state: STATES.full,
    overrides: {
      save_config: fails('DISK_FULL'),
    },
  })
  const basic = panelOf(host, 'basic')
  const said = t('settings.notSaved', { reason: en['error.DISK_FULL'] })
  await user.click(field(host, t('online.privacyMode')))
  await user.click(field(host, t('mods.autoInstall')))
  await settle()
  expect(alerts(host).map((a) => a.classList.contains('pane-lock'))).toEqual([true])
  expect(basic.textContent).toContain(said)
  expect(panelOf(host, 'advanced').textContent).toContain(said)
  expect(field(host, t('online.privacyMode')).disabled).toBe(false)
  await user.click(within(basic).getByRole('button', { name: en['action.retry'] }))
  await settle()
  expect(alerts(host)).toHaveLength(1)
  expect(basic.textContent).toContain(said)
  fake.on('save_config', () => null)
  await user.click(within(basic).getByRole('button', { name: en['action.retry'] }))
  await settle()
  await advance(1000)
  expect(fake.saves.at(-1)!.cfg).toEqual({ ...CFG, privacymode: true, autoinstallmods: true })
  expect(host.querySelector('.pane-lock')).toBeNull()
  expect(alerts(host)).toHaveLength(0)
})

test('an edit made in the file while the uninstall question is open is kept by the next switch', async () => {
  let onDisk = CFG
  const { host, backend: fake } = await mountApp({ state: STATES.full, overrides: { load_config: () => onDisk } })
  const answer = Promise.withResolvers<boolean>()
  setDialogApi({ open: async () => null, confirm: () => answer.promise })
  await openTab(user, host, 'advanced')
  await user.click(within(host).getByRole('button', { name: t('install.uninstall') }))
  onDisk = { ...CFG, playername: 'Edited', networkpassword: 'new' }
  await comeBack(fake)
  answer.resolve(false)
  await settle()
  await user.click(field(host, t('online.privacyMode')))
  await settle()
  expect(fake.saves.map((s) => s.cfg)).toEqual([{ ...onDisk, privacymode: true }])
})

test('an install that saves the settings at last takes back Not saved, and the file is read again on return', async () => {
  let onDisk = CFG
  const { host, backend: fake } = await mountApp({
    state: STATES.notInstalled,
    overrides: { load_config: () => onDisk, save_config: fails('DISK_FULL'), install: () => ({}) },
  })
  await user.click(field(host, t('online.privacyMode')))
  await settle()
  expect(host.querySelector('.pane-lock')?.textContent).toContain(t('settings.notSaved', { reason: en['error.DISK_FULL'] }))
  fake.on('save_config', () => null)
  await user.click(within(panelOf(host, 'basic')).getByRole('button', { name: t('action.install') }))
  await settle()
  expect(fake.saves.at(-1)?.cfg).toEqual({ ...CFG, privacymode: true })
  expect(host.querySelector('.pane-lock')).toBeNull()
  expect(host.textContent).not.toContain(en['error.DISK_FULL'])
  onDisk = { ...CFG, playername: 'Edited' }
  await comeBack(fake)
  expect(field(host, t('online.playerName')).value).toBe('Edited')
})

test('a restart as administrator tells the new copy when settings are still not saved', async () => {
  for (const [save, unsaved] of [
    [fails('ACCESS_DENIED'), true],
    [() => null, false],
  ] as const) {
    const { host, backend: fake } = await mountApp({
      state: STATES.proxyOnly,
      overrides: { save_config: save, install: fails('NEEDS_ELEVATION'), elevate: () => false },
    })
    fireEvent.change(field(host, t('online.playerName')), { target: { value: 'Typed' } })
    await user.click(within(panelOf(host, 'basic')).getByRole('button', { name: t('action.repair') }))
    await settle()
    expect(fake.saves.map((s) => s.cfg.playername)).toEqual(['Typed'])
    expect(fake.callsOf('elevate')).toEqual([{ dir: '/game', resume: 'install', settingsUnsaved: unsaved }])
  }
})

test('the password goes to the clipboard as a secret, and never as plain text when that fails', async () => {
  const secret = 'plugin:clipboard-manager|write_secret'
  const { host, backend: fake } = await mountApp({ state: STATES.full, cfg: { ...CFG, networkpassword: 'hunter2' }, plugins: true })
  const copy = () => within(field(host, t('online.password')).closest<HTMLElement>('.panel-row')!).getByRole('button', { name: /^Cop/ })
  await user.click(copy())
  expect(fake.callsOf(secret)).toEqual([{ text: 'hunter2' }])
  expect(copy().textContent).toBe(t('action.copied'))
  fake.on(secret, fails('no clipboard'))
  await user.click(copy())
  expect(copy().textContent).toBe(t('action.copyFailed'))
  expect(fake.callsOf('plugin:clipboard-manager|write_text')).toEqual([])
})

test('while the uninstall question is open nothing says it runs, and no save starts behind it', async () => {
  const answer = Promise.withResolvers<boolean>()
  const { host, backend: fake } = await mountApp({ state: STATES.full, overrides: { uninstall: () => new Promise(() => {}) } })
  setDialogApi({
    open: async () => null,
    confirm: () => answer.promise,
  })
  await openTab(user, host, 'advanced')
  const uninstall = within(panelOf(host, 'advanced')).getByRole<HTMLButtonElement>('button', { name: t('install.uninstall') })
  await user.click(uninstall)
  expect(host.textContent).toContain(t('settings.asking'))
  expect(host.textContent).not.toContain(t('settings.uninstalling'))
  expect(host.querySelectorAll('button[data-loading]')).toHaveLength(0)
  expect([uninstall.disabled, field(host, t('settings.debugLog')).disabled]).toEqual([true, true])
  await act(async () => answer.resolve(true))
  await settle()
  expect(host.textContent).toContain(t('settings.uninstalling'))
  expect([...host.querySelectorAll('button[data-loading]')].map((b) => b.textContent)).toEqual([t('install.uninstall')])
  expect(fake.callsOf('uninstall')).toHaveLength(1)
})

test('a debug log choice that was not saved says so on its own row too', async () => {
  const { host } = await mountApp({
    state: STATES.full,
    overrides: {
      save_config: fails('DISK_FULL'),
    },
  })
  await openTab(user, host, 'advanced')
  await user.click(field(host, t('settings.debugLog')))
  await settle()
  const box = field(host, t('settings.debugLog'))
  expect(describedTexts(box)).toEqual([en['settings.unsavedAbove']])
})

test('settings the owner of the folder cannot read are a lasting note, also after a Labs choice wrote the file', async () => {
  let state: InstallState = STATES.full
  const { host, backend: fake } = await mountApp({
    info: { ...INFO, os: 'linux' },
    overrides: {
      install_state: () => state,
      set_beta_choice: () => {
        state = { ...STATES.full, conf_hidden_from_owner: true }
        return true
      },
    },
  })
  expect(host.textContent).not.toContain(t('state.confHidden'))
  await openTab(user, host, 'labs')
  await user.click(within(within(host).getByRole('radiogroup', { name: en['labs.name.NET-042'] })).getByRole('radio', { name: en['labs.enforce'] }))
  await settle()
  await advance(60_000)
  expect(fake.callsOf('set_beta_choice')).toHaveLength(1)
  for (const id of ['basic', 'advanced'] as const) expect(panelOf(host, id).querySelector('.pane-lock')?.textContent).toBe(t('state.confHidden'))
  expect(field(host, t('online.privacyMode')).disabled).toBe(false)
})
