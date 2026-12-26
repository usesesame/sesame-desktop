import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import test from 'node:test'

import { nativeChecks } from './check-native-desktop.mjs'
import { chosenApp, chosenAppsFile, desktopApps, parseChosenApps, releasedPlatforms } from './release-app.mjs'

const root = join(import.meta.dirname, '..')
const releaseWorkflows = ['release-early-access.yml', 'release-linux-early-access.yml']
const readWorkflow = (name) => readFileSync(join(root, '.github', 'workflows', name), 'utf8').replaceAll('\r\n', '\n').replaceAll(/^ *#.*\n/gm, '')
const written = (chosen) => `${JSON.stringify(chosen, null, 2)}\n`

const refusedSettings = {
  'a missing file': [null, /cannot be read/],
  'an unknown app': [written({ linux: 'native', windows: 'Native' }), /unknown app for windows/],
  'an empty app': [written({ linux: '', windows: 'tauri' }), /unknown app for linux/],
  'a system that is not named': [written({ linux: 'native' }), /exactly linux and windows/],
  'a system that does not exist': [written({ linux: 'native', macos: 'native', windows: 'native' }), /exactly linux and windows/],
  'a list': [written(['native', 'native']), /exactly linux and windows/],
  'no value': ['null\n', /exactly linux and windows/],
  'text that is not JSON': ['native\n', /not JSON/],
  'a system that is named twice': ['{\n  "linux": "tauri",\n  "linux": "native",\n  "windows": "native"\n}\n', /repeats a system/],
}

function jobs(workflow) {
  const body = workflow.slice(workflow.indexOf('\njobs:\n') + '\njobs:\n'.length)
  return new Map(body.split(/\n(?= {2}[a-z][a-z0-9-]*:\n)/).map((job) => [job.match(/^\s*([a-z][a-z0-9-]*):/)[1], job]))
}

const steps = (job) => job.split(/\n(?= {6}- )/).slice(1)

function runGateStep(workflow, setting) {
  const step = steps(jobs(readWorkflow(workflow)).get('gate')).find((entry) => /release-app\.mjs/.test(entry))
  assert.ok(step, `${workflow} never reads which app it ships`)
  assert.doesNotMatch(step, /continue-on-error|\bif:/, `${workflow} can go on without the setting`)
  assert.match(step, /^ {6}- name: [^\n]+\n {8}id: app\n {8}run: node tools\/release-app\.mjs\s*$/)
  const copy = mkdtempSync(join(tmpdir(), 'sesame-release-app-'))
  try {
    for (const folder of ['tools', dirname(chosenAppsFile)]) mkdirSync(join(copy, folder))
    copyFileSync(join(root, 'tools', 'release-app.mjs'), join(copy, 'tools', 'release-app.mjs'))
    if (setting !== null) writeFileSync(join(copy, chosenAppsFile), setting)
    const output = join(copy, 'output')
    writeFileSync(output, '')
    const [command, ...args] = step.match(/run: (.+)\s*$/)[1].split(' ')
    assert.equal(command, 'node')
    const result = spawnSync(process.execPath, args, { cwd: copy, env: { ...process.env, GITHUB_OUTPUT: output }, encoding: 'utf8' })
    return { status: result.status, stderr: result.stderr, output: readFileSync(output, 'utf8') }
  } finally {
    rmSync(copy, { recursive: true, force: true })
  }
}

test('each system chooses its app on its own', () => {
  for (const linux of desktopApps) {
    for (const windows of desktopApps) {
      const setting = written({ linux, windows })
      assert.deepEqual(parseChosenApps(setting), { linux, windows })
      assert.deepEqual(parseChosenApps(setting.replaceAll('\n', '\r\n')), { linux, windows })
      for (const workflow of releaseWorkflows) {
        const { status, stderr, output } = runGateStep(workflow, setting)
        assert.equal(status, 0, stderr)
        assert.equal(output, `linux=${linux}\nwindows=${windows}\n`)
      }
    }
  }
})

test('neither release workflow goes on without a clear choice for both systems', () => {
  for (const [label, [setting, reason]] of Object.entries(refusedSettings)) {
    for (const workflow of releaseWorkflows) {
      const { status, stderr, output } = runGateStep(workflow, setting)
      assert.equal(status, 1, `${workflow} accepted ${label}`)
      assert.match(stderr, reason, label)
      assert.equal(output, '', `${workflow} passed an app on after ${label}`)
    }
  }
  assert.throws(() => chosenApp('macos'), /No app is chosen for macos/)
})

const needsOf = (job) => (job.match(/\n {4}needs: \[?([^\]\n]+)\]?\n/)?.[1] ?? '').split(',').map((entry) => entry.trim()).filter(Boolean)

