import assert from 'node:assert/strict'
import test from 'node:test'

import { checksFor } from './check-changed.mjs'

const commands = (files, exists = () => true) => checksFor(files, exists).map((check) => check.join(' '))

test('only the changed crates are linted and tested', () => {
  const checks = commands(['src-tauri/sesame-core/src/crypto.rs', 'src-tauri/updater-verifier/src/main.rs'])
  assert.deepEqual(checks, [
    'cargo fmt --manifest-path src-tauri/Cargo.toml --all --check',
    'cargo clippy --manifest-path src-tauri/Cargo.toml --locked --all-targets -p sesame-core -p updater-verifier',
    'cargo test --manifest-path src-tauri/Cargo.toml --locked -p sesame-core -p updater-verifier',
  ])
  const native = commands(['src-lattice/ui/src/lib.rs'])
  assert.ok(native[1].endsWith('--manifest-path src-lattice/Cargo.toml --locked --all-targets -p sesame-native-ui -- -D warnings'))
  assert.ok(native[2].endsWith('--manifest-path src-lattice/Cargo.toml --locked -p sesame-native-ui'))
})

test('changed scripts are linted and deleted ones are not', () => {
  assert.deepEqual(commands(['tools/ci-plan.mjs']), ['npx eslint --no-warn-ignored tools/ci-plan.mjs', 'npm run desktop:contracts'])
  assert.deepEqual(commands(['tools/gone.mjs'], () => false), ['npm run desktop:contracts'])
})

test('tools, workflows and documents run the contracts', () => {
  for (const file of ['tools/ci-plan.mjs', '.github/workflows/ci.yml', 'README.md', 'package.json']) {
    assert.ok(commands([file]).includes('npm run desktop:contracts'), file)
  }
  assert.deepEqual(commands([]), [])
})
