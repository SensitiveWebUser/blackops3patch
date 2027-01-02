// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect, afterEach } from 'bun:test'
import { Fragment, type ReactElement } from 'react'
import { render as rtlRender } from '@testing-library/react'
import {
  Accordion,
  ActionIcon,
  Alert,
  Button,
  Code,
  Group,
  HoverCard,
  Loader,
  MantineProvider,
  NativeSelect,
  Notification,
  Paper,
  PasswordInput,
  Radio,
  SegmentedControl,
  Stack,
  Switch,
  Tabs,
  Text,
  TextInput,
  ThemeIcon,
  UnstyledButton,
  VisuallyHidden,
} from '@mantine/core'
import en from '../i18n/en'
import { shippedSources } from '../testing/sources'
import { ACCENT, colorSchemeOf, providerProps, theme } from './theme'
import { contrastRatio } from '../testing/contrast'
import { readCss, readTokens, rule } from '../testing/css'
import { within } from '../testing/render'
import { useDom, openTab, nth } from '../testing/dom'

const { mountApp, settle, user } = useDom({ fakeTimers: true })
const tokens = await readTokens()

afterEach(() => {
  document.documentElement.removeAttribute('data-mantine-color-scheme')
  document.documentElement.removeAttribute('data-respect-reduced-motion')
})

test('the primary colour is the accent at the shades Mantine uses for filled and hover', () => {
  expect(theme.primaryColor).toBe('accent')
  expect(theme.primaryShade).toEqual({ light: 7, dark: 4 })
  expect([tokens.light['--accent'], tokens.light['--accent-hi']]).toEqual([ACCENT[7], ACCENT[8]])
  expect([tokens.dark['--accent'], tokens.dark['--accent-hi']]).toEqual([ACCENT[4], ACCENT[5]])
})

const bridge = Object.fromEntries([...(await readCss('mantine/bridge.css')).matchAll(/(--mantine-[\w-]+)\s*:\s*var\((--[\w-]+)\)/g)].map((m) => [m[1], m[2]]))

for (const scheme of ['light', 'dark'] as const) {
  test(`${scheme}: Mantine's text colours, bridged to tokens, meet AA`, () => {
    const v = tokens[scheme]
    for (const name of ['color-text', 'color-dimmed', 'color-placeholder', 'color-error']) {
      const token = bridge['--mantine-' + name]
      for (const bg of ['--bg', '--surface']) expect(contrastRatio(v[token], v[bg])).toBeGreaterThanOrEqual(4.5)
    }
    expect(bridge['--mantine-color-body']).toBe('--bg')
    expect(contrastRatio(v[bridge['--mantine-primary-color-contrast']], v['--accent'])).toBeGreaterThanOrEqual(4.5)
    for (const bg of ['color-default', 'color-default-hover'])
      expect(contrastRatio(v[bridge['--mantine-color-default-color']], v[bridge['--mantine-' + bg]])).toBeGreaterThanOrEqual(4.5)
  })
}

test('Button is bordered by default, and filled text uses the bridged contrast colour', () => {
  const { container } = rtlRender(
    <MantineProvider {...providerProps} env="test">
      <Button>A</Button>
      <Button variant="filled">B</Button>
    </MantineProvider>,
  )
  const buttons = container.querySelectorAll('button')
  const plain = nth(buttons, 0)
  const filled = nth(buttons, 1)
  expect(plain.dataset.variant).toBe('default')
  expect(filled.style.getPropertyValue('--button-color')).toBe('var(--mantine-primary-color-contrast)')
})

