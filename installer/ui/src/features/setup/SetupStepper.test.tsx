// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect } from 'bun:test'
import en from '../../i18n/en'
import { t } from '../../i18n'
import SetupStepper from './SetupStepper'
import type { ComponentProps } from 'react'
import type { InstallState, Prefs } from '../../lib/ipc'
import { within } from '../../testing/render'
import { useDom, expectAbsent, expectSame, openTab } from '../../testing/dom'
import { CFG, INFO, PREFS, STATES, ANSWERED } from '../../testing/fixtures'
import { trimmedForSave } from '../../lib/trim'
import { shortPath } from '../../domain/paths'
import { mediaBlock, readCss, rule } from '../../testing/css'
import { latestReply } from '../../testing/releases'

const { mount, mountApp, user } = useDom({ fakeTimers: true })

const noop = async () => {}
const UNANSWERED: Prefs = { ...PREFS, checkupdatesonlaunch: null }
const INSTALLED = { install: () => ({ exports_verified: 2 }) }
const LONG_DIR = 'C:\\Program Files (x86)\\Steam\\steamapps\\common\\Call of Duty Black Ops III'

const flowOf = (host: HTMLElement) => host.querySelector<HTMLElement>('.setup')!
const stepOf = (root: HTMLElement, id: string) => root.querySelector<HTMLElement>(`.setup-step[data-step="${id}"]`)!
const openSteps = (root: HTMLElement) => [...root.querySelectorAll<HTMLElement>('.setup-step')].filter((li) => li.querySelector('.setup-bd'))
const button = (root: HTMLElement, key: string) => within(root).getByRole<HTMLButtonElement>('button', { name: en[key as keyof typeof en] as string })
async function advance(root: HTMLElement, n: number) {
  for (let i = 0; i < n; i++) await user.click(button(root, 'setup.continue'))
}

type FlowProps = Omit<Partial<ComponentProps<typeof SetupStepper>>, 'prefs'> & { prefs?: Prefs }

function flow(state: InstallState, { prefs = UNANSWERED, dir = '/game', ...over }: FlowProps = {}) {
  return mount(
    <SetupStepper
      dir={dir}
      candidates={[]}
      state={state}
      prefs={prefs}
      cfg={CFG}
      edit={() => {}}
      trimField={() => {}}
      limits={INFO}
      lock={null}
      launchOption={null}
      proxy="dsound.dll"
      busy={null}
      onBrowse={noop}
      onChoose={noop}
      onInstall={noop}
      onAnswerUpdates={noop}
      onCopyPassword={noop}
      onCopyBuildReport={noop}
      onDone={noop}
      {...over}
    />,
  )
}

test('the flow is a centred column about 520px wide, its steps spaced by the list gap, none by a margin', () => {
  const root = flowOf(flow(STATES.notInstalled))
  expect(root.style.maxWidth).toBe('calc(32.5rem * var(--mantine-scale))')
  expect(root.style.marginInline).toBe('auto')
  const list = root.querySelector<HTMLElement>('ol')!
  expect(list.style.getPropertyValue('--stack-gap')).toBe('var(--mantine-spacing-sm)')
  for (const li of list.querySelectorAll<HTMLElement>(':scope > li')) expect(li.style.margin + li.style.marginBottom).toBe('')
})

test('three steps in order, each a heading, and only the first one open', () => {
  const host = flow(STATES.notInstalled)
  const names = [...host.querySelectorAll<HTMLElement>('.setup-step')].map((li) => li.dataset.step)
  expect(names).toEqual(['folder', 'settings', 'install'])
  for (const id of names) expect(within(stepOf(host, id!)).getAllByRole('heading', { name: new RegExp(en[('setup.step.' + id) as keyof typeof en] as string) }).length).toBe(1)
  expect(openSteps(host).map((li) => li.dataset.step)).toEqual(['folder'])
  expect(stepOf(host, 'folder').getAttribute('aria-current')).toBe('step')
  expect(stepOf(host, 'settings').hasAttribute('aria-current')).toBe(false)
})

