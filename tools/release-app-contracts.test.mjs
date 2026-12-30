import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import test from 'node:test'

import { nativeChecks } from './check-native-desktop.mjs'

const root = join(import.meta.dirname, '..')
const releaseWorkflows = ['release-early-access.yml', 'release-linux-early-access.yml']
const readWorkflow = (name) => readFileSync(join(root, '.github', 'workflows', name), 'utf8').replaceAll('\r\n', '\n').replaceAll(/^ *#.*\n/gm, '')

function jobs(workflow) {
  const body = workflow.slice(workflow.indexOf('\njobs:\n') + '\njobs:\n'.length)
  return new Map(body.split(/\n(?= {2}[a-z][a-z0-9-]*:\n)/).map((job) => [job.match(/^\s*([a-z][a-z0-9-]*):/)[1], job]))
}

const steps = (job) => job.split(/\n(?= {6}- )/).slice(1)

const needsOf = (job) => (job.match(/\n {4}needs: \[?([^\]\n]+)\]?\n/)?.[1] ?? '').split(',').map((entry) => entry.trim()).filter(Boolean)

test('every job of both release workflows waits for the gate', () => {
  for (const workflow of releaseWorkflows) {
    const all = jobs(readWorkflow(workflow))
    assert.equal([...all.keys()][0], 'gate')
    const waits = (name, seen = new Set()) => name === 'gate' || needsOf(all.get(name)).some((entry) => !seen.has(entry) && waits(entry, new Set([...seen, name])))
    for (const name of all.keys()) assert.ok(waits(name), `${workflow} ${name} does not wait for the gate`)
  }
})

const updateBuildCheck = /\n {8}run: node tools\/refuse-insecure-update-build\.mjs\s*$/
const nativeSettings = (system, program) => new RegExp(`\\n {10}node tools/native-release-settings\\.mjs ${system}\\n {10}npm run desktop:lattice:bundle\\n {10}node tools/native-release-settings\\.mjs ${system} src-lattice/target/bundle/release/${program}\\s*$`)
const inSession = 'bash tools/run-in-login-session\\.sh xvfb-run -a node tools'
const packageGate = (format, suffix, out, previous = '') => new RegExp(`\\n {10}${inSession}/linux-shipped-package-gate\\.mjs \\\\\\n +--format ${format} \\\\\\n +--package "\\$\\(ls release-packages/\\*\\.${suffix}\\)" \\\\\\n${previous} +--out ${out}\\s*$`)
const upgraded = ' +--previous "\\$\\(ls previous-release/\\*\\.deb\\)" \\\\\\n +--previous-sums previous-release/SHA256SUMS-linux \\\\\\n'

const required = {
  'release-early-access.yml': {
    'vault-compatibility': [
      /\n {8}run: node tools\/build-native-test-app\.mjs\s*$/,
      new RegExp(`${inSession}/run-vault-restore-gate\\.mjs \\\\\\n +--binary src-lattice/target/test-bridge/app/sesame --out vault-compatibility\\n[\\s\\S]*\\n +node tools/run-vault-restore-gate\\.mjs \\\\\\n +--binary src-lattice/target/test-bridge/app/sesame\\.exe --out vault-compatibility\\n`),
    ],
    'native-tests': [/\n {8}run: npm run desktop:lattice:ci\s*$/],
    build: [
      /run: npm run release:check\s*$/,
      /run: node tools\/create-sbom\.mjs\s*$/,
      /supply-chain:sbom:audit -- --sbom "release-evidence\/sesame-\$version\.cdx\.json"\s*$/,
      /run: node tools\/windows-installer-digest\.mjs record release-packages\s*$/,
      nativeSettings('windows', 'sesame-lattice\\.exe'),
    ],
    'test-update': [
      /previous-linux-release\.mjs --platform windows [\s\S]*gh release download "\$tag"[^\n]* --pattern SHA256SUMS --dir previous-release\s*$/,
      /\n {10}installer="release-input\/release-packages\/nsis\/\$EXPECTED_INSTALLER"\n {10}echo "\$EXPECTED_SHA256 \*\$installer" \| sha256sum --check --strict\n {10}node tools\/test-app-update\.mjs \\\n +--previous "\$\(ls previous-release\/\*-setup\.exe\)" \\\n +--previous-sums previous-release\/SHA256SUMS \\\n +--package "\$installer" \\\n +--out windows-update-evidence\s*$/,
    ],
  },
  'release-linux-early-access.yml': {
    'build-and-test': [
      /run: npm run release:check\s*$/,
      /run: node tools\/create-sbom\.mjs\s*$/,
      /linux-package-digests\.mjs record release-packages deb rpm\s*$/,
      /linux-package-digests\.mjs record release-packages appimage\s*$/,
      nativeSettings('linux', 'sesame-lattice'),
    ],
    'native-tests': [/\n {8}run: npm run desktop:lattice:ci\s*$/],
    'test-packages': [
      /gh release download "\$tag"/,
      /prepare-linux-release-evidence\.mjs/,
      packageGate('deb', 'deb', 'linux-shipped-evidence'),
      packageGate('deb', 'deb', 'linux-deb-upgrade-evidence', upgraded),
      packageGate('rpm', 'rpm', 'linux-rpm-shipped-evidence'),
      packageGate('appimage', 'AppImage', 'linux-appimage-shipped-evidence'),
      new RegExp(`\\n {10}for kind in deb rpm AppImage; do\\n {12}${inSession}/test-app-update\\.mjs \\\\\\n +--previous "\\$\\(ls previous-release/\\*\\.\\$kind\\)" \\\\\\n +--previous-sums previous-release/SHA256SUMS-linux \\\\\\n +--package "\\$\\(ls release-packages/\\*\\.\\$kind\\)" \\\\\\n +--out linux-update-evidence\\n {10}done\\s*$`),
      /supply-chain:sbom:audit -- --sbom "release-evidence\/sesame-\$version\.cdx\.json"\s*$/,
      new RegExp(`\\n +node tools/build-native-test-app\\.mjs --deb\\n +${inSession}/linux-installed-package-gate\\.mjs \\\\\\n +--package "\\$\\(ls src-lattice/target/test-bridge/bundle/deb/\\*\\.deb\\)" \\\\\\n +--out linux-vault-evidence\\s*$`),
    ],
  },
}

