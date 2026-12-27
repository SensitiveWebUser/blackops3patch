// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect, jest } from 'bun:test'
import { t, type MessageKey } from '../../i18n'
import { within } from '../../testing/render'
import { useDom, text, expectAbsent, expectSame, nth } from '../../testing/dom'
import { CFG, INFO, PREFS, STATES, ANSWERED } from '../../testing/fixtures'
import BasicPane from './BasicPane'
import { LAUNCH_HOLD_MS } from '../../app/useInstaller'
import { act, type ComponentProps } from 'react'
import type { Status } from '../../domain/installState'
import { mediaBlock, readCss, rule } from '../../testing/css'

const { mount, mountApp, advance, settle, unmount, user } = useDom({ fakeTimers: true })

const basic = (host: HTMLElement) => within(host).getByRole('tabpanel', { name: t('tab.basic') })
const statusPanel = (host: HTMLElement) => basic(host).querySelector<HTMLElement>('.basic-status')!
const online = (host: HTMLElement) =>
  within(basic(host))
    .getByRole('heading', { name: t('basic.online') })
    .closest<HTMLElement>('section')!
const actions = (el: HTMLElement) => [...el.querySelectorAll('button')].filter((b) => !b.classList.contains('infotip-btn') && !b.closest('[hidden], details:not([open])'))

test.each([
  ['full', '/game', 'footer.protected', 'action.play'],
  ['notInstalled', '/game', 'footer.notInstalled', 'action.install'],
  ['noFolder', null, 'footer.notInstalled', 'action.chooseFolder'],
])('%s: the status panel says its word and offers its one action', async (s, located, word, action) => {
  const { host } = await mountApp({ state: STATES[s as keyof typeof STATES], located })
  const panel = statusPanel(host)
  expect(text(panel.querySelector('.basic-status-title'))).toBe(t(word as MessageKey))
  expect(actions(panel).map(text)).toEqual([t(action as MessageKey)])
  expect(panel.dataset.tone).toBe(host.querySelector<HTMLElement>('.foot-status')!.dataset.tone)
})

test('full: the detail is the install folder and the supported build, with the whole path in its title', async () => {
  const { host } = await mountApp({ state: STATES.full })
  const detail = statusPanel(host).querySelector<HTMLElement>('.basic-status-detail')!
  expect(text(detail)).toBe(t('basic.installedInSupported', { folder: '/game' }))
  expect(detail.title).toBe('/game')
})

test('a long install folder is shortened in the middle, keeping its own name', async () => {
  const long = '/home/someone/.local/share/Steam/steamapps/common/Call of Duty Black Ops III'
  const { host } = await mountApp({ state: STATES.full, located: long })
  const detail = statusPanel(host).querySelector<HTMLElement>('.basic-status-detail')!
  expect(text(detail)).toContain('…')
  expect(text(detail)).toContain('Call of Duty Black Ops III')
  expect(detail.title).toBe(long)
})

test('a game file that could not be read is a calm warning that keeps Play as the retry', async () => {
  const { host } = await mountApp({ state: STATES.unreadable })
  const panel = statusPanel(host)
  expect(panel.dataset.tone).toBe('warn')
  expect(text(panel.querySelector('.basic-status-detail'))).toBe(`${t('build.unreadable')} ${t('build.unreadableTip')}`)
  expect(actions(panel).map(text)).toEqual([t('action.play')])
  expect(host.textContent).not.toContain(t('footer.protected'))
})

test('noFolder: the detail is the fact and what to do', async () => {
  const { host } = await mountApp({ state: STATES.noFolder, located: null })
  expect(text(statusPanel(host).querySelector('.basic-status-detail'))).toBe(`${t('state.noFolder')} ${t('protection.actionBrowse')}`)
})

test('only the text is a live region; the action sits outside it', async () => {
  const { host } = await mountApp({ state: STATES.full })
  const live = statusPanel(host).querySelector<HTMLElement>('[role="status"]')!
  expect(text(live)).toContain(t('footer.protected'))
  expectAbsent(live.querySelector('button'))
})

test('checking: the checking title, the checking tone, no action', async () => {
  const { host } = await mountApp({ overrides: { install_state: () => new Promise(() => {}) } })
  const panel = statusPanel(host)
  expect(panel.dataset.tone).toBe('checking')
  expect(text(panel.querySelector('.basic-status-title'))).toBe(t('status.checking'))
  expect(actions(panel)).toEqual([])
})