test('a finished setup still opens on step 1 with Continue enabled, and only Continue moves on', async () => {
  const host = flow(STATES.full, { prefs: ANSWERED })
  expect(openSteps(host).map((li) => li.dataset.step)).toEqual(['folder'])
  expect(button(host, 'setup.continue').disabled).toBe(false)
  expect(stepOf(host, 'settings').dataset.status).toBe('todo')
  expect(stepOf(host, 'install').dataset.status).toBe('todo')
  await advance(host, 1)
  expect(openSteps(host).map((li) => li.dataset.step)).toEqual(['settings'])
  expect(stepOf(host, 'folder').dataset.status).toBe('done')
  expect(stepOf(host, 'install').dataset.status).toBe('todo')
  await advance(host, 1)
  expect(openSteps(host).map((li) => li.dataset.step)).toEqual(['install'])
  expect(stepOf(host, 'settings').dataset.status).toBe('done')
})

test('the title and the lead come first', () => {
  const host = flow(STATES.noFolder, { dir: null })
  expect(within(host).getByRole('heading', { name: en['setup.title'] }).tagName).toBe('H1')
  expect(host.textContent).toContain(en['setup.intro'])
})

test('Continue on the folder step is disabled until a game folder is adopted', () => {
  const none = flow(STATES.noFolder, { dir: null })
  expect(openSteps(none).map((li) => li.dataset.step)).toEqual(['folder'])
  expect(button(none, 'setup.continue').disabled).toBe(true)
  expect(stepOf(none, 'folder').textContent).toContain(en['protection.actionBrowse'])

  const wrong = flow(STATES.notGameDir)
  expect(button(wrong, 'setup.continue').disabled).toBe(true)
  expect(stepOf(wrong, 'folder').textContent).toContain(en['state.notGameDir'])
})

test('with no game folder the folder step says where Steam keeps games and offers Browse and Quit', async () => {
  let quits = 0
  const host = flow(STATES.noFolder, {
    dir: null,
    onQuit: () => {
      quits++
    },
  })
  const step = stepOf(host, 'folder')
  const note = within(step).getByRole('note')
  expect(note.textContent).toContain(en['setup.findTitle'])
  expect(note.textContent).toContain(en['setup.findSteam'])
  expect(en['setup.findSteam']).toContain('Manage > Browse local files')
  within(step).getByRole('button', { name: en['action.browse'] })
  const actions = [...step.querySelectorAll<HTMLButtonElement>('.setup-actions button')].map((b) => [b.textContent, b.disabled])
  expect(actions).toEqual([
    [en['setup.quit'], false],
    [en['setup.continue'], true],
  ])
  await user.click(button(step, 'setup.quit'))
  expect(quits).toBe(1)
})

test('a chosen folder that is not the game keeps the Steam note and Quit', () => {
  const step = stepOf(flow(STATES.notGameDir, { onQuit: noop }), 'folder')
  within(step).getByRole('note')
  button(step, 'setup.quit')
})

test('once a game folder is found the note and Quit go', () => {
  const step = stepOf(flow(STATES.notInstalled, { onQuit: noop }), 'folder')
  expectAbsent(within(step).queryByRole('note'))
  expectAbsent(within(step).queryByRole('button', { name: en['setup.quit'] }))
})

test('Continue opens the next step, and Back reopens the previous one', async () => {
  const host = flow(STATES.notInstalled, { prefs: { ...PREFS, checkupdatesonlaunch: true } })
  expect(openSteps(host).map((li) => li.dataset.step)).toEqual(['folder'])
  await advance(host, 2)
  expect(openSteps(host).map((li) => li.dataset.step)).toEqual(['install'])
  await user.click(button(host, 'setup.back'))
  expect(openSteps(host).map((li) => li.dataset.step)).toEqual(['settings'])
  await user.click(button(host, 'setup.back'))
  expect(openSteps(host).map((li) => li.dataset.step)).toEqual(['folder'])
  expectAbsent(within(host).queryByRole('button', { name: en['setup.back'] }))
  await user.click(button(host, 'setup.continue'))
  expect(openSteps(host).map((li) => li.dataset.step)).toEqual(['settings'])
})

