// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { renderToString } from 'react-dom/server'
import App from './App'

export const page = () => renderToString(<App />)
