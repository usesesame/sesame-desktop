import { spawnSync } from 'node:child_process'

export function executableSuffix() {
  return process.platform === 'win32' ? '.exe' : ''
}

export function hostTargetTriple() {
  const probe = spawnSync('rustc', ['-vV'], { encoding: 'utf8', shell: false })
  if (probe.status !== 0) {
    throw new Error('Rust did not report a target triple.')
  }
  const line = probe.stdout.split(/\r?\n/).find((entry) => entry.startsWith('host:'))
  if (!line) {
    throw new Error('Rust did not report a target triple.')
  }
  return line.slice('host:'.length).trim()
}