const pane = (props: Partial<ComponentProps<typeof BasicPane>>) =>
  mount(
    <BasicPane
      prot={{ text: null, hint: null }}
      status={{ tone: 'ok', word: { key: 'footer.protected' }, detail: null }}
      primary="play"
      onPrimary={() => {}}
      dir="/game"
      cfg={CFG}
      edit={() => {}}
      trimField={() => {}}
      {...props}
    />,
  )

test('each tone has its own icon, so the state does not rely on colour', () => {
  const tones = ['checking', 'ok', 'neutral', 'warn', 'danger'] as const
  const icons = tones.map((tone) => {
    const host = pane({ status: { tone, word: { key: 'footer.protected' }, detail: null } })
    return /tabler-icon-([\w-]+)/.exec(host.querySelector('.basic-status-icon svg[aria-hidden="true"]')?.getAttribute('class') ?? '')?.[1]
  })
  expect(icons.every(Boolean)).toBe(true)
  expect(new Set(icons).size).toBe(tones.length)
})

test('a tone it does not know shows as danger, never as an unearned green', () => {
  const status = (tone: string) => ({ tone, word: { key: 'footer.protected' }, detail: null }) as unknown as Status
  const host = pane({ status: status('bogus') })
  expect(host.querySelector<HTMLElement>('.basic-status')!.dataset.tone).toBe('danger')
  const proto = pane({ status: status('toString') })
  expect(proto.querySelector<HTMLElement>('.basic-status')!.dataset.tone).toBe('danger')
})

test('while busy, Play is disabled, shows its spinner and keeps its name', () => {
  const host = pane({ busy: true })
  const play = host.querySelector<HTMLButtonElement>('.basic-status-action')!
  expect(text(play)).toContain(t('action.play'))
  expect(play.disabled).toBe(true)
  expect(play.hasAttribute('data-loading')).toBe(true)
  expect(pane({ busy: false }).querySelector<HTMLButtonElement>('.basic-status-action')!.disabled).toBe(false)
})

const title = (panel: HTMLElement) => text(panel.querySelector('[role="status"] .basic-status-title'))
const playLoading = (panel: HTMLElement) => panel.querySelector('.basic-status-action')!.hasAttribute('data-loading')

test('pressing Play says the game is starting, and keeps saying it for a while after Steam takes it', async () => {
  let done: (v: null) => void = () => {}
  const { host } = await mountApp({
    state: STATES.full,
    prefs: ANSWERED,
    overrides: {
      launch_game: () =>
        new Promise((r) => {
          done = r
        }),
    },
  })
  const panel = statusPanel(host)
  await user.click(within(panel).getByRole('button', { name: t('action.play') }))
  expect(title(panel)).toBe(t('status.launching'))
  await act(async () => done(null))
  await advance(LAUNCH_HOLD_MS - 1)
  expect(title(panel)).toBe(t('status.launching'))
  expect(playLoading(panel)).toBe(true)
  await advance(1)
  expect(title(panel)).toBe(t('footer.protected'))
  expect(playLoading(panel)).toBe(false)
})

test('a failed launch stops saying it is starting at once', async () => {
  const { host } = await mountApp({
    state: STATES.full,
    prefs: ANSWERED,
    overrides: {
      launch_game: () => {
        throw 'no steam'
      },
    },
  })
  const panel = statusPanel(host)
  await user.click(within(panel).getByRole('button', { name: t('action.play') }))
  await settle()
  expect(title(panel)).toBe(t('footer.protected'))
  expect(playLoading(panel)).toBe(false)
})

test('an auto-launch also keeps saying it is starting after Steam takes it', async () => {
  const { host, backend: fake } = await mountApp({
    state: STATES.full,
    prefs: { ...PREFS, checkupdatesonlaunch: false, autolaunchgame: true },
    overrides: { launch_game: () => null },
  })
  const panel = statusPanel(host)
  await advance(5000)
  expect(fake.callsOf('launch_game')).toHaveLength(1)
  expect(title(panel)).toBe(t('status.launching'))
  await advance(LAUNCH_HOLD_MS)
  expect(title(panel)).toBe(t('footer.protected'))
})

