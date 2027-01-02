// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

/** The files that ship: no tests and nothing in this folder. Paths start at `src`. */
export function shippedSources(pattern = '**/*.{ts,tsx}'): Promise<{ file: string; text: string }[]> {
  const root = new URL('../', import.meta.url).pathname
  const files = [...new Bun.Glob(pattern).scanSync({ cwd: root })].filter((file) => !/\.test\.|^testing\//.test(file))
  return Promise.all(files.map(async (file) => ({ file, text: await Bun.file(root + file).text() })))
}
