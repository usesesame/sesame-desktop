#!/usr/bin/env node
import { execFileSync, spawnSync } from 'node:child_process'
import { existsSync } from 'node:fs'
import { fileURLToPath } from 'node:url'

const crates = [
  ['src-tauri/sesame-core/', 'src-tauri', 'sesame-core'],
  ['src-tauri/sesame-sync/', 'src-tauri', 'sesame-sync'],
  ['src-tauri/sesame-app/', 'src-tauri', 'sesame-app'],
  ['src-tauri/sesame-platform/', 'src-tauri', 'sesame-platform'],
  ['src-tauri/updater-verifier/', 'src-tauri', 'updater-verifier'],
  ['src-lattice/ui/', 'src-lattice', 'sesame-native-ui'],
  ['src-lattice/', 'src-lattice', 'sesame-lattice'],
]

export function checksFor(files, exists = existsSync) {
  const checks = []
  const scripts = files.filter((file) => /\.[cm]?js$/.test(file) && exists(file))
  if (scripts.length) checks.push(['npx', 'eslint', '--no-warn-ignored', ...scripts])
  const changed = new Map()
  for (const file of files) {
    const crate = crates.find(([prefix]) => file.startsWith(prefix))
    if (!crate) continue
    const [, workspace, name] = crate
    if (!changed.has(workspace)) changed.set(workspace, new Set())
    changed.get(workspace).add(name)
  }
  for (const [workspace, names] of changed) {
    const manifest = ['--manifest-path', `${workspace}/Cargo.toml`]
    const packages = [...names].flatMap((name) => ['-p', name])
    checks.push(
      ['cargo', 'fmt', ...manifest, '--all', '--check'],
      ['cargo', 'clippy', ...manifest, '--locked', '--all-targets', ...packages, ...(workspace === 'src-lattice' ? ['--', '-D', 'warnings'] : [])],
      ['cargo', 'test', ...manifest, '--locked', ...packages],
    )
  }
  if (files.some((file) => /^(?:tools|\.github)\/|\.md$|^package(?:-lock)?\.json$/.test(file))) {
    checks.push(['npm', 'run', 'desktop:contracts'])
  }
  return checks
}

function changedFiles(base) {
  const git = (...args) => execFileSync('git', args, { encoding: 'utf8' }).split('\n').filter(Boolean)
  return [...new Set([...git('diff', '--name-only', base), ...git('ls-files', '--others', '--exclude-standard')])]
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const base = execFileSync('git', ['merge-base', 'origin/main', 'HEAD'], { encoding: 'utf8' }).trim()
  const checks = checksFor(changedFiles(base))
  if (checks.length === 0) console.log('Nothing changed since main.')
  for (const [command, ...args] of checks) {
    console.log(`\n> ${[command, ...args].join(' ')}`)
    if (process.argv.includes('--list')) continue
    const run = spawnSync(command, args, { stdio: 'inherit', shell: process.platform === 'win32' })
    if (run.status !== 0) {
      process.exitCode = 1
      break
    }
  }
}
