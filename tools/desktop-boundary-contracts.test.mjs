import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { readFileSync, readdirSync, statSync } from 'node:fs'
import { dirname, join, relative, resolve } from 'node:path'
import test from 'node:test'
import { fileURLToPath } from 'node:url'

const root = dirname(dirname(fileURLToPath(import.meta.url)))
const read = (...parts) => readFileSync(join(root, ...parts), 'utf8')

function filesUnder(directory) {
  return readdirSync(directory).flatMap((name) => {
    const path = join(directory, name)
    if (statSync(path).isDirectory()) {
      if (name === 'target' || name === 'node_modules') return []
      return filesUnder(path)
    }
    return [path]
  })
}

test('the boundary carries every tool the standalone gate executes', () => {
  const boundary = JSON.parse(read('desktop-boundary.json'))
  const pkg = JSON.parse(read('package.json'))
  const inBoundary = (relative) =>
    boundary.files.includes(relative) ||
    boundary.directories.some((directory) => relative.startsWith(`${directory}/`))

  const closure = new Set(['desktop:ci'])
  for (const name of closure) {
    for (const next of (pkg.scripts[name] ?? '').matchAll(/npm run ([a-z:.-]+)/g)) closure.add(next[1])
  }

  const referenced = new Set()
  for (const config of ['vite.config.ts', 'vitest.config.ts']) {
    for (const match of read(config).matchAll(/from\s+['"](\.\.?\/[^'"]+\.mjs)['"]/g)) {
      const imported = relative(root, resolve(root, match[1])).replaceAll('\\', '/')
      assert.ok(inBoundary(imported), `${config} imports ${imported} outside the standalone boundary`)
    }
  }
  for (const name of closure) {
    for (const match of (pkg.scripts[name] ?? '').matchAll(/(tools\/[A-Za-z0-9._/-]+\.mjs)/g)) referenced.add(match[1])
  }
  for (const relative of referenced) {
    assert.ok(inBoundary(relative), `${relative} is executed by the standalone gate but is not in desktop-boundary.json`)
  }

  for (const file of ['tools/rust-source-scan.mjs', 'tools/rust-source-scan-contracts.test.mjs', 'tools/desktop-commands.json']) {
    assert.ok(inBoundary(file), `${file} is part of the policy contract but is not in desktop-boundary.json`)
  }
  const suites = boundary.files.filter((file) => file.startsWith('tools/') && file.endsWith('.test.mjs'))
  for (const suite of suites) {
    for (const match of read(suite).matchAll(/['"`](tools\/[A-Za-z0-9._/-]+\.mjs)['"`]/g)) {
      assert.ok(inBoundary(match[1]), `${suite} executes ${match[1]} but it is not in desktop-boundary.json`)
    }
    for (const match of read(suite).matchAll(/['"]tools['"],\s*['"]([^'"]+)['"]/g)) {
      assert.ok(inBoundary(`tools/${match[1]}`), `${suite} reads tools/${match[1]} but it is not in desktop-boundary.json`)
    }
    for (const match of read(suite).matchAll(/from\s+['"](\.\.?\/[^'"]+\.mjs)['"]/g)) {
      const imported = relative(root, resolve(root, 'tools', match[1])).replaceAll('\\', '/')
      assert.ok(inBoundary(imported), `${suite} imports ${imported} but it is not in desktop-boundary.json`)
    }
  }
})

test('the desktop repository owns a closed standalone command surface', () => {
  const boundary = JSON.parse(read('desktop-boundary.json'))
  assert.equal(boundary.schemaVersion, 1)
  for (const directory of boundary.directories) {
    assert.ok(statSync(join(root, directory)).isDirectory(), `${directory} is not an owned directory`)
  }
  for (const file of boundary.files) {
    assert.ok(statSync(join(root, file)).isFile(), `${file} is not an owned file`)
  }
  const forbidden = ['website', 'admin', 'backend', 'extensions']
  for (const path of [...boundary.directories, ...boundary.files]) {
    assert.ok(!forbidden.some((part) => path === part || path.startsWith(`${part}/`)), `${path} belongs to a former sibling product`)
  }

  const pkg = JSON.parse(read('package.json'))
  assert.equal(pkg.scripts['desktop:version:check'], 'node tools/version-contract.mjs check')
  // Flat glob: tools/cross-repo/ suites read former sibling products.
  assert.equal(pkg.scripts['desktop:contracts'], 'npm run contracts')
  assert.match(pkg.scripts.contracts, /node --test "tools\/\*-contracts\.test\.mjs"/)
  assert.doesNotMatch(pkg.scripts.contracts, /tools\/\*\*/)
  assert.match(pkg.scripts['desktop:ci'], /^npm run desktop:ci:web && /)
  assert.match(pkg.scripts['desktop:ci:web'], /desktop:version:check/)
  assert.match(pkg.scripts['desktop:ci:web'], /desktop:lint:js/)
  assert.match(pkg.scripts['desktop:ci:web'], /desktop:dependency:admission/)
  assert.match(pkg.scripts['desktop:ci:web'], /desktop:contracts/)
  assert.match(pkg.scripts['desktop:ci:web'], /desktop:check/)
  assert.match(pkg.scripts['desktop:ci:web'], /desktop:build/)
  assert.match(pkg.scripts['desktop:ci'], /desktop:lint:rust/)
  assert.match(pkg.scripts['desktop:ci'], /desktop:test:rust/)
  assert.equal(pkg.scripts['desktop:test:rust:release'], 'cargo test --manifest-path src-tauri/Cargo.toml --locked --release -p sesame-app --features test-support --lib -- release presence secret_save erase_gate trash_purge imports_tests', 'the master password checks no longer run in a release build')
  assert.match(pkg.scripts['desktop:ci'], /npm run desktop:test:rust && npm run desktop:test:rust:release && /)
  assert.equal(pkg.scripts['desktop:test:rust:sync'], undefined)
  assert.match(pkg.scripts['desktop:lint:rust'], /cargo fmt --manifest-path src-tauri\/Cargo\.toml --all --check/)
  assert.match(pkg.scripts['desktop:lint:rust'], /cargo clippy --manifest-path src-tauri\/Cargo\.toml --all-targets --locked/)
  assert.match(pkg.scripts['desktop:test:rust'], /cargo test --manifest-path src-tauri\/Cargo\.toml --locked$/)
  assert.equal(pkg.scripts['desktop:test:glib'], 'node tools/test-glib-patches.mjs')
  const glib = read('tools', 'test-glib-patches.mjs')
  assert.match(glib, /process\.platform !== 'linux'/)
  assert.match(glib, /'test', '--manifest-path', 'src-tauri\/Cargo\.toml', '--release', '--test', 'glib_patch', '--locked'/)
  assert.match(read('src-tauri', 'tests', 'glib_patch.rs'), /^#!\[cfg\(target_os = "linux"\)\]/)
  assert.doesNotMatch(pkg.scripts['desktop:ci'], /website|admin|backend|extension:/)
  assert.match(pkg.scripts['release:bundle:linux:unsigned'], /^npm run desktop:linux:bundle-prerequisites/)
  assert.match(pkg.scripts['release:bundle:linux:unsigned'], /createUpdaterArtifacts":false/)
  assert.match(pkg.scripts['release:bundle:windows:unsigned'], /tauri build --bundles nsis -- --locked$/)
  const browserHost = read('tools', 'browser-host.mjs')
  const sidecarArgs = browserHost.slice(browserHost.indexOf('const args ='), browserHost.indexOf("spawnSync('cargo'"))
  assert.match(sidecarArgs, /'--locked'/, 'the browser host sidecar build must pass cargo --locked')
  assert.equal(pkg.scripts['desktop:linux:prerequisites'], 'node tools/check-linux-prerequisites.mjs')
  assert.equal(pkg.scripts['desktop:linux:bundle-prerequisites'], 'node tools/check-linux-prerequisites.mjs --bundle')
  assert.equal(pkg.scripts['desktop:linux:dev'], 'npm run desktop:linux:prerequisites && npm run tauri:dev:browser')
  assert.equal(pkg.scripts['tauri:dev:browser'], 'npm run desktop:host:stage && tauri dev')

  const workflowPath = boundary.files.find((file) => file.startsWith('.github/workflows/'))
  assert.ok(workflowPath, 'the boundary manifest declares no owned workflow')
  const workflow = read(...workflowPath.split('/'))
  assert.match(workflow, /node-version-file: \.node-version/)
  assert.match(workflow, /npm ci/)
  assert.match(workflow, /npm run desktop:ci/)
})

test('the npm intake policy is pinned and the runner must read it', () => {
  const policy = read('.npmrc')
  for (const line of ['ignore-scripts=true', 'allow-git=none', 'audit-level=high', 'min-release-age=7']) {
    assert.ok(policy.split(/\r?\n/).includes(line), `.npmrc no longer pins ${line}`)
  }

  const workflow = read('.github', 'workflows', 'ci.yml')
  const lint = workflow.slice(workflow.indexOf('  lint:'), workflow.indexOf('  typecheck:'))
  for (const key of ['ignore-scripts', 'allow-git', 'audit-level', 'min-release-age']) {
    assert.match(lint, new RegExp(`npm config get ${key}\\b`), `CI does not require npm to read ${key}`)
  }
})

test('desktop code and owned checks do not read a former product sibling', () => {
  const sourceFiles = [
    ...filesUnder(join(root, 'src')),
    ...filesUnder(join(root, 'src-tauri', 'src')),
    ...filesUnder(join(root, 'src-tauri', 'sesame-app', 'src')),
    ...filesUnder(join(root, 'src-tauri', 'tests')),
    join(root, 'vite.config.ts'),
    join(root, 'vitest.config.ts'),
    join(root, 'tools', 'version-contract.mjs'),
  ]
  const siblingRead = /(?:include_(?:str|bytes)!|read_to_string|readFileSync|readFile|new URL)[^\n]*(?:\.\.\/)+(?:backend|website|admin|extensions)(?:\/|\\)/
  const offenders = sourceFiles
    .filter((path) => siblingRead.test(readFileSync(path, 'utf8')))
    .map((path) => relative(root, path).replaceAll('\\', '/'))
  assert.deepEqual(offenders, [], `desktop code reads a former sibling:\n${offenders.join('\n')}`)
})

test('the application policy module does not depend on the desktop host', () => {
  const directory = join(root, 'src-tauri', 'sesame-app', 'src', 'application')
  assert.ok(statSync(directory).isDirectory(), 'the application module is missing')
  assert.match(read('src-tauri', 'sesame-app', 'src', 'lib.rs'), /^pub mod application;$/m)
  assert.match(
    read('src-tauri', 'src', 'lib.rs'),
    /pub\(crate\) use sesame_app::\{application,/,
    'the desktop crate no longer re-exports the application module',
  )

  const files = filesUnder(directory)
  assert.ok(files.length > 0, 'the application module contains no files')
  const offenders = files
    .filter((path) => /tauri/i.test(readFileSync(path, 'utf8')))
    .map((path) => relative(root, path).replaceAll('\\', '/'))
  assert.deepEqual(
    offenders,
    [],
    `the application module mentions the desktop host:\n${offenders.join('\n')}`,
  )
  const layered = files
    .filter((path) => !/(?:^|[\\/])(?:tests|\w+_tests)\.rs$/.test(path))
    .filter((path) =>
      /crate::(?:commands|adapters|browser_fill)\b/.test(
        readFileSync(path, 'utf8').split('#[cfg(test)]')[0],
      ),
    )
    .map((path) => relative(root, path).replaceAll('\\', '/'))
  assert.deepEqual(
    layered,
    [],
    `the application module reaches into the command, adapter or browser host layer:\n${layered.join('\n')}`,
  )
})

test('the desktop effects adapter only performs effects and never calls back into the command layer', () => {
  const adapter = read('src-tauri', 'src', 'adapters', 'desktop_effects.rs').split('#[cfg(test)]')[0]
  assert.doesNotMatch(adapter, /crate::commands\b/, 'the effects adapter calls into the command layer')
  assert.doesNotMatch(adapter, /record_success|mark_pin_throttle_loaded|pin_guard/, 'the effects adapter changes the PIN attempt budget')
  const unlock = read('src-tauri', 'sesame-app', 'src', 'application', 'unlock.rs')
  assert.match(unlock, /pub fn establish_pin_throttle_state\(/)
  assert.match(unlock, /pub fn discard_pin_throttle_state\(/)
})

test('desktop Sync fixtures are digest-bound local snapshots', () => {
  const contractRoot = join(root, 'src-tauri', 'contracts', 'sync', 'v3')
  const source = JSON.parse(readFileSync(join(contractRoot, 'source.json'), 'utf8'))
  assert.equal(source.schemaVersion, 1)
  assert.match(source.sourceCommit, /^(?:[0-9a-f]{40}|unpublished)$/)
  assert.deepEqual(source.sourcePaths, { 'v3-fixture.json': 'internal/syncproto/testdata/v3-fixture.json', 'wire-fixture.json': 'internal/syncv3http/testdata/wire-fixture.json' })
  assert.deepEqual(Object.keys(source.files).sort(), ['v3-fixture.json', 'wire-fixture.json'])
  for (const [name, expected] of Object.entries(source.files)) {
    const actual = createHash('sha256').update(readFileSync(join(contractRoot, name))).digest('hex')
    assert.equal(actual, expected, `${name} no longer matches its recorded source digest`)
  }

  const rust = read('src-tauri', 'sesame-sync', 'src', 'v3_contract_tests.rs')
  for (const name of Object.keys(source.files)) assert.match(rust, new RegExp(name.replaceAll('.', '\\.')))
  assert.doesNotMatch(rust, /\.\.\/backend\/internal\/syncproto\/testdata/)
})

// A command missing from the ACL compiles, ships, and is then denied at runtime.
// Nothing else in the build compares the two lists, so this does.
test('every registered command is reachable through a permission group', () => {
  const lib = read('src-tauri', 'src', 'lib.rs')
  const handler = lib.slice(lib.indexOf('generate_handler!'))
  const registered = [...handler.matchAll(/(?:commands|desktop_settings)::([a-z0-9_]+)\s*,/g)].map((match) => match[1])
  assert.ok(registered.length > 50, `expected the full command surface, found ${registered.length}`)

  const permissions = read('src-tauri', 'permissions', 'desktop.toml')
  const allowed = new Set([...permissions.matchAll(/"([a-z0-9_]+)"/g)].map((match) => match[1]))

  const unreachable = registered.filter((command) => !allowed.has(command))
  assert.deepEqual(
    unreachable,
    [],
    `these commands are registered but no permission group allows them: ${unreachable.join(', ')}`,
  )
})

// `node --test` exits 0 when a glob matches no file and when a file declares no
// test, so a renamed or emptied suite would otherwise pass by checking nothing.
test('desktop:contracts schedules every tool suite and no empty one', () => {
  const present = readdirSync(join(root, 'tools'), { withFileTypes: true })
    .filter((entry) => entry.isFile() && entry.name.endsWith('.test.mjs'))
    .map((entry) => `tools/${entry.name}`)
  assert.ok(present.length > 0, 'tools/ contains no test suites')

  const pkg = JSON.parse(read('package.json'))
  const glob = '"tools/*-contracts.test.mjs"'
  assert.ok(pkg.scripts.contracts.includes(glob), 'the contracts script no longer declares the flat -contracts glob')
  const explicit = [...pkg.scripts.contracts.matchAll(/(tools\/[A-Za-z0-9._/-]+\.test\.mjs)/g)].map((match) => match[1])
  const globbed = present.filter((file) => /-contracts\.test\.mjs$/.test(file))
  const scheduled = new Set([...explicit, ...globbed])

  assert.deepEqual(
    present.filter((file) => !scheduled.has(file)),
    [],
    `these suites exist but desktop:contracts never runs them: ${present.filter((file) => !scheduled.has(file)).join(', ')}`,
  )
  assert.deepEqual(
    [...scheduled].filter((file) => !present.includes(file)),
    [],
    `desktop:contracts schedules suites that do not exist: ${[...scheduled].filter((file) => !present.includes(file)).join(', ')}`,
  )

  for (const file of present) {
    assert.match(read(...file.split('/')), /\btest\(/, `${file} declares no test, so it passes without checking anything`)
  }
})

test('no npm script passes by announcing a skip', () => {
  const pkg = JSON.parse(read('package.json'))
  const skippers = Object.entries(pkg.scripts)
    .filter(([, command]) => /skip-with-message/.test(command))
    .map(([name]) => name)
  assert.deepEqual(
    skippers,
    [],
    `these scripts report a pass without checking anything: ${skippers.join(', ')}`,
  )
})

test('test acceleration preserves application checks and release profiles', () => {
  const manifest = read('src-tauri', 'Cargo.toml')
  const profiles = [...manifest.matchAll(/^\[(profile\.[^\]]+)\]\s*\n([^[]*)/gm)]
  assert.deepEqual(profiles.map((match) => match[1]).sort(), [
    'profile.release',
    'profile.test.package.argon2',
    'profile.test.package.blake2',
  ])
  for (const [, name, settings] of profiles) {
    assert.equal(
      settings.trim(),
      name === 'profile.release' ? 'lto = true\nstrip = "symbols"\noverflow-checks = true' : 'opt-level = 3',
    )
  }
})

function withoutEvidenceUploadAlways(job) {
  return job.replace(/(\n\s+- uses: actions\/upload-artifact@[0-9a-f]{40} # v[\d.]+\n)\s+if: always\(\)\n/g, '$1')
}

function workflowJob(workflow, name) {
  const start = workflow.indexOf(`\n  ${name}:\n`)
  assert.notEqual(start, -1, `ci.yml has no ${name} job`)
  const rest = workflow.slice(start + 1)
  const next = rest.slice(1).search(/\n {2}[a-z-]+:\n|\n {2}# -{20,}\n/)
  return next === -1 ? rest : rest.slice(0, next + 1)
}

test('native CI waits for quick checks and runs every Rust test in one Windows job', () => {
  const workflow = read('.github', 'workflows', 'ci.yml')
  const windowsJobs = ['windows-js', 'windows-rust-lint', 'windows-rust-test', 'windows-installer']
  const linuxJobs = ['linux-rust', 'linux-bundles', 'linux-installed']
  for (const name of [...windowsJobs, ...linuxJobs]) {
    const job = workflowJob(workflow, name)
    assert.match(job, name === 'linux-bundles' ? /needs: \[lint, typecheck, webkit-runtime\]/ : /needs: \[lint, typecheck\]/, name)
    const gated = withoutEvidenceUploadAlways(job)
    assert.doesNotMatch(gated, /continue-on-error:|^\s+if:/m, name)
  }
  const fictional = '    steps:\n      - run: npm test\n\n      - uses: actions/upload-artifact@' + '0'.repeat(40) + ' # v7.0.2\n        if: always()\n        with:\n          name: x\n'
  const allowed = withoutEvidenceUploadAlways(fictional)
  assert.doesNotMatch(allowed, /^\s+if:/m, 'an evidence upload that runs after a failure is allowed')
  for (const skipped of [
    fictional.replace('if: always()', 'if: success()'),
    fictional.replace('- run: npm test\n', '- run: npm test\n        if: always()\n'),
    fictional.replace('upload-artifact', 'fictional-action'),
  ]) {
    const stripped = withoutEvidenceUploadAlways(skipped)
    assert.match(stripped, /^\s+if:/m, 'only an always() condition on an evidence upload may be allowed')
  }
  const windows = windowsJobs.map((name) => workflowJob(workflow, name)).join('\n')
  for (const script of ['desktop:version:check', 'desktop:lint:js', 'desktop:dependency:admission', 'desktop:contracts', 'desktop:check', 'desktop:lint:rust', 'desktop:test:rust']) {
    assert.match(windows, new RegExp(`run: npm run ${script}\\n`), script)
  }
  assert.match(workflowJob(workflow, 'windows-rust-test'), /run: npm run desktop:test:rust\n/)
  assert.doesNotMatch(workflow, /desktop:test:rust:sync|windows-rust-test-sync/)
  const linux = linuxJobs.map((name) => workflowJob(workflow, name)).join('\n')
  assert.match(linux, /cargo test --manifest-path src-tauri\/Cargo\.toml --locked\n/)
  assert.match(workflowJob(workflow, 'linux-rust'), /run: npm run desktop:test:rust:release\n/)
  assert.match(linux, /linux-installed-package-gate\.mjs/)
  assert.match(workflowJob(workflow, 'linux-bundles'), /run: npm run desktop:test:glib\n/)
  const config = JSON.parse(read('src-tauri', 'tauri.conf.json'))
  const pkg = JSON.parse(read('package.json'))
  assert.equal(config.build.beforeBuildCommand, 'npm run desktop:bundle:prepare')
  assert.match(pkg.scripts['desktop:bundle:prepare'], /npm run desktop:build/)
})

test('the required desktop checks pass only when every job behind them passed', () => {
  const workflow = read('.github', 'workflows', 'ci.yml')
  const expected = {
    desktop: ['windows-js', 'windows-rust-lint', 'windows-rust-test', 'windows-installer'],
    'desktop-linux': ['linux-rust', 'linux-bundles', 'linux-installed'],
  }
  for (const [name, workers] of Object.entries(expected)) {
    const job = workflowJob(workflow, name)
    assert.match(job, new RegExp(`needs: \\[${workers.join(', ')}\\]`), name)
    assert.match(job, /^\s+if: always\(\)$/m, `${name} must run even when a job behind it fails`)
    assert.match(job, /RESULTS: \$\{\{ join\(needs\.\*\.result, ' '\) \}\}/, name)
    assert.match(job, /test "\$result" = "success"/, name)
    assert.doesNotMatch(job, /continue-on-error:/, name)
  }
})

test('the supply chain job generates and audits the locked SBOM on every run', () => {
  const workflow = read('.github', 'workflows', 'ci.yml')
  const job = workflowJob(workflow, 'supply-chain')
  const generate = job.indexOf('run: npm run supply-chain:sbom\n')
  const audit = job.indexOf('npm run supply-chain:sbom:audit -- --sbom "release-evidence/sesame-$version.cdx.json"')
  assert.ok(generate >= 0, 'the supply chain job does not generate the locked SBOM')
  assert.ok(audit > generate, 'the supply chain job does not audit the generated locked SBOM')
})

test('the standalone boundary runs every part of the owned command in its own job', () => {
  const workflow = read('.github', 'workflows', 'boundary.yml')
  const owned = ['desktop:ci:web', 'desktop:lint:rust', 'desktop:test:rust', 'desktop:test:rust:release', 'desktop:test:glib']
  const matrix = workflow.slice(workflow.indexOf('matrix:'), workflow.indexOf('steps:'))
  for (const name of owned) assert.ok(matrix.includes(name), `the boundary matrix does not run ${name}`)
  assert.doesNotMatch(matrix, /desktop:test:rust:sync/)
  const pkg = JSON.parse(read('package.json'))
  for (const name of owned.slice(1)) assert.match(pkg.scripts['desktop:ci'], new RegExp(`npm run ${name}( |$)`), name)
  assert.equal(workflow.match(/matrix\.script/g).length, 1, 'the matrix value must reach the shell only through the environment')
  assert.match(workflow, /^ {10}BOUNDARY_SCRIPTS: \$\{\{ matrix\.script \}\}$/m)
  assert.match(workflow, /--script "\$BOUNDARY_SCRIPTS"$/m)
  assert.match(workflow, /^ {2}boundary:\n {4}needs: \[boundary-part\]\n {4}if: always\(\)$/m)
  assert.match(workflow, /test "\$RESULT" = "success"/)
})
