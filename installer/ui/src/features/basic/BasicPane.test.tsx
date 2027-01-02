// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect, jest } from 'bun:test'
import { t } from '../../i18n'
import { within } from '../../testing/render'
import { useDom, text, expectAbsent, nth, statusCard, describedTexts } from '../../testing/dom'
import { fails } from '../../testing/fakeBackend'
import { CFG, INFO, PREFS, STATES, ANSWERED, formOf, AUTO_LAUNCH, LAUNCH_OPTION } from '../../testing/fixtures'
import BasicPane from './BasicPane'
import { LAUNCH_HOLD_MS } from '../../app/useInstaller'
import { act, type ComponentProps } from 'react'

const { mount, mountApp, advance, settle, unmount, user } = useDom({ fakeTimers: true })

const basic = (host: HTMLElement) => within(host).getByRole('tabpanel', { name: t('tab.basic') })
const online = (host: HTMLElement) =>
  within(basic(host))
    .getByRole('heading', { name: t('basic.online') })
    .closest<HTMLElement>('section')!
const actions = (el: HTMLElement) => [...el.querySelectorAll('button')].filter((b) => !b.classList.contains('infotip-btn'))

test('a game file that could not be read is a calm warning that keeps Play as the retry and offers another folder', async () => {
  const { host } = await mountApp({ state: STATES.unreadable })
  const panel = statusCard(host)
  expect(panel.dataset.tone).toBe('warn')
  expect(text(panel.querySelector('.basic-status-detail'))).toBe(`${t('build.unreadable')} ${t('build.unreadableTip')}`)
  expect(actions(panel).map(text)).toEqual([t('action.play'), t('action.chooseFolder')])
  expect(host.textContent).not.toContain(t('status.protected'))
})

test('only the text is a live region; the action sits outside it', async () => {
  const { host } = await mountApp({ state: STATES.full })
  const live = statusCard(host).querySelector<HTMLElement>('[role="status"]')!
  expect(text(live)).toContain(t('status.protected'))
  expectAbsent(live.querySelector('button'))
})

const BASE: ComponentProps<typeof BasicPane> = {
  status: { tone: 'ok', word: { key: 'status.protected' }, detail: null },
  hint: null,
  primary: 'play',
  busy: null,
  launching: false,
  onPrimary: () => {},
  onBrowse: () => {},
  build: null,
  elevated: false,
  countdown: null,
  countdownCancelled: false,
  onCancelCountdown: () => {},
  autoLaunch: false,
  onAutoLaunch: () => {},
  autoLaunchNeedsConfirm: false,
  failure: null,
  update: { status: 'idle' },
  version: undefined,
  onCheckUpdate: undefined,
  onOpenRelease: undefined,
  form: formOf(),
}
const pane = (props: Partial<ComponentProps<typeof BasicPane>>) => mount(<BasicPane {...BASE} {...props} />)

test('each tone has its own icon, so the state does not rely on colour', () => {
  const tones = ['checking', 'ok', 'neutral', 'warn', 'danger'] as const
  const icons = tones.map((tone) => {
    const host = pane({ status: { tone, word: { key: 'status.protected' }, detail: null } })
    return /tabler-icon-([\w-]+)/.exec(host.querySelector('svg.basic-status-icon[aria-hidden="true"]')?.getAttribute('class') ?? '')?.[1]
  })
  expect(icons.every(Boolean)).toBe(true)
  expect(new Set(icons).size).toBe(tones.length)
})

test('while busy, Play is disabled, shows its spinner and keeps its name', () => {
  const host = pane({ busy: 'launch' })
  const play = host.querySelector<HTMLButtonElement>('.basic-status-action')!
  expect(text(play)).toContain(t('action.play'))
  expect(play.disabled).toBe(true)
  expect(play.hasAttribute('data-loading')).toBe(true)
  expect(pane({ busy: null }).querySelector<HTMLButtonElement>('.basic-status-action')!.disabled).toBe(false)
})

test('while something else runs or asks, Play is disabled without a spinner', () => {
  for (const busy of ['uninstall', 'asking'] as const) {
    const play = pane({ busy }).querySelector<HTMLButtonElement>('.basic-status-action')!
    expect([play.disabled, play.hasAttribute('data-loading')]).toEqual([true, false])
  }
})

const title = (panel: HTMLElement) => text(panel.querySelector('[role="status"] .basic-status-title'))
const playLoading = (panel: HTMLElement) => panel.querySelector('.basic-status-action')!.hasAttribute('data-loading')

test('pressing Play says the game is starting, and keeps saying it for a while after Steam takes it', async () => {
  const done = Promise.withResolvers<null>()
  const { host } = await mountApp({
    state: STATES.full,
    prefs: ANSWERED,
    overrides: {
      launch_game: () => done.promise,
    },
  })
  const panel = statusCard(host)
  await user.click(within(panel).getByRole('button', { name: t('action.play') }))
  expect(title(panel)).toBe(t('status.launching'))
  await act(async () => done.resolve(null))
  await advance(LAUNCH_HOLD_MS - 1)
  expect(title(panel)).toBe(t('status.launching'))
  expect(playLoading(panel)).toBe(true)
  await advance(1)
  expect(title(panel)).toBe(t('status.protected'))
  expect(playLoading(panel)).toBe(false)
})