const signingWaitsFor = {
  'release-early-access.yml': ['build', 'test-update', 'native-tests'],
  'release-linux-early-access.yml': ['build-and-test', 'test-packages', 'native-tests'],
}
const jobsThatPack = { 'release-early-access.yml': 'build', 'release-linux-early-access.yml': 'build-and-test' }
const testBuild = /test-bridge|build-native-test-app/
const aboutTheApp = /desktop:lattice|app-update|native-release-settings|build-native-test-app|npx tauri build/

function releaseProblems(workflow, text) {
  const problems = []
  const all = jobs(text)
  if (/continue-on-error/.test(text)) problems.push('a step or a job may fail')
  for (const [name, job] of all) {
    const head = job.split('\n    steps:\n')[0]
    if (/\n {4}if:/.test(head)) problems.push(`${name} may be skipped`)
  }
  for (const name of signingWaitsFor[workflow]) {
    if (!needsOf(all.get('sign-and-attest')).includes(name)) problems.push(`signing does not wait for ${name}`)
  }
  if (testBuild.test(all.get(jobsThatPack[workflow]))) problems.push('the job that packs the release also makes a test build')
  for (const [name, wanted] of Object.entries(required[workflow])) {
    const list = steps(all.get(name))
    for (const pattern of wanted) {
      const matching = list.filter((step) => pattern.test(step))
      if (matching.length !== 1) problems.push(`${name} runs ${pattern} ${matching.length} times`)
      if (matching.some((step) => /\n {8}if:/.test(step))) problems.push(`${name} may skip ${pattern}`)
    }
    for (const step of list) {
      if (aboutTheApp.test(step) && !wanted.some((pattern) => pattern.test(step))) problems.push(`${name} runs ${step.trim().split('\n')[0]}, which this contract does not know`)
    }
  }
  return problems
}

test('both release workflows run every gate of the app', () => {
  for (const workflow of releaseWorkflows) assert.deepEqual(releaseProblems(workflow, readWorkflow(workflow)), [], workflow)
})

