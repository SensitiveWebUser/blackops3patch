// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { useSyncExternalStore } from 'react'
import en from './en'
import { seam } from '../lib/seam'

export type MessageKey = keyof typeof en
export type Plural = Partial<Record<Intl.LDMLPluralRule, string>> & { other: string }
export type Template = string | Plural
export type Catalogue = Readonly<Record<string, Template>>
export type Args = Readonly<Record<string, string | number | null | undefined | Message>>
export interface Message {
  key: MessageKey
  args?: Args | undefined
}

const BUILTIN: Record<string, Catalogue> = { en }
let CATALOGUES = BUILTIN
export { CATALOGUES as catalogues }
const FALLBACK = 'en'
const listeners = new Set<() => void>()

declare const process: { env?: Record<string, string | undefined> } | undefined
const IS_TEST = typeof process !== 'undefined' && process.env?.NODE_ENV === 'test'
const testOnly = (name: string) => {
  if (!IS_TEST) throw new Error(`${name} is for tests only`)
}

export const availableLocales = () => Object.keys(CATALOGUES)

/** Tries the tag, its likely script (`zh-TW` -> `zh-Hant`, never Simplified), then the language. */
export function resolveLocale(requested: string | null | undefined, available: readonly string[]): string {
  const byLower = new Map(available.map((tag) => [tag.toLowerCase(), tag]))
  const tag = String(requested ?? '')
    .replace(/_/g, '-')
    .replace(/[.@].*$/, '')
  if (!tag || /^(c|posix)$/i.test(tag)) return FALLBACK
  const candidates = [tag]
  try {
    if (typeof Intl.Locale === 'function') {
      const max = new Intl.Locale(tag).maximize()
      if (max.script) candidates.push(`${max.language}-${max.script}`)
    }
  } catch {}
  candidates.push(tag.split('-')[0] ?? tag)
  for (const candidate of candidates) {
    const hit = byLower.get(candidate.toLowerCase())
    if (hit) return hit
  }
  return FALLBACK
}

const defaultSystemSource = (): string | undefined => (typeof navigator === 'undefined' ? undefined : (navigator.languages?.[0] ?? navigator.language))
const systemSource = seam(defaultSystemSource)

export function systemLocale(): string | undefined {
  try {
    return systemSource.get()()
  } catch {
    return undefined
  }
}

export const setSystemLocaleSource: (source: (() => string | undefined) | null) => () => string | undefined = systemSource.set

let locale = resolveLocale(systemLocale(), availableLocales())

type IntlCtors = {
  NumberFormat: typeof Intl.NumberFormat
  DateTimeFormat: typeof Intl.DateTimeFormat
  RelativeTimeFormat: typeof Intl.RelativeTimeFormat
  PluralRules: typeof Intl.PluralRules
}
type IntlName = keyof IntlCtors

let intlOverride: Partial<Record<IntlName, unknown>> | null = null
const formatters = new Map<string, unknown>()

const intlCtor = (name: IntlName): unknown => (intlOverride && name in intlOverride ? intlOverride[name] : globalThis.Intl?.[name])

function formatter<N extends IntlName>(name: N, options?: object): InstanceType<IntlCtors[N]> | null {
  const id = `${name}:${JSON.stringify(options ?? {})}`
  if (formatters.has(id)) return formatters.get(id) as InstanceType<IntlCtors[N]> | null
  let made = null
  try {
    const Ctor = intlCtor(name)
    if (typeof Ctor === 'function') made = new (Ctor as new (l: string, o?: object) => InstanceType<IntlCtors[N]>)(locale, options)
  } catch {
    made = null
  }
  formatters.set(id, made)
  return made
}

export function __setIntlForTest(partial: Partial<Record<IntlName, unknown>> | null) {
  testOnly('__setIntlForTest')
  intlOverride = partial
  formatters.clear()
}

const pad = (n: number) => String(n).padStart(2, '0')

export function formatNumber(n: number): string {
  try {
    const f = formatter('NumberFormat')
    if (f) return f.format(n)
  } catch {}
  return String(n)
}