test("the provider's runtime variables use only selectors the bridge outranks", () => {
  rtlRender(
    <MantineProvider {...providerProps}>
      <span />
    </MantineProvider>,
  )
  const css = document.querySelector('style[data-mantine-styles]')?.textContent ?? ''
  const selectors = [...css.matchAll(/([^{}]+)\{/g)].flatMap(([, list = '']) => list.split(',').map((s) => s.trim()))
  const allowed = [':root', ':host', /^:root\[data-mantine-color-scheme="(light|dark)"\]$/, /^:host\(\[data-mantine-color-scheme="(light|dark)"\]\)$/]
  expect(selectors.length).toBeGreaterThan(0)
  for (const s of selectors) expect(allowed.some((a) => (typeof a === 'string' ? a === s : a.test(s)))).toBe(true)
})

test('the provider marks reduced motion as respected and keeps no scheme in localStorage', () => {
  localStorage.clear()
  rtlRender(
    <MantineProvider {...providerProps}>
      <span />
    </MantineProvider>,
  )
  expect(document.documentElement.getAttribute('data-respect-reduced-motion')).toBe('true')
  expect(localStorage.length).toBe(0)
})

test('colorSchemeOf passes light and dark and follows the system otherwise', () => {
  expect(colorSchemeOf('light')).toBe('light')
  expect(colorSchemeOf('dark')).toBe('dark')
  for (const v of ['system', null, undefined, 'bogus']) expect(colorSchemeOf(v)).toBe('auto')
})

test('the theme select saves the choice and sets the Mantine scheme', async () => {
  const { host, backend: fake } = await mountApp({})
  await openTab(user, host, 'advanced')
  await settle()
  const select = within(host).getByLabelText<HTMLSelectElement>(en['settings.theme'])
  expect(select.value).toBe('system')
  const root = document.documentElement
  expect(root.getAttribute('data-mantine-color-scheme')).toBe('light')
  await user.selectOptions(select, 'dark')
  await settle()
  expect(fake.prefSaves.at(-1)?.theme).toBe('dark')
  expect(root.getAttribute('data-mantine-color-scheme')).toBe('dark')
  await user.selectOptions(select, 'system')
  await settle()
  expect(root.getAttribute('data-mantine-color-scheme')).toBe('light')
  expect(localStorage.length).toBe(0)
})

test('the theme names the parts bridge.css and base.css style, in the shape their selectors expect', () => {
  const { container } = rtlRender(
    <MantineProvider {...providerProps} env="test">
      <TextInput label="Name" readOnly />
      <PasswordInput label="Secret" />
      <Switch label="On" />
      <Tabs value="a">
        <Tabs.List>
          <Tabs.Tab value="a">A</Tabs.Tab>
        </Tabs.List>
      </Tabs>
      <Accordion>
        <Accordion.Item value="x">
          <Accordion.Control>X</Accordion.Control>
          <Accordion.Panel>Y</Accordion.Panel>
        </Accordion.Item>
      </Accordion>
      <Radio label="R" value="r" />
      <Notification data-tone="error">N</Notification>
      <Loader />
      <Button>B</Button>
      <SegmentedControl data={['a', 'b']} />
      <Alert color="warn" title="T">
        A
      </Alert>
    </MantineProvider>,
  )
  const one = (sel: string) => {
    const found = container.querySelectorAll(sel)
    expect([sel, found.length]).toEqual([sel, 1])
    return nth(found, 0)
  }
  expect(one('.ui-input[data-variant="default"] > input[readonly]')).toBeTruthy()
  expect(one('.ui-secret-box input[type="password"]')).toBeTruthy()
  one('.ui-switch-input + .ui-switch-track > .ui-switch-thumb')
  one('.ui-switch-label')
  expect(one('.ui-tabs .ui-tab[data-active][aria-selected="true"]')).toBeTruthy()
  for (const part of ['.ui-disclosure', '.ui-disclosure-control', '.ui-disclosure-chevron', '.ui-disclosure-label', '.ui-disclosure-content']) one(part)
  one('input.ui-radio')
  one('.ui-notification[data-tone="error"] .ui-notification-description')
  one('.ui-loader')
  one('button.ui-button')
  one('.ui-segments')
  one('.ui-alert .ui-alert-title')
  one('.ui-alert .ui-alert-message')
})

test('an alert takes its colours from its tone', () => {
  const { container } = rtlRender(
    <MantineProvider {...providerProps} env="test">
      <Alert color="warn">W</Alert>
      <Alert color="danger">D</Alert>
      <Alert color="note">N</Alert>
    </MantineProvider>,
  )
  const colours = [...container.querySelectorAll<HTMLElement>('.ui-alert')].map(({ style }) =>
    ['--alert-bg', '--alert-bd', '--alert-color'].map((name) => style.getPropertyValue(name)),
  )
  expect(colours).toEqual([
    ['var(--warn-soft)', '1px solid var(--warn-line)', 'var(--warn-text)'],
    ['var(--danger-soft)', '1px solid var(--danger-line)', 'var(--danger-text)'],
    ['var(--surface-2)', '1px solid var(--line)', 'var(--text)'],
  ])
})

test('our stylesheets reach Mantine only through those class names, never its generated .mantine-* ones', async () => {
  const offenders = (await shippedSources('**/*.css')).filter(({ text }) => /\.mantine-[A-Z]/.test(text)).map(({ file }) => file)
  expect(offenders).toEqual([])
})

test("an input's focus border wins: the bridge sets the resting border on the wrapper, Mantine the focused one on the input", async () => {
  const bridge = (await readCss('mantine/bridge.css')).replace(/\/\*[\s\S]*?\*\//g, '')
  const setters = [...bridge.matchAll(/([^{}]+)\{[^}]*--input-bd\s*:/g)].map(([, sel = '']) => sel.trim())
  expect(setters).toEqual(['.ui-input[data-variant="default"]:not([data-error])'])
  const mantine = await Bun.file(new URL('../../node_modules/@mantine/core/styles/Input.layer.css', import.meta.url)).text()
  expect(mantine).toMatch(/:focus-within\s*\{[^}]*--input-bd:\s*var\(--input-bd-focus\)/)
  expect(rule(bridge, '.ui-secret-box:has(:focus-visible)')).toMatch(/outline:\s*2px solid var\(--focus\)/)
})

const USED: Record<string, ReactElement> = {
  NativeSelect: <NativeSelect aria-label="Theme" data={['Light']} />,
  TextInput: <TextInput label="Name" description="Hint" />,
  PasswordInput: <PasswordInput label="Secret" />,
  Switch: <Switch label="On" />,
  Radio: <Radio label="R" value="r" />,
  SegmentedControl: <SegmentedControl data={['a', 'b']} />,
  Tabs: (
    <Tabs value="a">
      <Tabs.List>
        <Tabs.Tab value="a">A</Tabs.Tab>
      </Tabs.List>
      <Tabs.Panel value="a">P</Tabs.Panel>
    </Tabs>
  ),
  Accordion: (
    <Accordion value="x">
      <Accordion.Item value="x">
        <Accordion.Control>X</Accordion.Control>
        <Accordion.Panel>Y</Accordion.Panel>
      </Accordion.Item>
    </Accordion>
  ),
  HoverCard: (
    <HoverCard initiallyOpened withinPortal={false}>
      <HoverCard.Target>
        <button>H</button>
      </HoverCard.Target>
      <HoverCard.Dropdown>D</HoverCard.Dropdown>
    </HoverCard>
  ),
  Alert: <Alert title="T">A</Alert>,
  Notification: <Notification>N</Notification>,
  Button: <Button>B</Button>,
  ActionIcon: <ActionIcon>I</ActionIcon>,
  UnstyledButton: <UnstyledButton>U</UnstyledButton>,
  Text: <Text>T</Text>,
  Code: <Code block>C</Code>,
  ThemeIcon: <ThemeIcon>I</ThemeIcon>,
  Loader: <Loader />,
  Group: <Group>G</Group>,
  Stack: <Stack>S</Stack>,
  Paper: <Paper>P</Paper>,
  VisuallyHidden: <VisuallyHidden>V</VisuallyHidden>,
}
const NOT_RENDERED_ALONE = ['Box', 'Input', 'InputWrapper', 'MantineProvider', 'createTheme', 'useMantineColorScheme']

test('the Mantine components the app uses find every class they render in a stylesheet mantine.css imports', async () => {
  const names = (await shippedSources()).flatMap(({ text }) =>
    [...text.matchAll(/^import \{([^}]*)\} from '@mantine\/core'/gm)].flatMap(([, list = '']) => list.split(',').map((name) => name.trim())),
  )
  expect(names).toContain('Button')
  expect([...new Set(names)].filter((name) => name && !name.startsWith('type ') && !(name in USED) && !NOT_RENDERED_ALONE.includes(name))).toEqual([])
  const css = await readCss('mantine/mantine.css')
  const layers = [...css.matchAll(/@import ["'](@mantine\/[^"']+)["'];/g)].map(([, path = '']) => path)
  const imported = (await Promise.all(layers.map((path) => Bun.file(new URL(`../../node_modules/${path}`, import.meta.url)).text()))).join('\n')
  const { container } = rtlRender(
    <MantineProvider {...providerProps} env="test">
      {Object.entries(USED).map(([name, element]) => (
        <Fragment key={name}>{element}</Fragment>
      ))}
    </MantineProvider>,
  )
  await settle()
  const classes = new Set([...container.querySelectorAll('*')].flatMap((el) => [...el.classList].filter((c) => /^m_[\da-f]+$/.test(c))))
  expect([...classes].filter((c) => !imported.includes(`.${c}`))).toEqual([])
  expect(container.querySelector('[role="dialog"]')).not.toBe(null)
  expect(classes.size).toBeGreaterThan(1)
})