test('unmounting while it says it is starting leaves no timer behind', async () => {
  const { host, backend: fake } = await mountApp({ state: STATES.full, prefs: ANSWERED, overrides: { launch_game: () => null } })
  await user.click(within(statusPanel(host)).getByRole('button', { name: t('action.play') }))
  expect(fake.callsOf('launch_game')).toHaveLength(1)
  unmount(host)
  expect(jest.getTimerCount()).toBe(0)
})

const popped = (host: HTMLElement) => statusPanel(host).querySelector('.basic-status-icon')!.hasAttribute('data-pop')

test('the status tick pops when an install turns the panel green, not when the first probe does', async () => {
  expect(popped((await mountApp({ state: STATES.full })).host)).toBe(false)
  let installed = false
  const overrides = {
    install: () => {
      installed = true
      return { exports_verified: 2 }
    },
    install_state: () => (installed ? STATES.full : STATES.notInstalled),
  }
  const { host } = await mountApp({ state: STATES.notInstalled, prefs: ANSWERED, overrides })
  expect(popped(host)).toBe(false)
  await user.click(within(statusPanel(host)).getByRole('button', { name: t('action.install') }))
  await settle()
  expect(statusPanel(host).dataset.tone).toBe('ok')
  expect(popped(host)).toBe(true)
})

test('a copy running as administrator says where to play instead of offering Play', async () => {
  const { host } = await mountApp({ state: STATES.full, info: { ...INFO, elevated: true } })
  const panel = statusPanel(host)
  expectAbsent(within(panel).queryByRole('button', { name: t('action.play') }))
  expect(text(panel)).toContain(t('play.elevated'))
})

test('an unsupported build shows its notice in the status panel and no second launch button', async () => {
  const { host } = await mountApp({ state: STATES.unsupported })
  const panel = statusPanel(host)
  expect(panel.querySelector('.build-warn')).not.toBe(null)
  expect(actions(basic(host)).filter((b) => /launch|play/i.test(text(b)))).toEqual([])
})

test('the auto-launch countdown sits in the status panel with its Cancel, as its own status line', async () => {
  const { host } = await mountApp({ state: STATES.full, prefs: { ...PREFS, checkupdatesonlaunch: false, autolaunchgame: true }, overrides: { launch_game: () => null } })
  const panel = statusPanel(host)
  const lines = within(panel).getAllByRole('status')
  expect(lines).toHaveLength(2)
  expect(text(nth(lines, 1))).toContain(t('autolaunch.countdown', { count: 5 }))
  within(panel).getByRole('button', { name: t('autolaunch.cancel') })
})

const startOnOpen = (root: HTMLElement) => within(root).queryByRole<HTMLInputElement>('switch', { name: t('basic.startOnOpen') })
const LINUX = 'WINEDLLOVERRIDES="dsound=n,b" %command%'

test('Play comes before Start on open in the DOM and on screen at every width', async () => {
  const { host } = await mountApp({ state: STATES.full, prefs: ANSWERED })
  const panel = statusPanel(host)
  const play = within(panel).getByRole('button', { name: t('action.play') })
  expect(play.compareDocumentPosition(startOnOpen(panel)!) & 4).toBe(4)
  const css = await readCss('features/basic/BasicPane.css')
  expect(css).not.toMatch(/(row|column)-reverse/)
  expect(rule(mediaBlock(css, '(max-width: 480px)'), '.basic-status-actions')).toMatch(/flex-direction:\s*row;/)
})

test('Start on open sits beside Play in the status panel, with its tip, and saves the preference', async () => {
  const { host, backend: fake } = await mountApp({ state: STATES.full, prefs: ANSWERED })
  const panel = statusPanel(host)
  const sw = startOnOpen(panel)!
  const play = within(panel).getByRole('button', { name: t('action.play') })
  expectSame(sw.closest('.basic-status-actions'), play.closest('.basic-status-actions'))
  expect(sw.closest('.basic-status-actions')).not.toBe(null)
  expectAbsent(sw.closest('[role="status"]'))
  expect(sw.checked).toBe(false)
  const tip = within(panel).getByRole('button', { name: t('info.more', { topic: t('basic.startOnOpen') }) })
  await user.hover(tip)
  expect(host.ownerDocument.getElementById(tip.getAttribute('aria-describedby')!)!.textContent).toContain(t('basic.startOnOpenInfo'))
  await user.click(sw)
  await advance(750)
  expect(fake.prefSaves.at(-1)).toEqual({ ...PREFS, checkupdatesonlaunch: false, autolaunchgame: true })
  expect(fake.saves).toEqual([])
})

