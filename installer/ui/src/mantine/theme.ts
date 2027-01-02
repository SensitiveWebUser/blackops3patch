// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { Accordion, Alert, Button, createTheme, Input, InputWrapper, Loader, Notification, PasswordInput, Radio, SegmentedControl, Switch, Tabs } from '@mantine/core'
import type { MantineColorScheme, MantineColorSchemeManager, MantineColorsTuple, MantineProviderProps } from '@mantine/core'

export const THEMES = ['system', 'light', 'dark'] as const

const ALERT_TONES: Readonly<Record<string, Record<string, string>>> = {
  warn: { '--alert-bg': 'var(--warn-soft)', '--alert-bd': '1px solid var(--warn-line)', '--alert-color': 'var(--warn-text)' },
  danger: { '--alert-bg': 'var(--danger-soft)', '--alert-bd': '1px solid var(--danger-line)', '--alert-color': 'var(--danger-text)' },
  note: { '--alert-bg': 'var(--surface-2)', '--alert-bd': '1px solid var(--line)', '--alert-color': 'var(--text)' },
}

export const ACCENT: MantineColorsTuple = ['#fff5e8', '#fde6c4', '#f9cf8f', '#f7c070', '#f0a030', '#f5b04d', '#c46a14', '#a14a0a', '#8a3e08', '#6e3106']

const GRAY: MantineColorsTuple = ['#f8f8f8', '#f2f2f2', '#e8e8e8', '#dedede', '#cfcfcf', '#adadad', '#868686', '#4a4a4a', '#343434', '#212121']

export const theme = createTheme({
  fontFamily: 'var(--font-ui)',
  fontFamilyMonospace: 'var(--font-mono)',
  fontSizes: { xs: 'var(--fs-xs)', sm: 'var(--fs-sm)', md: 'var(--fs-md)' },
  lineHeights: { md: 'var(--lh)' },
  spacing: { xs: 'var(--sp-1)', sm: 'var(--sp-2)', md: 'var(--sp-3)', lg: 'var(--sp-4)' },
  radius: { sm: 'var(--radius-sm)', md: 'var(--radius-md)', lg: 'var(--radius-lg)' },
  defaultRadius: 'md',
  colors: { accent: ACCENT, gray: GRAY },
  primaryColor: 'accent',
  primaryShade: { light: 7, dark: 4 },
  autoContrast: true,
  respectReducedMotion: true,
  components: {
    InputWrapper: InputWrapper.extend({
      defaultProps: { inputWrapperOrder: ['label', 'input', 'description', 'error'] },
      classNames: { description: 'ui-input-hint' },
      vars: () => ({ label: {}, error: {}, success: {}, description: { '--input-description-size': 'var(--fs-hint)' } }),
    }),
    Input: Input.extend({ classNames: { wrapper: 'ui-input' } }),
    PasswordInput: PasswordInput.extend({ classNames: { input: 'ui-secret-box' } }),
    Switch: Switch.extend({
      defaultProps: { withThumbIndicator: false },
      classNames: { input: 'ui-switch-input', track: 'ui-switch-track', thumb: 'ui-switch-thumb', label: 'ui-switch-label' },
    }),
    Button: Button.extend({
      defaultProps: { variant: 'default' },
      vars: (_, props) => ({ root: props.variant === 'filled' ? { '--button-color': 'var(--mantine-primary-color-contrast)' } : {} }),
      classNames: { root: 'ui-button' },
    }),
    Tabs: Tabs.extend({ classNames: { root: 'ui-tabs', tab: 'ui-tab' } }),
    SegmentedControl: SegmentedControl.extend({ classNames: { root: 'ui-segments' } }),
    Radio: Radio.extend({ defaultProps: { iconColor: 'var(--accent-ink)' }, classNames: { radio: 'ui-radio' } }),
    Accordion: Accordion.extend({
      classNames: { item: 'ui-disclosure', control: 'ui-disclosure-control', chevron: 'ui-disclosure-chevron', label: 'ui-disclosure-label', content: 'ui-disclosure-content' },
    }),
    Alert: Alert.extend({
      vars: (_, { color }) => ({ root: (color && Object.hasOwn(ALERT_TONES, color) && ALERT_TONES[color]) || {} }),
      classNames: { root: 'ui-alert', title: 'ui-alert-title', message: 'ui-alert-message' },
    }),
    Loader: Loader.extend({ classNames: { root: 'ui-loader' } }),
    Notification: Notification.extend({ classNames: { root: 'ui-notification', description: 'ui-notification-description' } }),
  },
})

export const colorSchemeOf = (pref: unknown): MantineColorScheme => (pref === 'light' || pref === 'dark' ? pref : 'auto')

const colorSchemeManager: MantineColorSchemeManager = {
  get: (fallback) => fallback,
  set: () => {},
  subscribe: () => {},
  unsubscribe: () => {},
  clear: () => {},
}

export const providerProps = {
  theme,
  colorSchemeManager,
  defaultColorScheme: 'auto',
} satisfies Omit<MantineProviderProps, 'children'>