test('both release workflows pass the choice on, and every later job waits for it', () => {
  for (const workflow of releaseWorkflows) {
    const all = jobs(readWorkflow(workflow))
    assert.equal([...all.keys()][0], 'gate')
    for (const platform of releasedPlatforms) {
      assert.match(all.get('gate'), new RegExp(`\n {4}outputs:\n(?: {6}[^\n]+\n)* {6}${platform}: \\$\\{\\{ steps\\.app\\.outputs\\.${platform} \\}\\}\n`), `${workflow} does not pass on the app for ${platform}`)
    }
    const waits = (name, seen = new Set()) => name === 'gate' || needsOf(all.get(name)).some((entry) => !seen.has(entry) && waits(entry, new Set([...seen, name])))
    for (const name of all.keys()) assert.ok(waits(name), `${workflow} ${name} does not wait for the gate`)
  }
})

const conditions = [
  [/^needs\.gate\.outputs\.(linux|windows) == '(native|tauri)'$/, ([, system, app], chosen) => chosen[system] === app],
  [/^needs\.gate\.outputs\[matrix\.platform\] == '(native|tauri)'$/, ([, app], chosen, platform) => chosen[platform] === app],
  [/^matrix\.platform == '(linux|windows)'$/, ([, system], chosen, platform) => platform === system],
]

function runs(step, chosen, platform) {
  const condition = step.match(/\n {8}if: ([^\n]+)/)?.[1]
  if (condition === undefined) return true
  for (const [form, holds] of conditions) {
    const match = condition.match(form)
    if (match) return holds(match, chosen, platform)
  }
  throw new Error(`a step runs under the unknown condition ${condition}`)
}

const updateBuildCheck = /\n {8}run: node tools\/refuse-insecure-update-build\.mjs\s*$/
const nativeSettings = (system, program) => new RegExp(`\\n {10}node tools/native-release-settings\\.mjs ${system}\\n {10}npm run desktop:lattice:bundle\\n {10}node tools/native-release-settings\\.mjs ${system} src-lattice/target/bundle/release/${program}\\s*$`)
const inSession = 'bash tools/run-in-login-session\\.sh xvfb-run -a node tools'
const onDisplay = '\\n {10}xvfb-run -a node tools'
const packageGate = (app, format, suffix, out, previous = '') => new RegExp(`${app === 'native' ? `\\n {10}${inSession}/linux-shipped-package-gate\\.mjs --native` : `${onDisplay}/linux-shipped-package-gate\\.mjs`} \\\\\\n +--format ${format} \\\\\\n +--package "\\$\\(ls release-packages/\\*\\.${suffix}\\)" \\\\\\n${previous} +--out ${out}\\s*$`)
const upgraded = ' +--previous "\\$\\(ls previous-release/\\*\\.deb\\)" \\\\\\n +--previous-sums previous-release/SHA256SUMS-linux \\\\\\n'
const packageGates = (app) => [
  packageGate(app, 'deb', 'deb', 'linux-shipped-evidence'),
  packageGate(app, 'deb', 'deb', 'linux-deb-upgrade-evidence', upgraded),
  packageGate(app, 'rpm', 'rpm', 'linux-rpm-shipped-evidence'),
  packageGate(app, 'appimage', 'AppImage', 'linux-appimage-shipped-evidence'),
]

const linuxUpdate = (candidate, out) => new RegExp(`\\n {10}for kind in deb rpm AppImage; do\\n {12}${inSession}/test-app-update\\.mjs \\\\\\n +--previous "\\$\\(ls previous-release/\\*\\.\\$kind\\)" \\\\\\n +--previous-sums previous-release/SHA256SUMS-linux \\\\\\n +--package "\\$\\(ls ${candidate}\\*\\.\\$kind\\)" \\\\\\n +--out ${out}\\n {10}done\\s*$`)