test('a release step that is dropped, skipped or weakened is noticed', () => {
  const change = (from, to) => (text) => {
    assert.ok(text.includes(from), `the sample does not apply to ${from}`)
    return text.replace(from, () => to)
  }
  const withoutStep = (title) => (text) => {
    const step = text.split(/\n(?= {6}- )/).find((entry) => entry.startsWith(`      - name: ${title}\n`))?.split(/\n\n(?= {2}[a-z])/)[0]
    assert.ok(step, `no step is called ${title}`)
    return text.replace(`${step.trimEnd()}\n`, () => '')
  }
  const inJob = (name, edit) => (text) => {
    const job = jobs(text).get(name)
    return text.replace(job, () => edit(job))
  }
  const windows = 'release-early-access.yml'
  const linux = 'release-linux-early-access.yml'
  const samples = {
    'the vault proof is dropped': [windows, withoutStep('Restore every historical fixture through the app')],
    'the tests are dropped': [windows, withoutStep('Check and test every edition of the native app')],
    'signing starts before the tests end': [windows, change('needs: [build, test-update, native-tests]', 'needs: [build, test-update]')],
    'signing starts before the update is proven': [windows, change('needs: [build, test-update, native-tests]', 'needs: [build, native-tests]')],
    'the Windows update from the published app is dropped': [windows, withoutStep('Prove that updating the published app keeps the vault')],
    'the Windows update proof tries an installer nobody recorded': [windows, change('          echo "$EXPECTED_SHA256 *$installer" | sha256sum --check --strict\n', '')],
    'the Windows update proof tries the published installer again': [windows, change('--package "$installer"', '--package "$(ls previous-release/*-setup.exe)"')],
    'the Linux signing starts before the tests end': [linux, change('needs: [build-and-test, test-packages, native-tests]', 'needs: [build-and-test, test-packages]')],
    'the tests may be skipped as a job': [linux, inJob('native-tests', change('    runs-on:', '    if: false\n    runs-on:'))],
    'the tests may fail': [linux, inJob('native-tests', change('    runs-on:', '    continue-on-error: true\n    runs-on:'))],
    'the tests may be skipped as a step': [linux, change('        run: npm run desktop:lattice:ci', '        if: false\n        run: npm run desktop:lattice:ci')],
    'the rpm is not tested': [linux, withoutStep('Prove the shipped rpm installs, launches, and unregisters')],
    'the AppImage is tested outside a login session': [linux, change(`${'          '}bash tools/run-in-login-session.sh xvfb-run -a node tools/linux-shipped-package-gate.mjs \\\n            --format appimage`, `${'          '}xvfb-run -a node tools/linux-shipped-package-gate.mjs \\\n            --format appimage`)],
    'the deb leaves its evidence elsewhere': [linux, change('            --out linux-shipped-evidence\n\n      - name: Fetch', '            --out elsewhere\n\n      - name: Fetch')],
    'the upgrade is dropped': [linux, withoutStep('Prove the shipped deb upgrades from the newest older published release')],
    'the update from the published app is dropped': [linux, withoutStep('Prove that updating the published app keeps the vault')],
    'the update proof leaves out a package': [linux, change('for kind in deb rpm AppImage; do', 'for kind in deb rpm; do')],
    'the update proof starts from a package without its published checksums': [linux, change('--previous "$(ls previous-release/*.$kind)" \\\n              --previous-sums previous-release/SHA256SUMS-linux', '--previous "$(ls previous-release/*.$kind)" \\\n              --previous-sums own-sums')],
    'the update proof tests another package': [linux, change('--package "$(ls release-packages/*.$kind)"', '--package "$(ls previous-release/*.$kind)"')],
    'the vault lifecycle is dropped': [linux, withoutStep('Prove the installed package vault lifecycle')],
    'the Linux dependencies are not audited': [linux, withoutStep('Audit the locked SBOM against OSV advisories')],
    'the Windows dependencies are not audited': [windows, withoutStep('Audit the locked SBOM against OSV advisories')],
    'the settings of the installer are not checked after the build': [windows, change('          node tools/native-release-settings.mjs windows src-lattice/target/bundle/release/sesame-lattice.exe\n', '')],
    'the settings of the packages are not checked before the build': [linux, change('          node tools/native-release-settings.mjs linux\n', '')],
    'the inventory is not written': [windows, withoutStep('Generate the reviewed dependency evidence')],
    'a test build is made beside the release packages': [linux, inJob('build-and-test', change('      - run: npm ci\n', '      - run: npm ci\n\n      - run: node tools/build-native-test-app.mjs\n'))],
    'an unknown step about the app appears': [windows, inJob('build', change('      - name: Record the installer digest', '      - run: npm run desktop:lattice:installer\n\n      - name: Record the installer digest'))],
  }
  for (const [label, [workflow, edit]] of Object.entries(samples)) {
    const before = readWorkflow(workflow)
    const after = edit(before)
    assert.notEqual(after, before, `the sample changed nothing: ${label}`)
    assert.ok(releaseProblems(workflow, after).length > 0, `${label}, and the contract accepted it`)
  }
})

