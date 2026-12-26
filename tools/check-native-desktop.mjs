import { spawnSync } from 'node:child_process'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const root = path.resolve(import.meta.dirname, '..')
const native = ['--manifest-path', 'src-lattice/Cargo.toml']
const app = [...native, '--locked', '-p', 'sesame-lattice', '--no-default-features', '--features']
const appAndScreens = [...native, '--locked', '--no-default-features', '--features']
const everyTarget = ['--all-targets']
const strict = ['--', '-D', 'warnings']

export const nativeChecks = [
  ['fmt', ...native, '--check'],
  ['clippy', ...native, '--locked', ...everyTarget, ...strict],
  ['clippy', ...appAndScreens, 'gpu', ...everyTarget, ...strict],
  ['clippy', ...app, 'gpu,test-bridge', ...everyTarget, ...strict],
  ['test', ...native, '--locked', '--no-fail-fast'],
  ['test', ...app, 'gpu', '--no-fail-fast'],
  ['test', ...app, 'gpu,test-bridge', '--no-fail-fast', 'test_bridge'],
  ['test', '--manifest-path', 'src-tauri/Cargo.toml', '--locked', '-p', 'sesame-platform', '--features', 'trial'],
]

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  for (const check of nativeChecks) {
    process.stdout.write(`cargo ${check.join(' ')}\n`)
    const { status, error } = spawnSync('cargo', check, { cwd: root, stdio: 'inherit' })
    if (error) process.stderr.write(`${error.message}\n`)
    if (status !== 0) {
      process.exitCode = 1
      break
    }
  }
}
