import { copyFileSync, mkdirSync, readdirSync, rmSync } from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

import { buildNativePrograms, packLinux, stageLinuxPackage } from './bundle-native-desktop.mjs'
import { assertTestProgram } from './desktop-program.mjs'

const root = path.resolve(import.meta.dirname, '..')
export const nativeTestTarget = path.join(root, 'src-lattice', 'target', 'test-bridge')
export const nativeTestBuildArguments = ['--no-default-features', '--features', 'gpu,test-bridge', '--bins']

export function buildTestPrograms(target, environment = process.env) {
  const programs = buildNativePrograms(target, nativeTestBuildArguments, environment)
  assertTestProgram({ app: 'native', program: programs.app })
  return programs
}

export function stageTestApp(folder, programs) {
  const suffix = process.platform === 'win32' ? '.exe' : ''
  rmSync(folder, { recursive: true, force: true })
  mkdirSync(folder, { recursive: true })
  const app = path.join(folder, `sesame${suffix}`)
  copyFileSync(programs.app, app)
  copyFileSync(programs.host, path.join(folder, `sesame-browser-host${suffix}`))
  return app
}

function main() {
  const packed = process.argv.slice(2).join(' ')
  if (packed !== '' && packed !== '--deb') throw new Error('Usage: node tools/build-native-test-app.mjs [--deb]')
  if (packed && process.platform !== 'linux') throw new Error('The test package can only be built on Linux.')
  const programs = buildTestPrograms(nativeTestTarget)
  process.stdout.write(`${stageTestApp(path.join(nativeTestTarget, 'app'), programs)}\n`)
  if (!packed) return
  const stage = path.join(nativeTestTarget, 'stage')
  const output = path.join(nativeTestTarget, 'bundle')
  stageLinuxPackage(stage, programs)
  packLinux(stage, output)
  for (const file of readdirSync(path.join(output, 'deb'))) process.stdout.write(`${path.join(output, 'deb', file)}\n`)
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    main()
  } catch (error) {
    process.stderr.write(`${error.message ?? error}\n`)
    process.exitCode = 1
  }
}