test('moving to a step puts focus on its heading, so a keyboard user is not dropped to the page', async () => {
  const host = flow(STATES.full)
  await advance(host, 1)
  expectSame(host.ownerDocument.activeElement, stepOf(host, 'settings').querySelector('h2'))
})

test('a finished folder step folds to a tick and the folder, cut in the middle, once continued past', async () => {
  const host = flow(STATES.full, { dir: LONG_DIR })
  await advance(host, 1)
  const folder = stepOf(host, 'folder')
  expectAbsent(folder.querySelector('.setup-bd'))
  expect(folder.dataset.status).toBe('done')
  expect(folder.querySelector('.setup-num svg')).not.toBeNull()
  const sum = folder.querySelector<HTMLElement>('.setup-sum')!
  expect(sum.textContent).toBe(shortPath(LONG_DIR))
  expect(sum.textContent).toContain('\u2026')
  expect(sum.getAttribute('title')).toBe(LONG_DIR)
  expect(within(folder).getByRole('heading').textContent).toContain(en['setup.stepDone'])
})

test('a step not reached yet shows its number and no tick', () => {
  const host = flow(STATES.noFolder, { dir: null })
  const install = stepOf(host, 'install')
  expect(install.dataset.status).toBe('todo')
  expect(install.querySelector<HTMLElement>('.setup-num')!.textContent).toBe('3')
  expect(install.textContent).not.toContain(en['setup.stepDone'])
})

test('the settings step holds the name, the password with Show, Generate and Copy, the lobby switches and the update switch', async () => {
  const host = flow(STATES.full)
  await advance(host, 1)
  const body = stepOf(host, 'settings')
  within(body).getByRole('textbox', { name: en['online.playerName'] })
  expect(body.querySelector('input[type=password]')).not.toBeNull()
  for (const k of ['action.show', 'action.generate', 'action.copy']) within(body).getByRole('button', { name: en[k as keyof typeof en] as string })
  for (const k of ['online.friendsOnly', 'online.privacyMode', 'setup.checkUpdates']) within(body).getByRole('switch', { name: en[k as keyof typeof en] as string })
  expect(within(body).getByRole<HTMLInputElement>('switch', { name: en['setup.checkUpdates'] }).checked).toBe(false)
  expect(button(body, 'setup.continue').disabled).toBe(false)
})

test('the settings step shows no idle counters or hints, so all three steps fit a short window', async () => {
  const host = flow(STATES.full)
  await advance(host, 1)
  const body = stepOf(host, 'settings')
  for (const name of [en['online.playerName'], en['online.password']]) {
    expect(within(body).getByLabelText(name).hasAttribute('aria-describedby')).toBe(false)
  }
  expect(body.textContent).not.toContain(en['online.passwordHint'])
})

test('Continue on the settings step hands over the update choice as a boolean', async () => {
  const seen: boolean[] = []
  const host = flow(STATES.full, {
    onAnswerUpdates: (on) => {
      seen.push(on)
    },
  })
  await advance(host, 2)
  await user.click(button(host, 'setup.back'))
  await user.click(within(host).getByRole('switch', { name: en['setup.checkUpdates'] }))
  await user.click(button(host, 'setup.continue'))
  expect(seen).toEqual([false, true])
})

test('the settings step says why it is locked and locks its fields', async () => {
  const host = flow(STATES.full, { lock: 'Locked for a reason.' })
  await advance(host, 1)
  expect(stepOf(host, 'settings').textContent).toContain('Locked for a reason.')
  expect(within(host).getByRole<HTMLInputElement>('textbox', { name: en['online.playerName'] }).disabled).toBe(true)
  expect(within(host).getByLabelText<HTMLInputElement>(en['online.password']).disabled).toBe(true)
  expect(button(host, 'action.generate').disabled).toBe(true)
  const off = (name: string) => within(host).getByRole<HTMLInputElement>('switch', { name }).disabled
  expect([t('online.friendsOnly'), t('online.privacyMode'), t('setup.checkUpdates')].map(off)).toEqual([true, true, false])
})

async function atInstall(host: HTMLElement) {
  await advance(host, 2)
  return host
}

