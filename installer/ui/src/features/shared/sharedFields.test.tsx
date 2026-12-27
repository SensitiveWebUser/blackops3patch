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
import { useDom, compose, expectAbsent, expectSame } from '../../testing/dom'
import { CFG, INFO } from '../../testing/fixtures'
import type { ComponentType } from 'react'
import type { PatchConfig } from '../../lib/ipc'

const { mount, user } = useDom()

const hintOf = (el: HTMLElement) => {
  const ids = el.getAttribute('aria-describedby')
  return ids
    ? ids
        .split(' ')
        .map((id) => el.ownerDocument.getElementById(id)!.textContent)
        .join(' ')
    : null
}

test('LobbyPrivacyFields forces Friends only on and disables it under privacy mode', () => {
  const host = mount(<LobbyPrivacyFields cfg={{ ...CFG, isfriendsonly: false, privacymode: true }} onEdit={() => {}} />)
  const fo = within(host).getByRole<HTMLInputElement>('switch', { name: t('online.friendsOnly') })
  expect(fo.checked).toBe(true)
  expect(fo.disabled).toBe(true)
  expect(hintOf(fo)).toBe(t('online.friendsOnlyForced'))
})

test('LobbyPrivacyFields: Friends only follows the config and is editable without privacy mode', async () => {
  const edits: PatchConfig[] = []
  const host = mount(<LobbyPrivacyFields cfg={{ ...CFG, isfriendsonly: false, privacymode: false }} onEdit={(p) => edits.push(p)} />)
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
  expect(host.ownerDocument.getElementById(tip.getAttribute('aria-describedby')!)!.textContent).toContain('proxy.dll')
})

test('PlayerNameField trims on a real focus-leave only', async () => {
  const trims: string[] = []
  const host = mount(
    <>
      <PlayerNameField cfg={{ ...CFG, playername: ' Bob ' }} onEdit={() => {}} onTrim={(k) => trims.push(k)} />
      <button>elsewhere</button>
    </>,
  )
  const name = within(host).getByLabelText<HTMLInputElement>(t('online.playerName'))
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
      <PasswordField cfg={{ ...CFG, networkpassword: ' a b ' }} onEdit={() => {}} onTrim={(k) => trims.push(k)} onCopy={async () => true} />
      <button>elsewhere</button>
    </>,
  )
  const pw = within(host).getByLabelText<HTMLInputElement>(t('online.password'))
  const show = within(host).getByRole('button', { name: t('action.show') })
  await user.click(pw)
  await user.tab()
  expectSame(host.ownerDocument.activeElement, show)
  expect(trims).toEqual([])
  await user.click(within(host).getByRole('button', { name: 'elsewhere' }))
  expect(trims).toEqual(['networkpassword'])
})

type FieldProps = { cfg: PatchConfig; onEdit: (p: PatchConfig) => void; onTrim: () => void; onCopy?: () => Promise<boolean>; max?: number; row?: boolean }

function Controlled({ Field: F, edits, ...props }: { Field: ComponentType<FieldProps>; edits: PatchConfig[]; max?: number; row?: boolean }) {
  const [cfg, setCfg] = useState<PatchConfig>({ ...CFG, playername: '', networkpassword: '' })
  return (
    <F
      cfg={cfg}
      onEdit={(p) => {
        edits.push(p)
        setCfg((c) => ({ ...c, ...p }))
      }}
      onTrim={() => {}}
      onCopy={async () => true}
      {...props}
    />
  )
}

test('the name field caps bytes and shows a counter', async () => {
  const edits: PatchConfig[] = []
  const host = mount(<Controlled Field={PlayerNameField} edits={edits} max={15} />)
  const name = within(host).getByLabelText<HTMLInputElement>(t('online.playerName'))
  await user.clear(name)
  await user.click(name)
  await user.paste('abcdefghijklmnopq')
  expect(name.value).toBe('abcdefghijklmno')
  expect(edits.at(-1)).toEqual({ playername: 'abcdefghijklmno' })
  expect(hintOf(name)).toBe('15/15')
})