const windowsUpdate = (candidate) => new RegExp(`\\n {10}node tools/test-app-update\\.mjs \\\\\\n +--previous "\\$\\(ls previous-release/\\*-setup\\.exe\\)" \\\\\\n +--previous-sums previous-release/SHA256SUMS \\\\\\n +--package ${candidate} \\\\\\n +--out windows-update-evidence\\s*$`)

const required = {
  'release-early-access.yml': {
    'vault-compatibility': {
      native: [
        /\n {8}run: node tools\/build-native-test-app\.mjs\s*$/,
        new RegExp(`${inSession}/run-vault-restore-gate\\.mjs --native \\\\\\n +--binary src-lattice/target/test-bridge/app/sesame --out vault-compatibility\\n[\\s\\S]*\\n +node tools/run-vault-restore-gate\\.mjs --native \\\\\\n +--binary src-lattice/target/test-bridge/app/sesame\\.exe --out vault-compatibility\\n`),
      ],
      tauri: [/tauri build --features wdio/, /run-vault-restore-gate\.mjs --binary src-tauri\/target\/release\/sesame --out[\s\S]*run-vault-restore-gate\.mjs --binary src-tauri\/target\/release\/sesame\.exe --out/],
    },
    'native-tests': { native: [/\n {8}run: npm run desktop:lattice:ci\s*$/], tauri: [] },
    build: {
      both: [/run: npm run release:check\s*$/, /run: node tools\/create-sbom\.mjs --release windows\s*$/, /supply-chain:sbom:audit -- --sbom "release-evidence\/sesame-\$version\.cdx\.json"\s*$/, /run: node tools\/windows-installer-digest\.mjs record release-packages\s*$/],
      native: [nativeSettings('windows', 'sesame-lattice\\.exe')],
      tauri: [/npx tauri build --bundles nsis --config \$config -- --locked\s*$/],
    },
    'test-update': {
      both: [/previous-linux-release\.mjs --platform windows [\s\S]*gh release download "\$tag"[^\n]* --pattern SHA256SUMS --dir previous-release\s*$/],
      native: [windowsUpdate('"\\$installer"')],
      tauri: [],
    },
  },
  'release-linux-early-access.yml': {
    'build-and-test': {
      both: [/run: npm run release:check\s*$/, /run: node tools\/create-sbom\.mjs --release linux\s*$/, /linux-package-digests\.mjs record release-packages deb rpm\s*$/, /linux-package-digests\.mjs record release-packages appimage\s*$/],
      native: [nativeSettings('linux', 'sesame-lattice')],
      tauri: [/npx tauri build --bundles deb,rpm/, /npx tauri build --verbose --bundles appimage/, /strip-appimage-host-libs\.mjs/],
    },
    'native-tests': { native: [/\n {8}run: npm run desktop:lattice:ci\s*$/], tauri: [] },
    'test-packages': {
      both: [/gh release download "\$tag"/, /prepare-linux-release-evidence\.mjs/],
      native: [
        ...packageGates('native'),
        linuxUpdate('release-packages/', 'linux-update-evidence'),
        /supply-chain:sbom:audit -- --sbom "release-evidence\/sesame-\$version\.cdx\.json"\s*$/,
        new RegExp(`\\n +node tools/build-native-test-app\\.mjs --deb\\n +${inSession}/linux-installed-package-gate\\.mjs --native \\\\\\n +--package "\\$\\(ls src-lattice/target/test-bridge/bundle/deb/\\*\\.deb\\)" \\\\\\n +--out linux-vault-evidence\\s*$`),
      ],
      tauri: [
        ...packageGates('tauri'),
        /supply-chain:sbom:audit -- \\\n +--sbom "release-evidence\/sesame-\$version\.cdx\.json" \\\n +--sbom "release-evidence\/sesame-\$version-appimage\.cdx\.json"\s*$/,
        /check-webkitgtk-advisories\.mjs/,
        /tauri build --features wdio[\s\S]*linux-installed-package-gate\.mjs \\\n +--package "\$\(ls src-tauri\/target\/release\/bundle\/deb\/\*\.deb\)" \\\n +--out linux-vault-evidence\s*$/,
      ],
    },
  },
}