test('a failed launch stops saying it is starting at once', async () => {
  const { host } = await mountApp({
    state: STATES.full,
    prefs: ANSWERED,
    overrides: {
      launch_game: fails('no steam'),
    },
  })
  const panel = statusCard(host)
  await user.click(within(panel).getByRole('button', { name: t('action.play') }))
  await settle()
  expect(title(panel)).toBe(t('status.protected'))
  expect(playLoading(panel)).toBe(false)
})

test('an auto-launch also keeps saying it is starting after Steam takes it', async () => {
  const { host, backend: fake } = await mountApp({
    state: STATES.full,
    prefs: AUTO_LAUNCH,
    overrides: { launch_game: () => null },
  })
  const panel = statusCard(host)
  await advance(5000)
  expect(fake.callsOf('launch_game')).toHaveLength(1)
  expect(title(panel)).toBe(t('status.launching'))
  await advance(LAUNCH_HOLD_MS)
  expect(title(panel)).toBe(t('status.protected'))
})

test('unmounting while it says it is starting leaves no timer behind', async () => {
  const { host, backend: fake } = await mountApp({ state: STATES.full, prefs: ANSWERED, overrides: { launch_game: () => null } })
  await user.click(within(statusCard(host)).getByRole('button', { name: t('action.play') }))
  expect(fake.callsOf('launch_game')).toHaveLength(1)
  unmount(host)
  expect(jest.getTimerCount()).toBe(0)
})

test('an unsupported build shows its notice in the status panel and no second launch button', async () => {
  const { host } = await mountApp({ state: STATES.unsupported })
  const panel = statusCard(host)
  expect(panel.querySelector('.build-warn')).not.toBe(null)
  expect(actions(basic(host)).filter((b) => /launch|play/i.test(text(b)))).toEqual([])
})

test('the auto-launch countdown sits in the status panel with its Cancel, and its ticks are not announced', async () => {
  const { host } = await mountApp({ state: STATES.full, prefs: AUTO_LAUNCH, overrides: { launch_game: () => null } })
  const panel = statusCard(host)
  const ticking = within(panel).getByText(t('autolaunch.countdown', { count: 5 }))
  expect(ticking.closest('[role="status"], [aria-live]')).toBeNull()
  within(panel).getByRole('button', { name: t('action.cancel') })
})

const startOnOpen = (root: HTMLElement) => within(root).queryByRole<HTMLInputElement>('switch', { name: t('basic.startOnOpen') })

test('Play comes before Start on open', async () => {
  const { host } = await mountApp({ state: STATES.full, prefs: ANSWERED })
  const panel = statusCard(host)
  const play = within(panel).getByRole('button', { name: t('action.play') })
  expect(play.compareDocumentPosition(startOnOpen(panel)!) & 4).toBe(4)
})

test('Start on open is a row of the status panel, with its tip, and saves the preference', async () => {
  const { host, backend: fake } = await mountApp({ state: STATES.full, prefs: ANSWERED })
  const panel = statusCard(host)
  const sw = startOnOpen(panel)!
  expectAbsent(sw.closest('[role="status"]'))
  expect(sw.checked).toBe(false)
  const tip = within(panel).getByRole('button', { name: t('info.more', { topic: t('basic.startOnOpen') }) })
  await user.hover(tip)
  expect(describedTexts(tip)).toEqual([t('basic.startOnOpenInfo')])
  await user.click(sw)
  await advance(750)
  expect(fake.prefSaves.at(-1)).toEqual(AUTO_LAUNCH)
  expect(fake.saves).toEqual([])
})

test.each([
  ['notInstalled', '/game'],
  ['noFolder', null],
  ['proxyOnly', '/game'],
])('%s: no Start on open when the action is not Play', async (s, located) => {
  const { host } = await mountApp({ state: STATES[s as keyof typeof STATES], located, prefs: { ...PREFS, autolaunchgame: true } })
  expect(actions(statusCard(host)).map(text)).not.toContain(t('action.play'))
  expectAbsent(startOnOpen(statusCard(host)))
})

test('checking: no Start on open', async () => {
  const { host } = await mountApp({ overrides: { install_state: () => new Promise(() => {}) } })
  expectAbsent(startOnOpen(statusCard(host)))
})

test('a copy running as administrator shows Start on open disabled, described by why', async () => {
  const { host } = await mountApp({ state: STATES.full, info: { ...INFO, elevated: true } })
  const sw = startOnOpen(statusCard(host))!
  expect(sw.disabled).toBe(true)
  expect(describedTexts(sw)).toContain(t('play.elevated'))
})

test('turning Start on open on does not start a countdown in this run', async () => {
  const { host, backend: fake } = await mountApp({ state: STATES.full, prefs: ANSWERED, overrides: { launch_game: () => null } })
  await user.click(startOnOpen(statusCard(host))!)
  await advance(6000)
  expect(statusCard(host).textContent).not.toContain('Starting the game')
  expect(fake.callsOf('launch_game')).toHaveLength(0)
})