test('the install step says what it copies, then that it is done, with the matching button', async () => {
  const before = stepOf(await atInstall(flow(STATES.notInstalled, { prefs: ANSWERED })), 'install')
  expect(before.textContent).toContain(en['setup.installTodo'])
  expect(within(before).getByRole('button', { name: en['install.installPatch'] }).dataset.variant).toBe('filled')

  const after = stepOf(await atInstall(flow(STATES.full, { prefs: ANSWERED })), 'install')
  expect(after.textContent).toContain(en['setup.installDone'])
  expect(after.textContent).not.toContain(en['setup.installTodo'])
  expect(within(after).getByRole('button', { name: en['install.reinstall'] }).dataset.variant).toBe('default')
  expect(within(after).getByRole('button', { name: en['setup.done'] }).dataset.variant).toBe('filled')
})

test('Done is never disabled, so a user who does not install can still leave', async () => {
  let left = 0
  const host = await atInstall(
    flow(STATES.notInstalled, {
      prefs: ANSWERED,
      onDone: () => {
        left++
      },
    }),
  )
  const done = button(host, 'setup.done')
  expect(done.disabled).toBe(false)
  await user.click(done)
  expect(left).toBe(1)
})

test('a foreign dsound.dll is named in the install step', async () => {
  const host = await atInstall(flow(STATES.foreign, { prefs: ANSWERED }))
  expect(stepOf(host, 'install').textContent).toContain(en['protection.foreignBlocked'])
  const note = host.querySelector<HTMLElement>('.setup-note')!.textContent
  expect(note).toContain(en['setup.moveAside'])
  expect(note).not.toMatch(/reinstall|repair/i)
  button(host, 'install.installPatch')
})

test('on Linux the install step shows the launch option once the files are in', async () => {
  const opt = 'WINEDLLOVERRIDES="dsound=n,b" %command%'
  expect(stepOf(await atInstall(flow(STATES.full, { prefs: ANSWERED, launchOption: opt })), 'install').textContent).toContain(en['install.launchOption'])
  expect(stepOf(await atInstall(flow(STATES.notInstalled, { prefs: ANSWERED, launchOption: opt })), 'install').textContent).not.toContain(en['install.launchOption'])
})

test('an unsupported build is shown above the steps, never as a gate', () => {
  const host = flow(STATES.unsupported)
  const warn = host.querySelector<HTMLElement>('.build-warn')!
  expect(warn).not.toBeNull()
  expect(warn.closest('.setup')).not.toBeNull()
  expectAbsent(warn.closest('.setup-step'))
})

test('a supported build is noted quietly in the folder step', async () => {
  const host = flow({ ...STATES.full, game_build: { ...STATES.unsupported.game_build, supported: true } })
  expectAbsent(host.querySelector('.build-warn'))
  expect(stepOf(host, 'folder').textContent).toContain(en['build.supported'])
})

test('with no folder the window is the setup flow, with no tabs, and the footer stays', async () => {
  const { host } = await mountApp({ setup: 'auto', state: STATES.noFolder, located: null })
  expect(flowOf(host)).not.toBeNull()
  expectAbsent(host.querySelector('[role=tablist]'))
  expect(host.querySelector('.footbar')).not.toBeNull()
  expect(openSteps(flowOf(host)).map((li) => li.dataset.step)).toEqual(['folder'])
  expect(host.querySelectorAll('main').length).toBe(1)
  expect([...host.querySelectorAll<HTMLElement>('h1')].map((h) => h.closest('main') !== null)).toEqual([true])
})

test('Quit in the setup flow closes the app', async () => {
  const { host, backend: fake } = await mountApp({ setup: 'auto', state: STATES.noFolder, located: null, overrides: { 'plugin:process|exit': () => null } })
  await user.click(button(flowOf(host), 'setup.quit'))
  expect(fake.callsOf('plugin:process|exit')).toEqual([{ code: 0 }])
})

test('a full install with an answered update choice shows no setup', async () => {
  const { host } = await mountApp({ setup: 'auto', state: STATES.full, prefs: ANSWERED })
  expectAbsent(flowOf(host))
  expect(host.querySelector('[role=tablist]')).not.toBeNull()
})

