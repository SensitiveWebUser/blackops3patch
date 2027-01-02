// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import InstallationPanel from './InstallationPanel'
import DebuggingPanel from './DebuggingPanel'
import ModAnswersPanel from './ModAnswersPanel'
import GamePanel from './GamePanel'
import ToolPanel from './ToolPanel'
import AboutPanel from './AboutPanel'
import * as ipc from '../../lib/ipc'
import type { AppInfo } from '../../lib/ipc'
import type { ComponentProps } from 'react'

interface Props {
  info: AppInfo | null
  install: ComponentProps<typeof InstallationPanel>
  debugging: Omit<ComponentProps<typeof DebuggingPanel>, 'info'>
  mods: ComponentProps<typeof ModAnswersPanel>
  tool: Omit<ComponentProps<typeof ToolPanel>, 'info'>
}

export default function AdvancedPane({ info, install, debugging, mods, tool }: Props) {
  return (
    <>
      <InstallationPanel {...install} />
      <GamePanel form={debugging.form} />
      <ToolPanel {...tool} info={info} />
      {info && <DebuggingPanel {...debugging} info={info} />}
      <ModAnswersPanel {...mods} />
      {info && <AboutPanel license={info.license} sourceUrl={info.source_url} loadTexts={ipc.licenceTexts} />}
    </>
  )
}
