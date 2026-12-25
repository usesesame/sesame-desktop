import assert from 'node:assert/strict'
import test from 'node:test'

import { checksFor } from './check-changed.mjs'

const commands = (files, exists = () => true) => checksFor(files, 'base', exists).map((check) => check.join(' '))

test('only the changed crates are linted and tested', () => {
  const checks = commands(['src-tauri/sesame-core/src/crypto.rs', 'src-tauri/src/lib.rs'])
  assert.deepEqual(checks, [
    'cargo fmt --manifest-path src-tauri/Cargo.toml --all --check',
    'node tools/cargo-unstaged.mjs clippy --manifest-path src-tauri/Cargo.toml --locked --all-targets -p sesame-core -p sesame',
    'node tools/cargo-unstaged.mjs test --manifest-path src-tauri/Cargo.toml --locked -p sesame-core -p sesame',
  ])
  const native = commands(['src-lattice/ui/src/lib.rs'])
  assert.ok(native[1].endsWith('--manifest-path src-lattice/Cargo.toml --locked --all-targets -p sesame-native-ui -- -D warnings'))
  assert.ok(native[2].endsWith('--manifest-path src-lattice/Cargo.toml --locked -p sesame-native-ui'))
})

test('interface changes run related unit tests and no Rust', () => {
  assert.deepEqual(commands(['src/lib/App.svelte']), [
    'npx eslint --no-warn-ignored src/lib/App.svelte',
    'npx svelte-check --tsconfig ./tsconfig.app.json',
    'npx vitest run --changed base',
  ])
  assert.deepEqual(commands(['src/lib/gone.ts'], () => false).filter((check) => check.includes('eslint')), [])
})

test('tools, design, workflows and documents run the contracts', () => {
  for (const file of ['design/tokens.json', '.github/workflows/ci.yml', 'README.md', 'src-tauri/tauri.conf.json']) {
    assert.ok(commands([file]).includes('npm run desktop:contracts'), file)
  }
  assert.deepEqual(commands([]), [])
})