const signingWaitsFor = {
  'release-early-access.yml': ['build', 'test-update', 'native-tests'],
  'release-linux-early-access.yml': ['build-and-test', 'test-packages', 'native-tests'],
}
const jobsThatPack = { 'release-early-access.yml': 'build', 'release-linux-early-access.yml': 'build-and-test' }
const testBuild = /test-bridge|build-native-test-app|features wdio|VITE_SESAME_WDIO/
const aboutOneApp = /desktop:lattice|--native|app-update|native-release-settings|build-native-test-app|npx tauri build/

function releaseProblems(workflow, text) {
  const problems = []
  const all = jobs(text)
  if (/continue-on-error/.test(text)) problems.push('a step or a job may fail')
  for (const [name, job] of all) {
    const head = job.split('\n    steps:\n')[0]
    if (/\n {4}if:/.test(head)) problems.push(`${name} may be skipped`)
    if (/needs\.gate\.outputs/.test(job) && !needsOf(job).includes('gate')) problems.push(`${name} reads the chosen app without waiting for it`)
  }
  for (const name of signingWaitsFor[workflow]) {
    if (!needsOf(all.get('sign-and-attest')).includes(name)) problems.push(`signing does not wait for ${name}`)
  }
  if (testBuild.test(all.get(jobsThatPack[workflow]))) problems.push('the job that packs the release also makes a test build')
  for (const linux of desktopApps) {
    for (const windows of desktopApps) {
      const chosen = { linux, windows }
      for (const [name, wanted] of Object.entries(required[workflow])) {
        const platforms = name === 'vault-compatibility' ? releasedPlatforms : [workflow.includes('linux') ? 'linux' : 'windows']
        for (const platform of platforms) {
          const app = chosen[platform]
          const other = desktopApps.find((entry) => entry !== app)
          let running
          try {
            running = steps(all.get(name)).filter((step) => runs(step, chosen, platform))
          } catch (error) {
            problems.push(`${name}: ${error.message}`)
            continue
          }
          if (name === 'test-update' && app === 'native') {
            const proof = running.find((step) => /test-app-update/.test(step)) ?? ''
            if (!/\n {10}installer="release-input\/release-packages\/nsis\/\$EXPECTED_INSTALLER"\n {10}echo "\$EXPECTED_SHA256 \*\$installer" \| sha256sum --check --strict\n {10}node /.test(proof)) problems.push('the Windows update proof does not check which installer it tries')
          }
          const known = [...(wanted.both ?? []), ...wanted[app]]
          for (const pattern of known) {
            const count = running.filter((step) => pattern.test(step)).length
            if (count !== 1) problems.push(`${name} runs ${pattern} ${count} times when ${platform} ships ${app}`)
          }
          for (const pattern of wanted[other]) {
            if (known.some((entry) => String(entry) === String(pattern))) continue
            if (running.some((step) => pattern.test(step))) problems.push(`${name} runs ${pattern} when ${platform} ships ${app}`)
          }
          for (const step of running) {
            if (aboutOneApp.test(step) && !known.some((pattern) => pattern.test(step))) problems.push(`${name} runs ${step.trim().split('\n')[0]}, which this contract does not know`)
          }
        }
      }
    }
  }
  return [...new Set(problems)]
}

test('a system gets every gate of the app it ships and no step of the other app', () => {
  for (const workflow of releaseWorkflows) assert.deepEqual(releaseProblems(workflow, readWorkflow(workflow)), [], workflow)
})

