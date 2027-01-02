// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import type en from '../i18n/en'

export type IdsOf<P extends string> = keyof typeof en extends infer K ? (K extends `${P}.${infer Id}` ? Id : never) : never

export type Same<A, B> = [A] extends [B] ? ([B] extends [A] ? true : false) : false
