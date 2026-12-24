import { readFile, writeFile } from 'node:fs/promises'
import { fileURLToPath } from 'node:url'
import path from 'node:path'

const mode = process.argv[2]
if (mode !== 'sync' && mode !== 'check') {
  console.error('Usage: node tools/version-contract.mjs <sync|check>')
  process.exit(2)
}

const workspace = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..')

const files = {
  package: path.join(workspace, 'package.json'),
  lock: path.join(workspace, 'package-lock.json'),
  cargo: path.join(workspace, 'src-tauri', 'Cargo.toml'),
  tauri: path.join(workspace, 'src-tauri', 'tauri.conf.json'),
  native: path.join(workspace, 'src-lattice', 'Cargo.toml'),
  nativeUi: path.join(workspace, 'src-lattice', 'ui', 'Cargo.toml'),
  nativeLock: path.join(workspace, 'src-lattice', 'Cargo.lock'),
}

const semverPattern = /^\d+\.\d+\.\d+(?:-[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?(?:\+[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?$/

async function readJson(file, label) {
  try {
    return JSON.parse(await readFile(file, 'utf8'))
  } catch (error) {
    throw new Error(`${label} is not valid JSON: ${error.message}`, { cause: error })
  }
}

function requireVersion(value, label) {
  if (typeof value !== 'string' || !semverPattern.test(value)) {
    throw new Error(`${label} must contain a SemVer version.`)
  }
  return value
}

function replaceExactlyOnce(source, pattern, replacement, label) {
  const matches = source.match(pattern)
  if (!matches || matches.length !== 1) {
    throw new Error(`Could not find exactly one ${label} version declaration.`)
  }
  return source.replace(pattern, replacement)
}

function cargoTarget(label, file, cargo, version) {
  const packageHeader = /^\[package\]\s*$/m.exec(cargo)
  if (!packageHeader) {
    throw new Error(`${label} must contain a [package] section.`)
  }
  const start = packageHeader.index
  const afterHeader = start + packageHeader[0].length
  const nextSection = /^\[/m.exec(cargo.slice(afterHeader))
  const end = nextSection ? afterHeader + nextSection.index : cargo.length
  const section = replaceExactlyOnce(
    cargo.slice(start, end),
    /^version\s*=\s*"[^"]+"$/gm,
    `version = "${version}"`,
    `${label} package`,
  )
  return { label, file, current: cargo, expected: cargo.slice(0, start) + section + cargo.slice(end) }
}

async function desktopTargets(version) {
  const [cargo, tauri, native, nativeUi, nativeLock] = await Promise.all(
    [files.cargo, files.tauri, files.native, files.nativeUi, files.nativeLock].map((file) =>
      readFile(file, 'utf8'),
    ),
  )

  return [
    cargoTarget('src-tauri/Cargo.toml', files.cargo, cargo, version),
    cargoTarget('src-lattice/Cargo.toml', files.native, native, version),
    cargoTarget('src-lattice/ui/Cargo.toml', files.nativeUi, nativeUi, version),
    {
      label: 'src-lattice/Cargo.lock',
      file: files.nativeLock,
      current: nativeLock,
      expected: ['sesame-lattice', 'sesame-native-ui'].reduce(
        (lock, name) =>
          replaceExactlyOnce(
            lock,
            new RegExp(`(?<=^name = "${name}"\\r?\\nversion = ")[^"]+(?=")`, 'gm'),
            version,
            `native lockfile ${name}`,
          ),
        nativeLock,
      ),
    },
    {
      label: 'src-tauri/tauri.conf.json',
      file: files.tauri,
      current: tauri,
      expected: replaceExactlyOnce(
        tauri,
        /^ {2}"version": "[^"]+",$/gm,
        `  "version": "${version}",`,
        'Tauri',
      ),
    },
  ]
}

async function lockfileTarget(version) {
  const source = await readFile(files.lock, 'utf8')
  let lock
  try {
    lock = JSON.parse(source)
  } catch (error) {
    throw new Error(`package-lock.json is not valid JSON: ${error.message}`, { cause: error })
  }
  const root = lock.packages?.['']
  if (!root || typeof root !== 'object') {
    throw new Error('package-lock.json must contain a root package entry.')
  }
  const expected = JSON.stringify(
    { ...lock, version, packages: { ...lock.packages, '': { ...root, version } } },
    null,
    2,
  ) + '\n'
  return {
    label: 'package-lock.json',
    file: files.lock,
    current: source,
    expected,
  }
}

async function main() {
  const rootPackage = await readJson(files.package, 'package.json')

  const desktopVersion = requireVersion(rootPackage.version, 'package.json')
  const targets = await desktopTargets(desktopVersion)
  targets.push(await lockfileTarget(desktopVersion))
  const stale = targets.filter((target) => target.current !== target.expected)

  if (mode === 'check' && stale.length > 0) {
    throw new Error(
      `Desktop version ${desktopVersion} is not synchronized in: ${stale.map((target) => target.label).join(', ')}. ` +
        'Run npm run version:sync.',
    )
  }

  if (mode === 'sync') {
    await Promise.all(
      stale.map((target) => writeFile(target.file, target.expected, 'utf8')),
    )
    console.log(
      stale.length === 0
        ? `Desktop version ${desktopVersion} is already synchronized.`
        : `Synchronized desktop version ${desktopVersion} in ${stale.length} file(s).`,
    )
  } else {
    console.log(`Desktop version ${desktopVersion} is consistent.`)
  }

  console.log('The browser extension has an independent version contract.')
  console.log('The API deployment version is independent and is not changed by this command.')
}

main().catch((error) => {
  console.error(`Version contract failed: ${error.message}`)
  process.exitCode = 1
})