test('a release step that is dropped, skipped, weakened or run for the wrong app is noticed', () => {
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
    'the native vault proof is dropped': [windows, withoutStep('Restore every historical fixture through the native app')],
    'the native vault proof tests the other app': [windows, change('run-vault-restore-gate.mjs --native', 'run-vault-restore-gate.mjs')],
    'the vault proof of the older app runs beside the native one': [windows, change(`        if: needs.gate.outputs[matrix.platform] == 'tauri'\n        shell: bash\n`, '        shell: bash\n')],
    'the native tests are dropped': [windows, withoutStep('Check and test every edition of the native app')],
    'signing starts before the native tests end': [windows, change('needs: [build, test-update, native-tests]', 'needs: [build, test-update]')],
    'signing starts before the update is proven': [windows, change('needs: [build, test-update, native-tests]', 'needs: [build, native-tests]')],
    'the Windows update from the published app is dropped': [windows, withoutStep('Prove that updating the published app keeps the vault')],
    'the Windows update proof tries an installer nobody recorded': [windows, change('          echo "$EXPECTED_SHA256 *$installer" | sha256sum --check --strict\n', '')],
    'the Windows update proof tries the published installer again': [windows, change('--package "$installer"', '--package "$(ls previous-release/*-setup.exe)"')],
    'the Linux signing starts before the native tests end': [linux, change('needs: [build-and-test, test-packages, native-tests]', 'needs: [build-and-test, test-packages]')],
    'the native tests may be skipped as a job': [linux, inJob('native-tests', change('    runs-on:', '    if: false\n    runs-on:'))],
    'the native tests may fail': [linux, inJob('native-tests', change('    runs-on:', '    continue-on-error: true\n    runs-on:'))],
    'a condition names an app in other capitals': [linux, change("needs.gate.outputs.linux == 'native'", "needs.gate.outputs.linux == 'Native'")],
    'a condition always holds': [linux, change("if: needs.gate.outputs.linux == 'native'", 'if: always()')],
    'a job reads the choice without waiting for the gate': [linux, change('needs: [build-and-test, gate]', 'needs: [build-and-test]')],
    'the Windows build reads the choice without waiting for the gate': [windows, change('needs: [gate, vault-compatibility]', 'needs: [vault-compatibility]')],
    'the native rpm is not tested': [linux, withoutStep('Prove the shipped native rpm installs, launches, and unregisters')],
    'the native AppImage is tested outside a login session': [linux, change(`${'          '}bash tools/run-in-login-session.sh xvfb-run -a node tools/linux-shipped-package-gate.mjs --native \\\n            --format appimage`, `${'          '}xvfb-run -a node tools/linux-shipped-package-gate.mjs --native \\\n            --format appimage`)],
    'the native deb leaves its evidence elsewhere': [linux, change('            --out linux-shipped-evidence\n\n      - name: Fetch', '            --out elsewhere\n\n      - name: Fetch')],
    'the native upgrade is dropped': [linux, withoutStep('Prove the shipped native deb upgrades from the newest older published release')],
    'the update from the published app is dropped': [linux, withoutStep('Prove that updating the published app keeps the vault')],
    'the update proof leaves out a package': [linux, change('for kind in deb rpm AppImage; do', 'for kind in deb rpm; do')],
    'the update proof starts from a package without its published checksums': [linux, change('--previous "$(ls previous-release/*.$kind)" \\\n              --previous-sums previous-release/SHA256SUMS-linux', '--previous "$(ls previous-release/*.$kind)" \\\n              --previous-sums own-sums')],
    'the update proof tests another package': [linux, change('--package "$(ls release-packages/*.$kind)"', '--package "$(ls previous-release/*.$kind)"')],
    'the native vault lifecycle is dropped': [linux, withoutStep('Prove the installed native package vault lifecycle')],
    'the native dependencies are not audited': [linux, withoutStep('Audit the locked SBOM of the native app against OSV advisories')],
    'the Windows dependencies are not audited': [windows, withoutStep('Audit the locked SBOM against OSV advisories')],
    'the settings of the native installer are not checked after the build': [windows, change('          node tools/native-release-settings.mjs windows src-lattice/target/bundle/release/sesame-lattice.exe\n', '')],
    'the settings of the native packages are not checked before the build': [linux, change('          node tools/native-release-settings.mjs linux\n', '')],
    'both apps are built for Windows': [windows, change(`        if: needs.gate.outputs.windows == 'tauri'\n`, '')],
    'the inventory always describes the older app': [windows, change('node tools/create-sbom.mjs --release windows', 'npm run supply-chain:sbom')],
    'a test build is made beside the release packages': [linux, inJob('build-and-test', change('      - run: npm ci\n', '      - run: npm ci\n\n      - run: node tools/build-native-test-app.mjs\n'))],
    'an unknown native step appears': [windows, inJob('build', change('      - name: Record the installer digest', '      - run: npm run desktop:lattice:installer\n\n      - name: Record the installer digest'))],
  }
  for (const [label, [workflow, edit]] of Object.entries(samples)) {
    const before = readWorkflow(workflow)
    const after = edit(before)
    assert.notEqual(after, before, `the sample changed nothing: ${label}`)
    assert.ok(releaseProblems(workflow, after).length > 0, `${label}, and the contract accepted it`)
  }
})

