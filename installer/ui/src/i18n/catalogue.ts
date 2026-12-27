// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { HOLE, type Catalogue, type Template } from './index'

export function holesOf(value: Template): string[] {
  const forms = typeof value === 'object' ? Object.values(value) : [value]
  const names = forms.flatMap((form) => [...String(form).matchAll(HOLE)].flatMap((m) => m[1] ?? []))
  return [...new Set(names)].sort()
}

export function catalogueProblems(all: Readonly<Record<string, Catalogue>>, english: Catalogue): string[] {
  const problems: string[] = []
  for (const [tag, cat] of Object.entries(all)) {
    if (cat === english) continue
    for (const key of Object.keys(english)) if (!(key in cat)) problems.push(`${tag}: missing ${key}`)
    for (const [key, theirs] of Object.entries(cat)) {
      const ours = english[key]
      if (ours === undefined) {
        problems.push(`${tag}: extra ${key}`)
        continue
      }
      if ((typeof theirs === 'object') !== (typeof ours === 'object')) {
        problems.push(`${tag}:${key} shape`)
        continue
      }
      if (typeof theirs === 'object' && !('other' in theirs)) {
        problems.push(`${tag}:${key} no other`)
        continue
      }
      const a = holesOf(theirs)
      const b = holesOf(ours)
      if (a.join() !== b.join()) problems.push(`${tag}:${key} holes [${a}] != [${b}]`)
    }
  }
  return problems
}
