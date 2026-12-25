#!/usr/bin/env node
import { spawnSync } from 'node:child_process'

import { UNSTAGED_TAURI_CONFIG } from './browser-host.mjs'

const run = spawnSync('cargo', process.argv.slice(2), {
  stdio: 'inherit',
  env: { ...process.env, TAURI_CONFIG: UNSTAGED_TAURI_CONFIG },
  shell: false,
})
process.exitCode = run.status ?? 1