test('IME: no cut while composing; the cap applies at compositionend and value equals state', async () => {
  const edits: PatchConfig[] = []
  const host = mount(<Controlled Field={PlayerNameField} edits={edits} max={15} />)
  const name = within(host).getByLabelText<HTMLInputElement>(t('online.playerName'))
  const A = '\u3042'
  await compose(name, A.repeat(6))
  expect(edits.some((e) => e.playername === A.repeat(6))).toBe(true)
  expect(edits.at(-1)?.playername).toBe(A.repeat(5))
  expect(name.value).toBe(A.repeat(5))
  expect(hintOf(name)).toBe('15/15')
})

test('the password field caps bytes and shows a counter', async () => {
  const edits: PatchConfig[] = []
  const host = mount(<Controlled Field={PasswordField} edits={edits} max={4} />)
  const pw = within(host).getByLabelText<HTMLInputElement>(t('online.password'))
  await user.clear(pw)
  await user.click(pw)
  await user.paste('abcdef')
  expect(pw.value).toBe('abcd')
  expect(hintOf(pw)).toBe('4/4')
})

test('a disabled field disables its input, and the password field its Generate button too', () => {
  let host = mount(<PlayerNameField cfg={CFG} onEdit={() => {}} onTrim={() => {}} max={15} disabled />)
  expect(within(host).getByLabelText<HTMLInputElement>(t('online.playerName')).disabled).toBe(true)
  host = mount(<PasswordField cfg={CFG} onEdit={() => {}} onTrim={() => {}} onCopy={async () => true} max={15} disabled />)
  expect(within(host).getByLabelText<HTMLInputElement>(t('online.password')).disabled).toBe(true)
  expect(within(host).getByRole<HTMLButtonElement>('button', { name: t('action.generate') }).disabled).toBe(true)
})

test('without a max the field neither caps nor counts', async () => {
  const edits: PatchConfig[] = []
  const host = mount(<Controlled Field={PlayerNameField} edits={edits} />)
  const name = within(host).getByLabelText<HTMLInputElement>(t('online.playerName'))
  await user.clear(name)
  await user.type(name, 'abcdefghijklmnopq')
  expect(name.value).toBe('abcdefghijklmnopq')
  expect(hintOf(name)).toBe(null)
})

test('outside a row the name counter stays hidden until the value nears the cap', async () => {
  const edits: PatchConfig[] = []
  const host = mount(<Controlled Field={PlayerNameField} edits={edits} max={15} />)
  const name = within(host).getByLabelText<HTMLInputElement>(t('online.playerName'))
  await user.clear(name)
  await user.type(name, 'abcdefghijk')
  expect(hintOf(name)).toBe(null)
  await user.clear(name)
  await user.type(name, 'abcdefghijkl')
  expect(hintOf(name)).toBe('12/15')
})

test('row: the name renders as a panel row whose counter describes the input and sits beside it', async () => {
  const edits: PatchConfig[] = []
  const host = mount(<Controlled Field={PlayerNameField} edits={edits} max={15} row />)
  const name = within(host).getByLabelText<HTMLInputElement>(t('online.playerName'))
  await user.clear(name)
  await user.type(name, 'abc')
  expect(hintOf(name)).toBe('3/15')
  expect(name.closest('.field-count')?.contains(host.ownerDocument.getElementById(name.getAttribute('aria-describedby')!))).toBe(true)
})

test('row: the password sentence is in the tip and the counter waits for the cap', async () => {
  const edits: PatchConfig[] = []
  const host = mount(<Controlled Field={PasswordField} edits={edits} max={10} row />)
  const pw = within(host).getByLabelText<HTMLInputElement>(t('online.password'))
  expect(pw.closest('.panel-row')).not.toBe(null)
  expect(hintOf(pw)).toBe(null)
  const tip = within(host).getByRole('button', { name: t('info.more', { topic: t('online.password') }) })
  await user.hover(tip)
  expect(host.ownerDocument.getElementById(tip.getAttribute('aria-describedby')!)!.textContent).toContain(t('online.passwordHint'))
  await user.clear(pw)
  await user.type(pw, 'abcdefgh')
  expect(hintOf(pw)).toBe('8/10')
})

