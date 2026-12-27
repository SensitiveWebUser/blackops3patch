// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect, afterEach } from 'bun:test'
import { clearMocks } from '@tauri-apps/api/mocks'
import * as ipc from '../lib/ipc'
import en from '../i18n/en'
import { useDom } from './dom'
import { PREFS, STATES, ANSWERED } from './fixtures'
import { MOCK_MARKER, installMock, previewOptionsFromSearch } from './mockPreview'
import { noPreviewBackend } from '../../vite.config'

useDom()
afterEach(() => clearMocks())

test('the fixture parameter takes a STATES name and falls back to full', () => {
  expect(previewOptionsFromSearch('?fixture=foreign').fixture).toBe('foreign')
  expect(previewOptionsFromSearch('').fixture).toBe('full')
  expect(previewOptionsFromSearch('?fixture=nope').fixture).toBe('full')
  expect(previewOptionsFromSearch('?fixture=__proto__').fixture).toBe('full')
  expect(previewOptionsFromSearch('?fixture=foreign').opts.state).toBe(STATES.foreign)
})

test('linux, errors and located are independent switches', () => {
  expect(previewOptionsFromSearch('?fixture=full').opts.launchOption).toBe(null)
  expect(previewOptionsFromSearch('?fixture=full&linux=1').opts.launchOption).toContain('dsound=n,b')
  expect(previewOptionsFromSearch('?located=none').opts.located).toBe(null)
  expect(previewOptionsFromSearch('?errors=1').opts.overrides!.install).toBeInstanceOf(Function)
  expect(() => previewOptionsFromSearch('?errors=1').opts.overrides?.clear_mod_answers?.({})).toThrow()
  expect(() => previewOptionsFromSearch('?errors=1').opts.overrides?.set_beta_choice?.({})).toThrow()
  expect(previewOptionsFromSearch('').opts.overrides ?? {}).toEqual({})
})

test('noFolder renders with no located folder, and prefs default to a finished first run', () => {
  expect(previewOptionsFromSearch('?fixture=noFolder').opts.located).toBe(null)
  expect(previewOptionsFromSearch('?fixture=full').opts.located).toBe('/game')
  expect(previewOptionsFromSearch('').opts.prefs).toEqual(ANSWERED)
  expect(previewOptionsFromSearch('?firstrun=1').opts.prefs).toEqual(PREFS)
})

test('the preview answers last_session with a confirmed session, so Linux shows green', () => {
  const r = previewOptionsFromSearch('?linux=1').opts.lastSession
  expect(r.launch_option_confirmed).toBe(true)
  expect(r.session?.kind).toBe('checked')
  expect(r.log_modified_secs).toBeGreaterThan(r.installed_secs!)
})

test('the screenshot switches each set one fake-backend option', async () => {
  expect(previewOptionsFromSearch('?candidates=2').opts.candidates).toHaveLength(2)
  expect(previewOptionsFromSearch('').opts.candidates).toBeUndefined()
  expect(previewOptionsFromSearch('?stale=1').opts.state.patch_matches_payload).toBe(false)
  expect(STATES.full.patch_matches_payload).toBe(null)
  expect(previewOptionsFromSearch('?session=none').opts.lastSession.launch_option_confirmed).toBe(false)
  expect(previewOptionsFromSearch('?autolaunch=1').opts.prefs.autolaunchgame).toBe(true)
  expect(previewOptionsFromSearch('?mods=1').opts.modAnswersModified).toBeGreaterThan(0)
  expect(previewOptionsFromSearch('?mods=1').opts.modAnswers!.map((m) => m.answer)).toEqual(['allow', 'deny'])
  expect(previewOptionsFromSearch('?update=1').opts.info!.update_repo).toBeTruthy()
  expect(previewOptionsFromSearch('').opts.info).toBeUndefined()
  expect((previewOptionsFromSearch('?labs=locked').opts.overrides?.beta_states?.({}) as ipc.BetaState[]).some((b) => b.locked)).toBe(true)
  expect(previewOptionsFromSearch('?activity=1').opts.lastSession.beta_activity!.some((a) => a!.would! > 0)).toBe(true)
  expect(previewOptionsFromSearch('').opts.lastSession.beta_activity).toEqual([])
  expect(String(previewOptionsFromSearch('?logtail=1').opts.overrides?.read_log_tail?.({ target: 'trace' })).split('\n').length).toBeGreaterThan(5)
  expect(() => previewOptionsFromSearch('?logtail=1&errors=1').opts.overrides?.install?.({})).toThrow()
  installMock('?candidates=2')
  expect(await ipc.locateGames()).toHaveLength(2)
})

test('installMock routes ipc calls to the fake backend', async () => {
  installMock('?fixture=full&linux=1')
  expect(await ipc.linuxLaunchOption()).toContain('dsound=n,b')
  expect(await ipc.installState('/game')).toEqual(STATES.full)
  installMock('?located=none')
  expect(await ipc.locateGames()).toEqual([])
})

test('in the preview every confirm is accepted and a folder pick gives /game', async () => {
  installMock('?fixture=full')
  expect(await ipc.confirmUser('Sure?', { title: 'T' })).toBe(true)
  expect(await ipc.pickFolder('Pick')).toBe('/game')
})

test('writes and the licence texts succeed without errors=1', async () => {
  installMock('?fixture=full')
  expect<unknown>(await ipc.install('/game')).toEqual({ exports_verified: 2 })
  expect<unknown>(await ipc.uninstall('/game')).toEqual({})
  expect(await ipc.clearModAnswer('/game', 'abc')).toBe(true)
  expect(Object.keys(await ipc.licenceTexts())).toEqual(['license', 'notice', 'third_party'])
})

test('errors=1 makes a write fail with a code errorText knows', async () => {
  installMock('?fixture=full&errors=1')
  const err = await ipc.install('/game').then(
    () => null,
    (e) => e,
  )
  expect(ipc.errorText(err)).toBe(en['error.ACCESS_DENIED'])
})

test('gameupdate changes the game under an open tool, noticed at Play', async () => {
  installMock('?gameupdate=unsupported')
  expect(await ipc.installState('/game')).toEqual(STATES.full)
  expect(
    await ipc.launchGame('/game').then(
      () => null,
      (e) => e,
    ),
  ).toBe('GAME_VERSION_UNSUPPORTED')
  expect(await ipc.installState('/game')).toEqual(STATES.unsupported)
})

test('a release build that contains the preview backend fails, a preview build does not', () => {
  const bundle = (code: string) => ({ 'index.js': { type: 'chunk' as const, code }, 'index.css': { type: 'asset' as const } })
  expect(() => noPreviewBackend.generateBundle({}, bundle(`x("${MOCK_MARKER}")`))).toThrow('index.js contains the preview backend')
  expect(() => noPreviewBackend.generateBundle({}, bundle('x()'))).not.toThrow()
  expect(noPreviewBackend.apply({}, { command: 'build', mode: 'production' })).toBe(true)
  expect(noPreviewBackend.apply({}, { command: 'build', mode: 'mock' })).toBe(false)
})
