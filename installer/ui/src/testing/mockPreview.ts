// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import * as ipc from '../lib/ipc'
import { fakeBackend, type DeepPartial, type FakeOptions, type Handler } from './fakeBackend'
import { INFO, PREFS, STATES } from './fixtures'

export const MOCK_MARKER = 'BO3P_MOCK_PREVIEW'

const LINUX_LAUNCH_OPTION = 'WINEDLLOVERRIDES="dsound=n,b" %command%'
const CONFIRMED_SESSION = (): ipc.LastSessionReport => {
  const now = Math.floor(Date.now() / 1000)
  return {
    session: { kind: 'checked', at: null, counted: 115, off: 0, not_active_count: 0, not_active: [], online_refused: false, rows_missing: false },
    beta_activity: [],
    activity_counted: true,
    log_modified_secs: now - 3600,
    installed_secs: now - 7200,
    launch_option_confirmed: true,
    last_start: { outcome: 'active', secs: now - 5400 },
  }
}
const LOCKED_BETAS: ipc.BetaState[] = [
  { id: 'NET-042', mode: 'observe', from: 'default', locked: false, counts: 'blocks' },
  { id: 'STEAM-034', mode: 'enforce', from: 'id', locked: false, counts: 'blocks' },
  { id: 'STEAM-027', mode: 'off', from: 'id', locked: true, counts: 'blocks' },
]
const WRITING_COMMANDS = ['save_config', 'install', 'uninstall', 'save_prefs', 'clear_mod_answer', 'clear_mod_answers', 'set_beta_choice']

export function previewOptionsFromSearch(search: string) {
  const params = new URLSearchParams(search)
  const asked = params.get('fixture')
  const fixture = (asked !== null && Object.hasOwn(STATES, asked) ? asked : 'full') as keyof typeof STATES
  const opts: FakeOptions & { state: ipc.InstallState; lastSession: DeepPartial<ipc.LastSessionReport>; prefs: ipc.Prefs } = {
    state: STATES[fixture],
    launchOption: params.get('linux') === '1' ? LINUX_LAUNCH_OPTION : null,
    located: params.get('located') === 'none' || fixture === 'noFolder' ? null : '/game',
    prefs: params.get('firstrun') === '1' ? { ...PREFS } : { ...PREFS, checkupdatesonlaunch: false },
    lastSession: CONFIRMED_SESSION(),
  }
  if (params.get('candidates') === '2') opts.candidates = ['/game', '/other/game']
  if (params.get('stale') === '1') opts.state = { ...opts.state, patch_matches_payload: false, dsound_matches_payload: false }
  if (params.get('session') === 'none')
    opts.lastSession = { session: { kind: 'no_log' }, beta_activity: [], activity_counted: true, launch_option_confirmed: false, last_start: null }
  const start = params.get('start')
  if (start) opts.lastSession = { ...opts.lastSession, session: { kind: 'no_log' }, last_start: { outcome: start as ipc.StartOutcome, secs: Math.floor(Date.now() / 1000) - 600 } }
  if (params.get('activity') === '1')
    opts.lastSession.beta_activity = [
      { id: 'NET-042', blocked: 0, would: 2, recorded: 0 },
      { id: 'STEAM-035', blocked: 0, would: 0, recorded: 3 },
    ]
  if (params.get('autolaunch') === '1') opts.prefs = { ...opts.prefs, autolaunchgame: true }
  if (params.get('mods') === '1') {
    opts.modAnswers = [
      { sha256: 'ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad', answer: 'allow', name: 'T7Overcharged.dll' },
      { sha256: 'e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855', answer: 'deny', name: 'overlay64.dll' },
    ]
    opts.modAnswersModified = Math.floor(Date.now() / 1000) - 600
  }
  if (params.get('crashes') === '1') {
    const at = Math.floor(Date.now() / 1000)
    const none = { version: null, code: null, exception: null, module: null, culprit: null, script: null, script_message: null, panic: null, fired: null }
    opts.crashLog = {
      more: false,
      entries: [
        { ...none, time_secs: at - 3600, version: '0.9.0', code: 'C0000005', exception: 'access violation', module: 'BlackOps3.exe+0x1234567', culprit: 'overlay64.dll+0x4a2c' },
        { ...none, time_secs: at - 86400 * 2, version: '0.9.0', script: 'Client', script_message: 'Invalid opcode 0x12' },
      ],
    }
  }
  if (params.get('update') === '1') opts.info = { ...INFO, update_repo: 'example/preview' }
  const overrides: Record<string, Handler> = {}
  if (params.get('labs') === 'locked') overrides.beta_states = () => LOCKED_BETAS
  if (params.get('logtail') === '1') {
    overrides.read_log_tail = ({ target }) => Array.from({ length: 12 }, (_, i) => `[${target}] preview log line ${i + 1}`).join('\n') + '\n'
  }
  const update = params.get('gameupdate')
  if (update === 'unsupported' || update === 'unreadable') {
    let now: ipc.InstallState = opts.state
    overrides.install_state = () => now
    overrides.launch_game = () => {
      now = STATES[update]
      throw update === 'unsupported' ? 'GAME_VERSION_UNSUPPORTED' : 'GAME_VERSION_UNREADABLE'
    }
  }
  if (Object.keys(overrides).length) opts.overrides = overrides
  if (params.get('errors') === '1') {
    const denied = (): never => {
      throw 'ACCESS_DENIED'
    }
    opts.overrides = { ...opts.overrides, ...Object.fromEntries(WRITING_COMMANDS.map((cmd) => [cmd, denied])) }
  }
  return { fixture, opts }
}

const SUCCESS_HANDLERS: Record<string, Handler> = {
  install: () => ({ exports_verified: 2 }),
  uninstall: () => ({}),
  launch_game: () => null,
  clear_mod_answers: () => null,
  clear_mod_answer: () => true,
  set_beta_choice: () => true,
  open_release_page: ({ tag }) => {
    console.info('preview: would open the release page of', tag)
    return null
  },
  open_target: ({ target }) => {
    console.info('preview: would open', target)
    return null
  },
  read_log_tail: ({ target }) => `preview log tail for ${target}\n`,
  elevate: () => false,
  licence_texts: () => ({
    license: 'Sample licence text for the preview.',
    notice: 'Sample notice text for the preview.',
    third_party: 'Sample third-party list for the preview.',
  }),
}

export function installMock(search: string) {
  const { fixture, opts } = previewOptionsFromSearch(search)
  const backend = fakeBackend({
    ...opts,
    picked: '/game',
    plugins: true,
    overrides: { ...SUCCESS_HANDLERS, ...opts.overrides },
  })
  ipc.setDialogApi({ confirm: async () => true, open: async () => '/game' } as ipc.DialogApi)
  Object.assign(globalThis, { __BO3P_PREVIEW__: MOCK_MARKER })
  return { fixture, backend }
}