test('row: Friends only and Privacy mode are switches named by their rows, the forced line describing the first', () => {
  const host = mount(<LobbyPrivacyFields cfg={{ ...CFG, privacymode: true }} onEdit={() => {}} row />)
  const rows = [...host.querySelectorAll<HTMLElement>('.panel-row')]
  expect(rows).toHaveLength(2)
  const fo = within(host).getByRole<HTMLInputElement>('switch', { name: t('online.friendsOnly') })
  expectSame(fo.closest('.panel-row'), rows[0])
  expect(hintOf(fo)).toBe(t('online.friendsOnlyForced'))
  expectSame(
    within(host)
      .getByRole('switch', { name: t('online.privacyMode') })
      .closest('.panel-row'),
    rows[1],
  )
})

test('every switch and field has exactly one <label>, and the tip is never inside it', async () => {
  const edits: PatchConfig[] = []
  const host = mount(
    <>
      <LobbyPrivacyFields cfg={CFG} onEdit={(p) => edits.push(p)} row />
      <LobbyPrivacyFields cfg={CFG} onEdit={(p) => edits.push(p)} />
      <PlayerNameField cfg={CFG} onEdit={() => {}} onTrim={() => {}} row />
      <PasswordField cfg={CFG} onEdit={() => {}} onTrim={() => {}} onCopy={async () => true} />
    </>,
  )
  for (const control of host.querySelectorAll('input')) {
    const labels = new Set(control.labels)
    expect(labels.size).toBe(1)
    for (const label of labels) expectAbsent(label.querySelector('.infotip-btn'))
  }
  for (const tip of host.querySelectorAll<HTMLElement>('.infotip-btn')) await user.click(tip)
  expect(edits).toEqual([])
})

test('the name field explains itself in a tip, in every presentation', () => {
  for (const props of [{}, { row: true }]) {
    const host = mount(<PlayerNameField cfg={CFG} onEdit={() => {}} onTrim={() => {}} {...props} />)
    expect(within(host).getByRole('button', { name: t('info.more', { topic: t('online.playerName') }) })).toBeTruthy()
  }
})

test("the name tip says who sees the name and what an empty one becomes, naming core's default", async () => {
  const tip = t('online.playerNameInfo')
  expect(tip).toContain('other players')
  expect(tip).toContain(INFO.default_playername)
  expect(tip).not.toMatch(/empty to use your Steam name/i)
  const host = mount(<PlayerNameField cfg={CFG} onEdit={() => {}} onTrim={() => {}} />)
  await user.tab()
  expect(host.ownerDocument.body.textContent).toContain(tip)
})

test('the Show, Generate and Copy order and look are the same in the setup flow', () => {
  const host = mount(<PasswordField cfg={CFG} onEdit={() => {}} onTrim={() => {}} onCopy={async () => true} />)
  const buttons = [...host.querySelectorAll<HTMLButtonElement>('button:not(.infotip-btn)')]
  expect(buttons.map((b) => b.getAttribute('aria-label') ?? b.textContent)).toEqual([t('action.show'), t('action.generate'), t('action.copy')])
  for (const b of buttons.slice(1)) expect(b.dataset.variant).toBe('default')
})

test('Show reveals the password and is renamed Hide, without aria-pressed; Generate reveals what it made', async () => {
  const edits: PatchConfig[] = []
  const host = mount(<Controlled Field={PasswordField} edits={edits} max={15} />)
  const pw = within(host).getByLabelText<HTMLInputElement>(t('online.password'))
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
  expect(pw.value).toHaveLength(15)
})

test('PasswordField says a short password is easy to guess, until it is long enough or empty', () => {
  const noteFor = (networkpassword: string) =>
    hintOf(within(mount(<PasswordField cfg={{ ...CFG, networkpassword }} onEdit={() => {}} onTrim={() => {}} max={200} />)).getByLabelText<HTMLInputElement>(t('online.password')))
  expect(noteFor('1234567')).toContain(t('online.passwordShort'))
  for (const fine of ['', '12345678']) expect(noteFor(fine) ?? '').not.toContain(t('online.passwordShort'))
})