test('every pull request that touches the app opens the older vaults before a release does', () => {
  const ci = jobs(readWorkflow('ci.yml'))
  const installed = steps(ci.get('linux-installed'))
  assert.equal(installed.filter((step) => new RegExp(`\\n {10}node tools/build-native-test-app\\.mjs --deb\\n {10}${inSession}/linux-installed-package-gate\\.mjs \\\\\\n +--package "\\$\\(ls src-lattice/target/test-bridge/bundle/deb/\\*\\.deb\\)" \\\\\\n +--out linux-package-evidence\\s*$`).test(step)).length, 1)
  assert.equal(installed.filter((step) => new RegExp(`\\n {10}${inSession}/run-vault-restore-gate\\.mjs \\\\\\n +--binary src-lattice/target/test-bridge/app/sesame --out linux-package-evidence/restored\\s*$`).test(step)).length, 1)
  assert.doesNotMatch(installed.join('\n'), /^ {8}if:|continue-on-error/m)
  const windows = steps(ci.get('windows-update')).filter((step) => /run-vault-restore-gate\.mjs/.test(step))
  assert.equal(windows.length, 1)
  assert.match(windows[0], /\n {10}node tools\/build-native-test-app\.mjs\n {10}node tools\/run-vault-restore-gate\.mjs \\\n +--binary src-lattice\/target\/test-bridge\/app\/sesame\.exe --out windows-restored-vaults\s*$/)
  assert.doesNotMatch(windows[0], /\bif:|continue-on-error/)
})

test('every shipped build of the native app follows the update transport check', () => {
  for (const workflow of releaseWorkflows) {
    const list = steps(jobs(readWorkflow(workflow)).get(jobsThatPack[workflow]))
    const build = list.findIndex((step) => /desktop:lattice:bundle/.test(step))
    assert.match(list[build - 1], updateBuildCheck, workflow)
  }
})

test('the native checks cover the code everyone gets, the shipped edition and the test edition', () => {
  const commands = nativeChecks.map((check) => check.join(' '))
  for (const command of [
    'fmt --manifest-path src-lattice/Cargo.toml --check',
    'clippy --manifest-path src-lattice/Cargo.toml --locked --all-targets -- -D warnings',
    'clippy --manifest-path src-lattice/Cargo.toml --locked --no-default-features --features gpu --all-targets -- -D warnings',
    'clippy --manifest-path src-lattice/Cargo.toml --locked -p sesame-lattice --no-default-features --features gpu,test-bridge --all-targets -- -D warnings',
    'test --manifest-path src-lattice/Cargo.toml --locked --no-fail-fast',
    'test --manifest-path src-lattice/Cargo.toml --locked -p sesame-lattice --no-default-features --features gpu --no-fail-fast',
    'test --manifest-path src-lattice/Cargo.toml --locked -p sesame-lattice --no-default-features --features gpu,test-bridge --no-fail-fast test_bridge',
  ]) assert.ok(commands.includes(command), command)
  const scripts = JSON.parse(readFileSync(join(root, 'package.json'), 'utf8')).scripts
  assert.equal(scripts['desktop:lattice:ci'], 'node tools/check-native-desktop.mjs')
  assert.equal(readWorkflow('ci.yml').match(/run: npm run desktop:lattice:ci\n/g).length, 2)
})

test('a proof that runs in a login session still knows the commit and the run it belongs to', { skip: process.platform === 'linux' ? false : 'the session helper is only used on Linux' }, () => {
  const copy = mkdtempSync(join(tmpdir(), 'sesame-login-session-'))
  try {
    writeFileSync(join(copy, 'sudo'), '#!/usr/bin/env bash\nprintf "%s\\n" "$@"\n', { mode: 0o755 })
    const known = { GITHUB_SHA: 'a'.repeat(40), GITHUB_RUN_ID: '123', GITHUB_WORKFLOW_REF: 'example/example/.github/workflows/example.yml@refs/tags/v1.2.3' }
    const { stdout, status } = spawnSync('bash', [join(root, 'tools', 'run-in-login-session.sh'), 'true'], {
      env: { PATH: `${copy}:${process.env.PATH}`, HOME: copy, ...known, GITHUB_TOKEN: 'fictional', GH_TOKEN: 'fictional' },
      encoding: 'utf8',
    })
    assert.equal(status, 0)
    for (const [name, value] of Object.entries(known)) assert.ok(stdout.includes(`--setenv=${name}=${value}\n`), `${name} is lost`)
    assert.doesNotMatch(stdout, /TOKEN/)
  } finally {
    rmSync(copy, { recursive: true, force: true })
  }
})