test.each([
  ['notInstalled', '/game'],
  ['noFolder', null],
  ['proxyOnly', '/game'],
])('%s: no Start on open when the action is not Play', async (s, located) => {
  const { host } = await mountApp({ state: STATES[s as keyof typeof STATES], located, prefs: { ...PREFS, autolaunchgame: true } })
  expect(actions(statusPanel(host)).map(text)).not.toContain(t('action.play'))
  expectAbsent(startOnOpen(statusPanel(host)))
})

test('checking: no Start on open', async () => {
  const { host } = await mountApp({ overrides: { install_state: () => new Promise(() => {}) } })
  expectAbsent(startOnOpen(statusPanel(host)))
})

test('a copy running as administrator shows Start on open disabled, described by why', async () => {
  const { host } = await mountApp({ state: STATES.full, info: { ...INFO, elevated: true } })
  const sw = startOnOpen(statusPanel(host))!
  expect(sw.disabled).toBe(true)
  const why = sw
    .getAttribute('aria-describedby')!
    .split(' ')
    .map((id) => host.ownerDocument.getElementById(id)!.textContent)
  expect(why.join(' ')).toContain(t('play.elevated'))
})

test('turning Start on open on does not start a countdown in this run', async () => {
  const { host, backend: fake } = await mountApp({ state: STATES.full, prefs: ANSWERED, overrides: { launch_game: () => null } })
  await user.click(startOnOpen(statusPanel(host))!)
  await advance(6000)
  expect(statusPanel(host).textContent).not.toContain('Starting the game')
  expect(fake.callsOf('launch_game')).toHaveLength(0)
})

test('turning Start on open off ends a running countdown', async () => {
  const { host, backend: fake } = await mountApp({
    state: STATES.full,
    prefs: { ...PREFS, checkupdatesonlaunch: false, autolaunchgame: true },
    overrides: { launch_game: () => null },
  })
  expect(statusPanel(host).textContent).toContain('Starting the game')
  await user.click(startOnOpen(statusPanel(host))!)
  await advance(6000)
  expect(statusPanel(host).textContent).not.toContain('Starting the game')
  expect(fake.callsOf('launch_game')).toHaveLength(0)
})

test('on Linux, while it is on and no session has confirmed the launch option, it says it waits', async () => {
  let { host } = await mountApp({ state: STATES.full, launchOption: LINUX, prefs: { ...PREFS, autolaunchgame: true } })
  const sw = startOnOpen(statusPanel(host))!
  const said = sw
    .getAttribute('aria-describedby')!
    .split(' ')
    .map((id) => host.ownerDocument.getElementById(id)!.textContent)
  expect(said).toContain(t('autolaunch.linuxNeedsConfirm'))
  ;({ host } = await mountApp({ state: STATES.full, launchOption: LINUX, prefs: { ...PREFS, autolaunchgame: false } }))
  expect(statusPanel(host).textContent).not.toContain(t('autolaunch.linuxNeedsConfirm'))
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
    expect(host.ownerDocument.getElementById(tip.getAttribute('aria-describedby')!)!.textContent).toContain(t(info))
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
  expect(name.closest('.field-count')?.contains(counter)).toBe(true)
  expect(text(counter)).toBe(t('field.counter', { used: 3, max: INFO.playername_max }))
})

test('the password row offers Show, Generate and Copy, in that order, Generate and Copy bordered', async () => {
  const { host } = await mountApp({ state: STATES.full, cfg: { ...CFG, networkpassword: 'hunter2' } })
  const row = within(online(host)).getByLabelText(t('online.password')).closest<HTMLElement>('.panel-row')!
  const buttons = actions(row)
  expect(buttons.map((b) => b.getAttribute('aria-label') ?? text(b))).toEqual([t('action.show'), t('action.generate'), t('action.copy')])
  for (const b of buttons.slice(1)) expect(b.dataset.variant).toBe('default')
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