export function formatTime(date: Date | number | string): string {
  const d = date instanceof Date ? date : new Date(date)
  try {
    const f = formatter('DateTimeFormat', { hour: 'numeric', minute: '2-digit', second: '2-digit' })
    if (f) return f.format(d)
  } catch {}
  return `${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`
}

const RELATIVE_UNITS: readonly (readonly [Intl.RelativeTimeFormatUnit, number, number])[] = [
  ['second', 1000, 60],
  ['minute', 60_000, 60],
  ['hour', 3600_000, 24],
  ['day', 86400_000, Infinity],
]

export function formatRelative(thenMs: number, nowMs: number): string {
  const gap = thenMs - nowMs
  try {
    const f = Number.isFinite(gap) && formatter('RelativeTimeFormat', { numeric: 'auto' })
    if (f) {
      const [unit, size] = RELATIVE_UNITS.find(([, ms, limit]) => Math.round(Math.abs(gap) / ms) < limit)!
      return f.format(Math.round(gap / size), unit)
    }
  } catch {}
  const d = new Date(thenMs)
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`
}

function pluralCategory(count: unknown): Intl.LDMLPluralRule {
  try {
    const f = formatter('PluralRules')
    if (f) return f.select(count as number)
  } catch {}
  return count === 1 ? 'one' : 'other'
}

export const getLocale = () => locale

let generation = 0
const getGeneration = () => generation

function notify() {
  generation += 1
  listeners.forEach((listener) => listener())
}

export function setLocale(tag: string | null | undefined) {
  const next = resolveLocale(tag ?? systemLocale(), availableLocales())
  formatters.clear()
  if (next === locale) return
  locale = next
  notify()
}

export function __setCataloguesForTest(map: Record<string, Catalogue> | null) {
  testOnly('__setCataloguesForTest')
  CATALOGUES = map || BUILTIN
  if (!CATALOGUES[locale]) {
    locale = resolveLocale(locale, availableLocales())
    formatters.clear()
  }
  notify()
}

const reportMissing = (key: string) => {
  if (import.meta.env?.DEV) console.error(`[i18n] missing key: ${key}`)
}
const onMissing = seam(reportMissing)

export const setMissingKeyHandler: (handler: ((key: string) => void) | null) => (key: string) => void = onMissing.set

export const HOLE = /\{([a-zA-Z][a-zA-Z0-9]*)\}/g

export function t(key: MessageKey, args?: Args): string {
  let template = CATALOGUES[locale]?.[key] ?? CATALOGUES[FALLBACK]?.[key]
  if (template === undefined) {
    onMissing.get()(key)
    return key
  }
  if (typeof template === 'object') template = template[pluralCategory(args?.count)] ?? template.other
  return template.replace(HOLE, (hole, name: string) => {
    const value = args?.[name]
    if (value === undefined || value === null) return hole
    if (typeof value === 'object') return t(value.key, value.args)
    return typeof value === 'number' ? formatNumber(value) : String(value)
  })
}

export const msg = (key: MessageKey, args?: Args): Message => ({ key, args })

export const say = (desc: Message | null | undefined) => desc && t(desc.key, desc.args)

function subscribe(listener: () => void) {
  listeners.add(listener)
  return () => {
    listeners.delete(listener)
  }
}

export type Translate = typeof t & {
  say: typeof say
  time: typeof formatTime
  relative: typeof formatRelative
}

let bound: { generation: number; fn: Translate } | null = null

function boundT(gen: number): Translate {
  if (bound?.generation === gen) return bound.fn
  const fn = Object.assign((key: MessageKey, args?: Args) => t(key, args), { say, time: formatTime, relative: formatRelative })
  bound = { generation: gen, fn }
  return fn
}

/**
 * Its identity changes exactly when the locale or catalogues do, so memoised renders follow a
 * switch; render code must use `t.time` etc., not the module-level formatters.
 */
export function useT(): Translate {
  const gen = useSyncExternalStore(subscribe, getGeneration, getGeneration)
  return boundT(gen)
}
