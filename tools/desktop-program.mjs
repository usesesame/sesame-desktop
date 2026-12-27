import { readFileSync, readdirSync, statSync } from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

import { desktopApps } from './release-app.mjs'

export const testBridgeMarker = 'SESAME_DESKTOP_E2E_PORT'
export const tauriMarker = '__TAURI_INTERNALS__'

const isProgram = (bytes) => bytes.subarray(0, 4).toString('latin1') === '\x7fELF' || bytes.subarray(0, 2).toString('latin1') === 'MZ'

export const holdsTestBridge = (bytes) => bytes.includes(testBridgeMarker)
export const appOfProgram = (bytes) => (bytes.includes(tauriMarker) ? 'tauri' : 'native')

const filesUnder = (folder) => readdirSync(folder, { withFileTypes: true }).flatMap((entry) => {
  const place = path.join(folder, entry.name)
  if (entry.isDirectory()) return filesUnder(place)
  return entry.isFile() ? [place] : []
})

const filesIn = (entry) => (statSync(entry).isDirectory() ? filesUnder(entry) : [entry])

function readApp(app, program) {
  if (!desktopApps.includes(app)) throw new Error(`Name the app as ${desktopApps.join(' or ')}.`)
  const bytes = readFileSync(program)
  if (!isProgram(bytes)) throw new Error(`${path.basename(program)} is not a program, so nothing was checked.`)
  const found = appOfProgram(bytes)
  if (found !== app) throw new Error(`${path.basename(program)} is the ${found} app, but this step is for the ${app} app.`)
  return bytes
}

export function assertShippedProgram({ app, program, beside = [] }) {
  readApp(app, program)
  const files = [...new Set([program, ...beside].flatMap(filesIn).map((file) => path.resolve(file)))]
  const tests = files.filter((file) => holdsTestBridge(readFileSync(file)))
  if (tests.length > 0) throw new Error(`${tests.map((file) => path.basename(file)).join(', ')} can be driven by a test, so it must not be shipped.`)
  return { app, files: files.length }
}

export function assertTestProgram({ app, program }) {
  if (!holdsTestBridge(readApp(app, program))) throw new Error(`${path.basename(program)} has no test bridge, so it proves nothing here.`)
  return { app }
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const [kind, app, program, ...beside] = process.argv.slice(2)
  try {
    if (kind === 'shipped' && program) {
      const { files } = assertShippedProgram({ app, program, beside })
      process.stdout.write(`${path.basename(program)} is the ${app} app, and no test can drive any of the ${files} files checked.\n`)
    } else if (kind === 'test' && program && beside.length === 0) {
      assertTestProgram({ app, program })
      process.stdout.write(`${path.basename(program)} is the ${app} app with its test bridge.\n`)
    } else {
      throw new Error('Usage: node tools/desktop-program.mjs shipped <native|tauri> <program> [folder...], or test <native|tauri> <program>')
    }
  } catch (error) {
    process.stderr.write(`${error.message}\n`)
    process.exitCode = 1
  }
}
