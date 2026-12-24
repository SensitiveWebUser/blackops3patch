// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

const channel = (v: number) => {
  const c = v / 255
  return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4
}

function luminance(hex: string | undefined) {
  const digits = /^#([0-9a-f]{3}|[0-9a-f]{6})$/i.exec(String(hex).trim())?.[1]
  if (!digits) throw new Error(`contrastRatio: not a #rgb or #rrggbb colour: ${hex}`)
  const h = digits.length === 3 ? [...digits].map((c) => c + c).join('') : digits
  const channelAt = (i: number) => channel(parseInt(h.slice(i, i + 2), 16))
  return 0.2126 * channelAt(0) + 0.7152 * channelAt(2) + 0.0722 * channelAt(4)
}

export function contrastRatio(hexA: string | undefined, hexB: string | undefined) {
  const [a, b] = [luminance(hexA), luminance(hexB)]
  return (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05)
}
