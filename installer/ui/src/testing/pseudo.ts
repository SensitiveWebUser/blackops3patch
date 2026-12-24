// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import type { Catalogue } from '../i18n'

const wrap = (v: string) => `⟦${v}⟧`

export function pseudoCatalogue(en: Record<string, string | Record<string, string>>): Catalogue {
  const out: Record<string, string | Record<string, string>> = {}
  for (const [key, value] of Object.entries(en)) {
    out[key] = typeof value === 'object'
      ? Object.fromEntries(Object.entries(value).map(([form, v]) => [form, wrap(v)]))
      : wrap(value)
  }
  return out as Catalogue
}