test('an unanswered update choice opens setup on step 1, not on the settings step', async () => {
  const { host } = await mountApp({ setup: 'auto', state: STATES.full, prefs: UNANSWERED })
  expect(openSteps(flowOf(host)).map((li) => li.dataset.step)).toEqual(['folder'])
})

test('the update switch is saved to the preferences as true or false on Continue', async () => {
  const on = await mountApp({ setup: 'auto', state: STATES.full, prefs: UNANSWERED })
  await advance(flowOf(on.host), 1)
  await user.click(within(flowOf(on.host)).getByRole('switch', { name: en['setup.checkUpdates'] }))
  await user.click(button(flowOf(on.host), 'setup.continue'))
  expect(on.backend.prefSaves.at(-1)!.checkupdatesonlaunch).toBe(true)
})

test('left alone, the update switch is saved as an explicit false', async () => {
  const { host, backend: fake } = await mountApp({ setup: 'auto', state: STATES.full, prefs: UNANSWERED })
  await advance(flowOf(host), 2)
  expect(fake.prefSaves.at(-1)!.checkupdatesonlaunch).toBe(false)
  expect(openSteps(flowOf(host)).map((li) => li.dataset.step)).toEqual(['install'])
})

test('Install hands over the settings typed in step 2: the conf is written first, then the files', async () => {
  const { host, backend: fake } = await mountApp({ setup: 'auto', state: STATES.notInstalled, prefs: UNANSWERED, overrides: INSTALLED })
  const wiz = flowOf(host)
  await advance(wiz, 1)
  const name = within(wiz).getByRole('textbox', { name: en['online.playerName'] })
  await user.clear(name)
  await user.type(name, 'Alice')
  await user.click(button(wiz, 'setup.continue'))
  await user.click(button(wiz, 'install.installPatch'))
  expect(
    fake.calls
      .map((c) => c.cmd)
      .filter((c) => c === 'save_config' || c === 'install')
      .at(-1),
  ).toBe('install')
  expect(fake.saves.at(-1)!.cfg).toEqual(trimmedForSave({ ...CFG, playername: 'Alice' }))
})

test('on Linux the launch option appears in the open install step once Install succeeds', async () => {
  let installed = false
  const overrides = {
    install: () => {
      installed = true
      return { exports_verified: 2 }
    },
    install_state: () => (installed ? STATES.full : STATES.notInstalled),
  }
  const { host } = await mountApp({ setup: 'auto', state: STATES.notInstalled, prefs: ANSWERED, launchOption: 'WINEDLLOVERRIDES', overrides })
  await advance(flowOf(host), 2)
  await user.click(button(flowOf(host), 'install.installPatch'))
  const step = stepOf(flowOf(host), 'install')
  expect(step.textContent).toContain(en['setup.installDone'])
  within(step).getByRole('textbox', { name: en['install.launchOption'] })
  for (const el of [step, ...step.querySelectorAll<HTMLElement>('.setup-fold, .setup-fold > *')]) expect(el.style.height).toBe('')
})

test('the step opens with CSS rows, never a fixed height or a wait for transitionend', async () => {
  const css = await readCss('styles/motion.css')
  expect(rule(css, '.setup-fold')).toMatch(/grid-template-rows:\s*1fr/)
  expect(css).not.toMatch(/(?<![\w-])(max-)?height\s*:/)
  expect(mediaBlock(css, '(prefers-reduced-motion: no-preference)')).toContain('.setup-fold')
})

test('Install with a conf already present writes no conf', async () => {
  const { host, backend: fake } = await mountApp({ setup: 'auto', state: STATES.proxyOnly, prefs: ANSWERED, overrides: INSTALLED })
  await advance(flowOf(host), 2)
  await user.click(button(flowOf(host), 'install.installPatch'))
  expect(fake.calls.map((c) => c.cmd).filter((c) => c === 'save_config' || c === 'install')).toEqual(['install'])
})

test('Done leaves setup for the Basic tab', async () => {
  const { host } = await mountApp({ setup: 'auto', state: STATES.notInstalled, prefs: ANSWERED })
  await advance(flowOf(host), 2)
  await user.click(button(flowOf(host), 'setup.done'))
  expectAbsent(flowOf(host))
  const basic = within(host).getByRole('tab', { name: en['tab.basic'] })
  expect(basic.getAttribute('aria-selected')).toBe('true')
  expectSame(host.ownerDocument.activeElement, basic)
})