test('turning Start on open off ends a running countdown', async () => {
  const { host, backend: fake } = await mountApp({
    state: STATES.full,
    prefs: AUTO_LAUNCH,
    overrides: { launch_game: () => null },
  })
  expect(statusCard(host).textContent).toContain('Starting the game')
  await user.click(startOnOpen(statusCard(host))!)
  await advance(6000)
  expect(statusCard(host).textContent).not.toContain('Starting the game')
  expect(fake.callsOf('launch_game')).toHaveLength(0)
})

test('on Linux, while it is on and no session has confirmed the launch option, it says it waits', async () => {
  let { host } = await mountApp({ state: STATES.full, launchOption: LAUNCH_OPTION, prefs: { ...PREFS, autolaunchgame: true } })
  const sw = startOnOpen(statusCard(host))!
  expect(describedTexts(sw)).toContain(t('autolaunch.linuxNeedsConfirm'))
  ;({ host } = await mountApp({ state: STATES.full, launchOption: LAUNCH_OPTION, prefs: { ...PREFS, autolaunchgame: false } }))
  expect(statusCard(host).textContent).not.toContain(t('autolaunch.linuxNeedsConfirm'))
})

test('the Online panel holds its rows in order, each with its tip', async () => {
  const { host } = await mountApp({ state: STATES.full })
  const rows = [...online(host).querySelectorAll<HTMLElement>('.panel-row')]
  const want = [
    ['online.playerName', 'online.playerNameInfo'],
    ['online.password', 'online.passwordInfo'],
    ['online.friendsOnly', 'online.friendsOnlyInfo'],
    ['online.privacyMode', 'online.privacyModeInfo'],
    ['mods.autoInstall', 'mods.autoInstallInfo'],
  ] as const
  expect(rows.map((r) => text(r.querySelector<HTMLElement>('.field-label > :first-child')))).toEqual(want.map(([k]) => t(k)))
  for (const [i, [label, info]] of want.entries()) {
    const row = nth(rows, i)
    const tip = within(row).getByRole('button', { name: t('info.more', { topic: t(label) }) })
    await user.hover(tip)
    expect(describedTexts(tip)).toEqual([t(info)])
  }
  for (const k of ['online.friendsOnly', 'online.privacyMode', 'mods.autoInstall'] as const) {
    within(online(host)).getByRole('switch', { name: t(k) })
  }
})

test("Auto-install mods shows the file's value and saves a change under its own key", async () => {
  const toggle = (host: HTMLElement) => within(online(host)).getByRole<HTMLInputElement>('switch', { name: t('mods.autoInstall') })
  const on = await mountApp({ state: STATES.full, cfg: { ...CFG, autoinstallmods: true } })
  expect(toggle(on.host).checked).toBe(true)
  unmount(on.host)
  const { host, backend: fake } = await mountApp({ state: STATES.full, cfg: { ...CFG, autoinstallmods: false } })
  expect(toggle(host).checked).toBe(false)
  await user.click(toggle(host))
  await advance(750)
  expect(toggle(host).checked).toBe(true)
  expect(fake.saves.at(-1)!.cfg).toEqual({ ...CFG, autoinstallmods: true })
})

test('the player name row counts bytes beside the input', async () => {
  const { host } = await mountApp({ state: STATES.full })
  const name = within(online(host)).getByLabelText(t('online.playerName'))
  const counter = host.ownerDocument.getElementById(name.getAttribute('aria-describedby')!)!
  expect(name.closest('.panel-row')?.contains(counter)).toBe(true)
  expect(text(counter)).toBe(t('field.counter', { used: 3, max: INFO.playername_max }))
})

test('the form lock disables every Online control and says why once', async () => {
  const { host } = await mountApp({ state: STATES.noFolder, located: null })
  const panel = online(host)
  expect(text(panel).split(t('settings.needFolder')).length - 1).toBe(1)
  const inputs = [...panel.querySelectorAll('input')]
  expect(inputs.length).toBe(5)
  expect(inputs.filter((i) => !i.disabled).map((i) => i.outerHTML)).toEqual([])
  expect(
    actions(panel)
      .filter((b) => !b.disabled)
      .map(text),
  ).toEqual([])
})

test('an unsupported build offers the update check once, and its answer stays in the card', () => {
  let asked = 0
  const props = { build: STATES.unsupported.game_build, primary: 'none' as const, onCheckUpdate: () => asked++, version: '0.0.1' }
  const first = pane(props)
  within(first)
    .getByRole('button', { name: t('build.check') })
    .click()
  expect(asked).toBe(1)
  expect(pane({ ...props, update: { status: 'current' } }).textContent).toContain(t('update.upToDate', { version: '0.0.1' }))
  expect(pane({ ...props, update: { status: 'error', error: 'UPDATE_NETWORK' } }).textContent).toContain(t('error.UPDATE_NETWORK'))
  const found = pane({ ...props, update: { status: 'available', tag: 'v1.0.0' }, onOpenRelease: () => {} })
  within(found).getByRole('button', { name: t('update.openRelease') })
  expectAbsent(within(found).queryByRole('button', { name: t('build.check') }))
})
