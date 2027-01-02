// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect } from 'bun:test'
import { act, useState } from 'react'
import { fireEvent, within } from '../../testing/render'
import PlayerNameField from './PlayerNameField'
import PasswordField from './PasswordField'
import LobbyPrivacyFields from './LobbyPrivacyFields'
import LaunchOptionField from './LaunchOptionField'
import { t } from '../../i18n'
import { useDom, compose, expectAbsent, expectSame, field, describedTexts } from '../../testing/dom'
import { CFG, INFO, formOf } from '../../testing/fixtures'
import type { ComponentType } from 'react'
import type { PatchConfig } from '../../lib/ipc'
import type { SettingsForm } from './form'

const { mount, user } = useDom()

test('LobbyPrivacyFields forces Friends only on and disables it under privacy mode', () => {
  const host = mount(<LobbyPrivacyFields form={formOf({ cfg: { ...CFG, isfriendsonly: false, privacymode: true }, edit: () => {} })} />)
  const fo = within(host).getByRole<HTMLInputElement>('switch', { name: t('online.friendsOnly') })
  expect(fo.checked).toBe(true)
  expect(fo.disabled).toBe(true)
  expect(describedTexts(fo)).toEqual([t('online.friendsOnlyForced')])
  const privacy = within(host).getByRole<HTMLInputElement>('switch', { name: t('online.privacyMode') })
  expect(privacy.checked).toBe(true)
  const rows = [...host.querySelectorAll('.panel-row')]
  expect(rows).toHaveLength(2)
  expectSame(fo.closest('.panel-row'), rows[0])
  expectSame(privacy.closest('.panel-row'), rows[1])
})

test('LobbyPrivacyFields: Friends only follows the config and is editable without privacy mode', async () => {
  const edits: PatchConfig[] = []
  const host = mount(<LobbyPrivacyFields form={formOf({ cfg: { ...CFG, isfriendsonly: false, privacymode: false }, edit: (p) => edits.push(p) })} />)
  const fo = within(host).getByRole<HTMLInputElement>('switch', { name: t('online.friendsOnly') })
  expect(fo.checked).toBe(false)
  expect(fo.disabled).toBe(false)
  await user.click(fo)
  expect(edits).toEqual([{ isfriendsonly: true }])
})

test('LaunchOptionField renders nothing on Windows, and the option with a copy button on Linux', () => {
  expect(mount(<LaunchOptionField value={null} proxy="dsound.dll" />).innerHTML).toBe('')
  const host = mount(<LaunchOptionField value="WINEDLLOVERRIDES=dsound=n,b %command%" proxy="dsound.dll" />)
  expect(within(host).getByRole<HTMLInputElement>('textbox').value).toBe('WINEDLLOVERRIDES=dsound=n,b %command%')
  expect(within(host).getByRole('button', { name: t('action.copy') })).toBeTruthy()
})

test('LaunchOptionField explains the option with the proxy name it is given', async () => {
  const host = mount(<LaunchOptionField value="WINEDLLOVERRIDES=dsound=n,b %command%" proxy="proxy.dll" />)
  const tip = within(host).getByRole('button', { name: t('info.more', { topic: t('install.launchOption') }) })
  await user.hover(tip)
  expect(describedTexts(tip)).toEqual([expect.stringContaining('proxy.dll')])
})

test('PlayerNameField trims on a real focus-leave only', async () => {
  const trims: string[] = []
  const host = mount(
    <>
      <PlayerNameField form={formOf({ cfg: { ...CFG, playername: ' Bob ' }, trimField: (k) => trims.push(k) })} />
      <button>elsewhere</button>
    </>,
  )
  const name = field(host, t('online.playerName'))
  const doc = host.ownerDocument
  doc.hasFocus = () => false
  try {
    await act(async () => {
      fireEvent.focusOut(name, { relatedTarget: null })
    })
  } finally {
    Reflect.deleteProperty(doc, 'hasFocus')
  }
  expect(trims).toEqual([])
  await user.click(name)
  await user.click(within(host).getByRole('button', { name: 'elsewhere' }))
  expect(trims).toEqual(['playername'])
})

test('PasswordField does not trim when focus moves to its own Show button, and does when it leaves', async () => {
  const trims: string[] = []
  const host = mount(
    <>
      <PasswordField form={formOf({ cfg: { ...CFG, networkpassword: ' a b ' }, trimField: (k) => trims.push(k) })} />
      <button>elsewhere</button>
    </>,
  )
  const pw = field(host, t('online.password'))
  const show = within(host).getByRole('button', { name: t('action.show') })
  await user.click(pw)
  await user.tab()
  expectSame(host.ownerDocument.activeElement, show)
  expect(trims).toEqual([])
  await user.click(within(host).getByRole('button', { name: 'elsewhere' }))
  expect(trims).toEqual(['networkpassword'])
})

function Controlled({ Field: F, edits, max }: { Field: ComponentType<{ form: SettingsForm }>; edits: PatchConfig[]; max?: number }) {
  const [cfg, setCfg] = useState<PatchConfig>({ ...CFG, playername: '', networkpassword: '' })
  const edit = (p: PatchConfig) => {
    edits.push(p)
    setCfg((c) => ({ ...c, ...p }))
  }
  return <F form={formOf({ cfg, edit, limits: max === undefined ? null : { playername_max: max, password_max: max } })} />
}

