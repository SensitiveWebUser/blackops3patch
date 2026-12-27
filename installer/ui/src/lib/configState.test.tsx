// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect } from 'bun:test'
import { act } from 'react'
import { useConfigState } from './configState'
import { useDom, nth } from '../testing/dom'

const { mount } = useDom()

function harness<T extends object>(initial: T) {
  const renders: ReturnType<typeof useConfigState<T>>[] = []
  function Probe() {
    renders.push(useConfigState(initial))
    return null
  }
  mount(<Probe />)
  return { first: () => nth(renders, 0), latest: () => nth(renders, renders.length - 1) }
}

test('a merge from a stale closure keeps an edit made while it was in flight', async () => {
  const h = harness({ networkpassword: 'old', tag: '' })
  const [, , staleMerge] = h.first()
  await act(async () => {
    h.latest()[2]({ networkpassword: 'new' })
  })
  let saved: ReturnType<typeof staleMerge> | undefined
  await act(async () => {
    saved = staleMerge({ tag: 'v3.10' })
  })
  expect(saved).toEqual({ networkpassword: 'new', tag: 'v3.10' })
  expect(h.latest()[0]).toEqual(saved!)
})

test('two merges in the same tick both land', async () => {
  const h = harness({ a: 1, b: 1 })
  let second: unknown
  await act(async () => {
    const merge = h.latest()[2]
    merge({ a: 2 })
    second = merge({ b: 2 })
  })
  expect(second).toEqual({ a: 2, b: 2 })
  expect(h.latest()[0]).toEqual({ a: 2, b: 2 })
})

test('a replace (a loaded config) and a functional update are seen by a later merge', async () => {
  const h = harness<{ playername: string; networkpassword: string; isfriendsonly?: boolean }>({ playername: '', networkpassword: '' })
  const [, staleSet, staleMerge] = h.first()
  await act(async () => {
    staleSet({ playername: 'Loaded', networkpassword: 'disk' })
  })
  await act(async () => {
    staleSet((c) => ({ ...c, playername: c.playername + '!' }))
  })
  let saved: unknown
  await act(async () => {
    saved = staleMerge({ isfriendsonly: false })
  })
  expect(saved).toEqual({ playername: 'Loaded!', networkpassword: 'disk', isfriendsonly: false })
})
