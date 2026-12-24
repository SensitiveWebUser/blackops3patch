// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { render as rtlRender, renderHook as rtlRenderHook } from '@testing-library/react'
import type { RenderHookOptions, RenderOptions } from '@testing-library/react'
import type { ReactElement, ReactNode } from 'react'
import { MantineProvider, mergeThemeOverrides } from '@mantine/core'
import { providerProps } from '../mantine/theme'

export * from '@testing-library/react'

const theme = mergeThemeOverrides(providerProps.theme, {
  components: {
    Collapse: { defaultProps: { transitionDuration: 0 } },
    Accordion: { defaultProps: { transitionDuration: 0 } },
  },
})

function Providers({ children }: { children: ReactNode }) {
  return (
    <MantineProvider {...providerProps} theme={theme} env="test" withCssVariables={false} withGlobalClasses={false}>
      {children}
    </MantineProvider>
  )
}

export const render = (ui: ReactElement, options?: Omit<RenderOptions, 'wrapper'>) =>
  rtlRender(ui, { wrapper: Providers, ...options })

export const renderHook = <Result, Props>(
  fn: (props: Props) => Result,
  options?: Omit<RenderHookOptions<Props>, 'wrapper'>,
) => rtlRenderHook(fn, { wrapper: Providers, ...options })