test('Run setup again opens the flow from the Advanced tab, and Done lands on Basic', async () => {
  const { host } = await mountApp({ setup: 'auto', state: STATES.full, prefs: ANSWERED })
  await openTab(user, host, 'advanced')
  await user.click(within(host).getByRole('button', { name: en['install.runSetup'] }))
  const wiz = flowOf(host)
  expect(wiz).not.toBeNull()
  expect(openSteps(wiz).map((li) => li.dataset.step)).toEqual(['folder'])
  expectSame(host.ownerDocument.activeElement, stepOf(host, 'folder').querySelector('h2'))
  await advance(wiz, 2)
  await user.click(button(wiz, 'setup.done'))
  expectAbsent(flowOf(host))
  expect(within(host).getByRole('tab', { name: en['tab.basic'] }).getAttribute('aria-selected')).toBe('true')
})

test('a copy running as administrator does not open setup for unanswered preferences', async () => {
  const { host } = await mountApp({ setup: 'auto', state: STATES.full, prefs: UNANSWERED, info: { ...INFO, elevated: true } })
  expectAbsent(flowOf(host))
})

test('a failed preferences save is logged once and Done still leaves setup', async () => {
  const { host } = await mountApp({
    setup: 'auto',
    state: STATES.full,
    overrides: {
      save_prefs: () => {
        throw 'ACCESS_DENIED'
      },
    },
  })
  await advance(flowOf(host), 2)
  await user.click(button(flowOf(host), 'setup.done'))
  expectAbsent(flowOf(host))
  const errors = [...host.querySelectorAll<HTMLElement>('.log-line .log-text')].filter((el) => el.textContent.includes(en['error.ACCESS_DENIED']))
  expect(errors.length).toBe(1)
})

test('an unreadable preferences file still renders setup with the update switch', async () => {
  const { host } = await mountApp({
    setup: 'auto',
    state: STATES.full,
    overrides: {
      load_prefs: () => {
        throw 'IO_OTHER:5'
      },
    },
  })
  await advance(flowOf(host), 1)
  within(flowOf(host)).getByRole('switch', { name: en['setup.checkUpdates'] })
})

test('before the preferences load, the window shows no setup', async () => {
  const { host } = await mountApp({ setup: 'auto', state: STATES.noFolder, located: null, overrides: { load_prefs: () => new Promise(() => {}) } })
  expect(host.querySelector('.app')).not.toBeNull()
  expectAbsent(flowOf(host))
  expect(host.textContent).not.toContain(en['setup.step.folder'])
})

test('the update switch explains itself in a tip', async () => {
  const { host } = await mountApp({ setup: 'auto', state: STATES.full, prefs: UNANSWERED })
  await advance(flowOf(host), 1)
  await user.hover(within(flowOf(host)).getByRole('button', { name: t('info.more', { topic: en['setup.checkUpdates'] }) }))
  expect(flowOf(host).textContent).toContain(en['setup.updatesInfo'])
})

test('step 3 is reached only through two presses of Continue', async () => {
  const host = flow(STATES.full, { prefs: ANSWERED })
  await advance(host, 1)
  expect(openSteps(host).map((li) => li.dataset.step)).toEqual(['settings'])
  await advance(host, 1)
  expect(openSteps(host).map((li) => li.dataset.step)).toEqual(['install'])
})

test('no request to the release feed while setup is open, even when an earlier run stored yes', async () => {
  const real = globalThis.fetch
  let fetched = 0
  globalThis.fetch = (async () => {
    fetched++
    return latestReply('v9.9.9')
  }) as unknown as typeof fetch
  try {
    const { host } = await mountApp({
      setup: 'auto',
      state: STATES.noFolder,
      located: null,
      prefs: { ...PREFS, checkupdatesonlaunch: true },
      info: { ...INFO, update_repo: 'acme/proj' },
    })
    expect(flowOf(host)).not.toBeNull()
    expect(fetched).toBe(0)
  } finally {
    globalThis.fetch = real
  }
})