test('every pull request that touches the app tries the update before a release does', () => {
  const job = jobs(readWorkflow('ci.yml')).get('linux-app-switch')
  const list = steps(job)
  const fetched = list.findIndex((step) => /previous-linux-release\.mjs[\s\S]*gh release download "\$tag"/.test(step))
  const proven = list.findIndex((step) => linuxUpdate('src-lattice/target/bundle/release/bundle/"\\$\\{kind,,\\}"/', 'linux-app-switch/update').test(step))
  assert.ok(fetched > 0 && proven > fetched)
  assert.doesNotMatch(`${list[fetched]}${list[proven]}`, /\bif:|continue-on-error/)
  const windows = steps(jobs(readWorkflow('ci.yml')).get('windows-app-switch'))
  const place = (pattern) => windows.findIndex((step) => pattern.test(step))
  const [download, update, swap] = [/previous-linux-release\.mjs --platform windows/, windowsUpdate('"\\$\\(ls src-lattice/target/bundle/release/bundle/nsis/\\*-setup\\.exe\\)"'), /test-windows-app-switch\.ps1/].map(place)
  assert.ok(download > 0 && update > download && swap > update)
  assert.doesNotMatch(`${windows[download]}${windows[update]}`, /\bif:|continue-on-error/)
})

test('every pull request that touches the app opens the older vaults in the native app before a release does', () => {
  const ci = jobs(readWorkflow('ci.yml'))
  const installed = steps(ci.get('linux-installed'))
  const setting = installed.findIndex((step) => /^ {6}- name: [^\n]+\n {8}id: app\n {8}run: node tools\/release-app\.mjs\s*$/.test(step))
  const native = installed.filter((step) => step.includes("\n        if: steps.app.outputs.linux == 'native'\n"))
  const older = installed.filter((step) => step.includes("\n        if: steps.app.outputs.linux == 'tauri'\n"))
  assert.ok(setting > 0)
  assert.equal(native.length, 2)
  assert.match(native[0], new RegExp(`\\n {10}node tools/build-native-test-app\\.mjs --deb\\n {10}${inSession}/linux-installed-package-gate\\.mjs --native \\\\\\n +--package "\\$\\(ls src-lattice/target/test-bridge/bundle/deb/\\*\\.deb\\)" \\\\\\n +--out linux-package-evidence\\s*$`))
  assert.match(native[1], new RegExp(`\\n {10}${inSession}/run-vault-restore-gate\\.mjs --native \\\\\\n +--binary src-lattice/target/test-bridge/app/sesame --out linux-package-evidence/restored\\s*$`))
  assert.equal(older.length, 1)
  assert.match(older[0], /tauri build --features wdio[\s\S]*linux-installed-package-gate\.mjs \\\n/)
  assert.equal(installed.filter((step) => /^ {8}if:/m.test(step)).length, 3)
  const windows = steps(ci.get('windows-app-switch')).filter((step) => /run-vault-restore-gate\.mjs/.test(step))
  assert.equal(windows.length, 1)
  assert.match(windows[0], /\n {10}node tools\/build-native-test-app\.mjs\n {10}node tools\/run-vault-restore-gate\.mjs --native \\\n +--binary src-lattice\/target\/test-bridge\/app\/sesame\.exe --out windows-restored-vaults\s*$/)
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

test('the setting in this repository is one the release accepts', () => {
  for (const platform of releasedPlatforms) assert.ok(desktopApps.includes(chosenApp(platform, root)))
})