test('the name field caps bytes and shows a counter', async () => {
  const edits: PatchConfig[] = []
  const host = mount(<Controlled Field={PlayerNameField} edits={edits} max={15} />)
  const name = field(host, t('online.playerName'))
  await user.clear(name)
  await user.click(name)
  await user.paste('abcdefghijklmnopq')
  expect(name.value).toBe('abcdefghijklmno')
  expect(edits.at(-1)).toEqual({ playername: 'abcdefghijklmno' })
  expect(describedTexts(name)).toEqual(['15/15'])
})

test('IME: no cut while composing; the cap applies at compositionend and value equals state', async () => {
  const edits: PatchConfig[] = []
  const host = mount(<Controlled Field={PlayerNameField} edits={edits} max={15} />)
  const name = field(host, t('online.playerName'))
  const A = '\u3042'
  await compose(name, A.repeat(6))
  expect(edits.some((e) => e.playername === A.repeat(6))).toBe(true)
  expect(edits.at(-1)?.playername).toBe(A.repeat(5))
  expect(name.value).toBe(A.repeat(5))
  expect(describedTexts(name)).toEqual(['15/15'])
})

test('the password field caps bytes and shows a counter', async () => {
  const edits: PatchConfig[] = []
  const host = mount(<Controlled Field={PasswordField} edits={edits} max={4} />)
  const pw = field(host, t('online.password'))
  await user.clear(pw)
  await user.click(pw)
  await user.paste('abcdef')
  expect(pw.value).toBe('abcd')
  expect(describedTexts(pw)).toEqual(['4/4'])
})

test('a disabled field disables its input, and the password field its Generate button too', () => {
  let host = mount(<PlayerNameField form={formOf({ cfg: CFG, limits: { playername_max: 15, password_max: 15 }, off: true })} />)
  expect(field(host, t('online.playerName')).disabled).toBe(true)
  host = mount(<PasswordField form={formOf({ cfg: CFG, limits: { playername_max: 15, password_max: 15 }, off: true })} />)
  expect(field(host, t('online.password')).disabled).toBe(true)
  expect(within(host).getByRole<HTMLButtonElement>('button', { name: t('action.generate') }).disabled).toBe(true)
})

test('without a max the field neither caps nor counts', async () => {
  const edits: PatchConfig[] = []
  const host = mount(<Controlled Field={PlayerNameField} edits={edits} />)
  const name = field(host, t('online.playerName'))
  await user.clear(name)
  await user.type(name, 'abcdefghijklmnopq')
  expect(name.value).toBe('abcdefghijklmnopq')
  expect(describedTexts(name)).toEqual([])
})

test('every switch and field is named by its row words alone, and the tip is never inside a label', async () => {
  const edits: PatchConfig[] = []
  const host = mount(
    <>
      <LobbyPrivacyFields form={formOf({ cfg: CFG, edit: (p) => edits.push(p) })} />
      <PlayerNameField form={formOf({ cfg: CFG })} />
      <PasswordField form={formOf({ cfg: CFG })} />
    </>,
  )
  for (const control of host.querySelectorAll('input')) {
    const labels = [...control.labels!]
    expect(labels.filter((label) => label.textContent !== '')).toHaveLength(1)
    for (const label of labels) expectAbsent(label.querySelector('.infotip-btn'))
  }
  for (const tip of host.querySelectorAll<HTMLElement>('.infotip-btn')) await user.click(tip)
  expect(edits).toEqual([])
})

test("the name tip says who sees the name and what an empty one becomes, naming core's default", async () => {
  const tip = t('online.playerNameInfo')
  expect(tip).toContain('other players')
  expect(tip).toContain(INFO.default_playername)
  expect(tip).not.toMatch(/empty to use your Steam name/i)
  const host = mount(<PlayerNameField form={formOf({ cfg: CFG })} />)
  await user.tab()
  expect(host.ownerDocument.body.textContent).toContain(tip)
})

test('the password buttons are Show, Generate and Copy in that order, none of them the main button', () => {
  const host = mount(<PasswordField form={formOf({ cfg: CFG })} />)
  const buttons = [...host.querySelectorAll<HTMLButtonElement>('button:not(.infotip-btn)')]
  expect(buttons.map((b) => b.getAttribute('aria-label') ?? b.textContent)).toEqual([t('action.show'), t('action.generate'), t('action.copy')])
  for (const b of buttons.slice(1)) expect(b.dataset.variant).toBe('default')
})

test('Show reveals the password and is renamed Hide, without aria-pressed; Generate reveals what it made', async () => {
  const edits: PatchConfig[] = []
  const host = mount(<Controlled Field={PasswordField} edits={edits} />)
  const pw = field(host, t('online.password'))
  const show = within(host).getByRole('button', { name: t('action.show') })
  expect(pw.type).toBe('password')
  expect(show.hasAttribute('aria-pressed')).toBe(false)
  await act(async () => {
    fireEvent.keyDown(show, { key: 'Enter' })
  })
  expect(pw.type).toBe('text')
  await act(async () => {
    fireEvent.keyDown(within(host).getByRole('button', { name: t('action.hide') }), { key: 'Enter' })
  })
  expect(pw.type).toBe('password')
  await user.click(within(host).getByRole('button', { name: t('action.generate') }))
  expect(pw.type).toBe('text')
  expect(edits.at(-1)?.networkpassword).toBe(pw.value)
  expect(pw.value).toHaveLength(32)
})

test('PasswordField says a short password is easy to guess, until it is long enough or empty', () => {
  const noteFor = (networkpassword: string) => describedTexts(field(mount(<PasswordField form={formOf({ cfg: { ...CFG, networkpassword } })} />), t('online.password')))
  expect(noteFor('1234567')).toContain(t('online.passwordShort'))
  for (const fine of ['', '12345678']) expect(noteFor(fine)).toEqual([t('online.passwordHint')])
})
