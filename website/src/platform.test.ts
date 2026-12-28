// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { expect, test } from 'bun:test'
import { canInstall, platformOf, startingWith } from './platform'

test('only desktop Linux is offered the Linux download first', () => {
  expect(platformOf('Mozilla/5.0 (X11; Linux x86_64; rv:140.0) Gecko/20100101 Firefox/140.0')).toBe('linux')
  expect(platformOf('Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36')).toBe('windows')
  expect(platformOf('Mozilla/5.0 (Linux; Android 15; Pixel 9) AppleWebKit/537.36')).toBe('windows')
  expect(platformOf('Mozilla/5.0 (X11; CrOS x86_64 14541.0.0) AppleWebKit/537.36')).toBe('windows')
  expect(platformOf('Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)')).toBe('windows')
  expect(platformOf('')).toBe('windows')
})

test('a Steam Deck is told apart from other Linux systems', () => {
  expect(platformOf('Mozilla/5.0 (X11; Linux x86_64; Steam Deck) AppleWebKit/537.36')).toBe('deck')
  expect(platformOf('Mozilla/5.0 (X11; Linux x86_64; SteamOS) Gecko/20100101 Firefox/140.0')).toBe('deck')
  expect(platformOf('Mozilla/5.0 (X11; Linux x86_64; Valve Steam GameOverlay/1700000000) AppleWebKit/537.36')).toBe('linux')
})

test('systems that cannot run the game are not offered an installer', () => {
  expect(canInstall('Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36')).toBe(true)
  expect(canInstall('Mozilla/5.0 (X11; Linux x86_64; rv:140.0) Gecko/20100101 Firefox/140.0')).toBe(true)
  expect(canInstall('Mozilla/5.0 (Linux; Android 15; Pixel 9) AppleWebKit/537.36')).toBe(false)
  expect(canInstall('Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X)')).toBe(false)
  expect(canInstall('Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)')).toBe(false)
  expect(canInstall('Mozilla/5.0 (X11; CrOS x86_64 14541.0.0) AppleWebKit/537.36')).toBe(false)
})

test('the detected system moves to the front and the rest keep their order', () => {
  expect(startingWith('windows')).toEqual(['windows', 'deck', 'linux'])
  expect(startingWith('linux')).toEqual(['linux', 'windows', 'deck'])
  expect(startingWith('deck')).toEqual(['deck', 'windows', 'linux'])
})
