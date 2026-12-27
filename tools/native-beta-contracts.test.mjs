import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import path from 'node:path'
import test from 'node:test'

import {
  NATIVE_BETA_WORKFLOW, assembleNativeBeta, freezePackages, judgeStart, nativeBetaIdentity, requireBuildSettings, settingsNoBetaMayCarry,
  signNativeBeta, validateNativeBetaManifest, vaultFormat, vaultFormatFile, verifyNativeBeta, whatGoingBackNeeds,
} from './native-beta.mjs'
import { appImageNames } from './linux-shipped-package-gate.mjs'
import { LINUX_RELEASE_WORKFLOW, RELEASE_WORKFLOW, fileSha256 } from './release-evidence-lib.mjs'

const root = path.resolve(import.meta.dirname, '..')
const read = (...parts) => readFileSync(path.join(root, ...parts), 'utf8')
const workflow = read(NATIVE_BETA_WORKFLOW)
const jobs = Object.fromEntries(workflow.slice(workflow.indexOf('\njobs:\n')).split(/^(?= {2}[a-z-]+:$)/m).slice(1).map((block) => [block.match(/^ {2}([a-z-]+):/)[1], block]))
const version = '1.2.3'
const commit = 'a'.repeat(40)
const manifestFile = `sesame-${version}-native-beta.release.json`

const start = (changes = {}) => ({
  repository: 'usesesame/sesame-desktop',
  ref: 'refs/heads/main',
  commit,
  version,
  runs: [{ head_sha: commit, path: '.github/workflows/ci.yml', event: 'merge_group', conclusion: 'success' }],
  release: { tag_name: `v${version}`, draft: false, prerelease: false },
  sourceAt: () => 'pub const VAULT_FORMAT_VERSION: u8 = 11;\n',
  ...changes,
})

test('a beta starts only from a tested commit on main in this repository', () => {
  judgeStart(start())
  for (const changes of [{ repository: 'someone/sesame-desktop' }, { ref: 'refs/heads/other' }, { ref: 'refs/tags/v1.2.3' }, { commit: 'main' }, { commit: undefined }]) {
    assert.throws(() => judgeStart(start(changes)), /only from main/, JSON.stringify(changes))
  }
  const [passed] = start().runs
  for (const change of [{ head_sha: 'b'.repeat(40) }, { path: '.github/workflows/other.yml' }, { event: 'pull_request' }, { conclusion: 'failure' }]) {
    assert.throws(() => judgeStart(start({ runs: [{ ...passed, ...change }] })), /CI has not passed/, JSON.stringify(change))
  }
  assert.throws(() => judgeStart(start({ runs: [] })), /CI has not passed/)
})

test('a beta needs a published app of the same version that a tester can go back to', () => {
  for (const change of [{ tag_name: 'v1.2.2' }, { draft: true }, { prerelease: true }]) {
    assert.throws(() => judgeStart(start({ release: { ...start().release, ...change } })), /not published yet/, JSON.stringify(change))
  }
  assert.throws(() => judgeStart(start({ release: null })), /not published yet/)
  const same = start().sourceAt
  for (const missing of whatGoingBackNeeds) {
    assert.ok(existsSync(path.join(root, missing)), missing)
    const sourceAt = (revision, file) => revision === `v${version}` && file === missing ? null : same()
    assert.throws(() => judgeStart(start({ sourceAt })), /switching is not safe yet/, missing)
  }
  const newer = (revision) => revision === commit ? 'pub const VAULT_FORMAT_VERSION: u8 = 12;\n' : same()
  assert.throws(() => judgeStart(start({ sourceAt: newer })), /going back could fail/)
  assert.ok(vaultFormat(read(vaultFormatFile)) >= 11)
  assert.throws(() => vaultFormat(''), /does not state/)
})

test('a beta is never built without its account key or with a test or update setting', () => {
  const key = { SESAME_CAPABILITY_PUBLIC_KEY: 'A'.repeat(43) }
  requireBuildSettings(key)
  for (const value of [undefined, '', 'A'.repeat(42), `${'A'.repeat(42)}!`]) {
    assert.throws(() => requireBuildSettings({ SESAME_CAPABILITY_PUBLIC_KEY: value }), /not a 32-byte/)
  }
  assert.deepEqual(settingsNoBetaMayCarry, ['SESAME_BROWSER_TEST_EXECUTABLE', 'SESAME_NATIVE_UPDATE_MANIFEST_URL', 'SESAME_NATIVE_UPDATE_FRESHNESS_URL'])
  for (const name of settingsNoBetaMayCarry) {
    for (const value of ['', '1']) assert.throws(() => requireBuildSettings({ ...key, [name]: value }), new RegExp(name))
  }
})

async function withBeta(use) {
  const folder = mkdtempSync(path.join(tmpdir(), 'sesame-native-beta-'))
  try {
    const bundle = path.join(folder, 'bundle')
    const beta = path.join(folder, 'beta')
    mkdirSync(beta)
    const digests = {}
    for (const [platform, files] of Object.entries({
      linux: { appimage: `Sesame_${version}_amd64.AppImage`, deb: `Sesame_${version}_amd64.deb`, rpm: `Sesame-${version}-1.x86_64.rpm` },
      windows: { nsis: `Sesame_${version}_x64-setup.exe` },
    })) {
      for (const [format, name] of Object.entries(files)) {
        mkdirSync(path.join(bundle, format), { recursive: true })
        writeFileSync(path.join(bundle, format, name), `fictional ${format}`)
      }
      const part = path.join(folder, platform)
      digests[platform] = await freezePackages(platform, bundle, part)
      for (const name of [...Object.values(files).map((file) => `native-beta-${file}`), `packages-${platform}.json`]) {
        renameSync(path.join(part, name), path.join(beta, name))
      }
    }
    const sbom = path.join(beta, `sesame-native-${version}.cdx.json`)
    writeFileSync(sbom, '{}')
    digests.sbom = await fileSha256(sbom)
    await use({ folder, bundle, beta, build: { version, commit, digests } })
  } finally {
    rmSync(folder, { recursive: true, force: true })
  }
}

const deb = `native-beta-Sesame_${version}_amd64.deb`
const fakeCosign = (calls) => async (args) => {
  calls.push(args)
  if (args[0] === 'sign-blob') writeFileSync(args[args.indexOf('--bundle') + 1], 'fictional bundle')
}

test('a finished beta names, signs and verifies every package', async () => {
  await withBeta(async ({ beta, build }) => {
    const manifest = await assembleNativeBeta(beta, build)
    assert.deepEqual(manifest.packages.map((record) => record.format), ['appimage', 'deb', 'rpm', 'nsis'])
    const signed = []
    await signNativeBeta(beta, version, fakeCosign(signed))
    const checked = []
    await verifyNativeBeta(beta, build, fakeCosign(checked))
    const names = [...manifest.packages.map((record) => record.filename), manifestFile]
    for (const calls of [signed, checked]) assert.deepEqual(calls.map((args) => args.find((value) => value.startsWith(beta))).map((file) => path.basename(file)), names)
    for (const args of checked) {
      assert.equal(args[0], 'verify-blob')
      assert.equal(args[args.indexOf('--certificate-identity') + 1], nativeBetaIdentity)
      assert.equal(args[args.indexOf('--certificate-oidc-issuer') + 1], 'https://token.actions.githubusercontent.com')
    }
    await assert.rejects(verifyNativeBeta(beta, build, async () => { throw new Error('signature refused') }), /signature refused/)
    await assert.rejects(verifyNativeBeta(beta, { ...build, commit: 'b'.repeat(40) }, fakeCosign([])), /another build/)
    assert.ok(!existsSync(path.join(beta, 'packages-linux.json')) && !existsSync(path.join(beta, 'packages-windows.json')))
    const extra = path.join(beta, 'extra.deb')
    writeFileSync(extra, 'extra')
    await assert.rejects(verifyNativeBeta(beta, build, fakeCosign([])), /instead of/)
    rmSync(extra)
    for (const file of [deb, `${deb}.sigstore.json`]) {
      renameSync(path.join(beta, file), path.join(beta, '..', file))
      await assert.rejects(verifyNativeBeta(beta, build, fakeCosign([])), /instead of/, file)
      renameSync(path.join(beta, '..', file), path.join(beta, file))
    }
    await verifyNativeBeta(beta, build, fakeCosign([]))
    writeFileSync(path.join(beta, deb), 'swapped')
    await assert.rejects(verifyNativeBeta(beta, build, fakeCosign([])), /changed after it was built/)
  })
})

test('a file changed, added, removed or relisted between jobs stops the beta before it is signed', async () => {
  const cases = [
    [/changed after it was built/, ({ beta }) => writeFileSync(path.join(beta, deb), 'swapped')],
    [/instead of/, ({ beta }) => writeFileSync(path.join(beta, 'extra.deb'), 'extra')],
    [/instead of/, ({ beta }) => rmSync(path.join(beta, deb))],
    [/not the one the build job wrote/, ({ beta }) => writeFileSync(path.join(beta, 'packages-linux.json'), '[]')],
    [/not the one the build job wrote/, ({ build }) => { build.digests.windows = '' }],
    [/not the one the audit read/, ({ beta }) => writeFileSync(path.join(beta, `sesame-native-${version}.cdx.json`), '{ }')],
  ]
  for (const [problem, change] of cases) {
    await withBeta(async (context) => {
      change(context)
      await assert.rejects(assembleNativeBeta(context.beta, context.build), problem)
      assert.equal(existsSync(path.join(context.beta, manifestFile)), false)
    })
  }
})

test('packages are frozen once, one for each format', async () => {
  await withBeta(async ({ folder, bundle }) => {
    await assert.rejects(freezePackages('linux', bundle, path.join(folder, 'beta')), /EEXIST/)
    writeFileSync(path.join(bundle, 'deb', 'Sesame_older_amd64.deb'), 'older')
    await assert.rejects(freezePackages('linux', bundle, path.join(folder, 'again')), /found 2/)
    await assert.rejects(freezePackages('mac', bundle, path.join(folder, 'mac')), /linux or windows/)
  })
})

test('a beta manifest cannot pass for a release, another build or another signer', async () => {
  await withBeta(async ({ beta, build }) => {
    const manifest = await assembleNativeBeta(beta, build)
    const changed = (change) => { const copy = structuredClone(manifest); change(copy); return copy }
    for (const change of [
      (copy) => { copy.releaseKind = 'unsigned-linux-early-access' },
      (copy) => { copy.version = '1.2' },
      (copy) => { copy.version = '1.2.4' },
      (copy) => { copy.source.repository = 'someone/sesame-desktop' },
      (copy) => { copy.source.workflow = RELEASE_WORKFLOW },
      (copy) => { copy.source.ref = 'refs/tags/v1.2.3' },
      (copy) => { copy.source.commit = 'main' },
      (copy) => { copy.sigstore.certificateIdentity = nativeBetaIdentity.replace('main', 'other') },
      (copy) => { copy.sigstore.issuer = 'https://issuer.example.test' },
      (copy) => { copy.packages.pop() },
      (copy) => { copy.packages.push(copy.packages[0]) },
      (copy) => { copy.packages[0].filename = '../escape.AppImage' },
      (copy) => { copy.packages[1].filename = `Sesame_${version}_amd64.deb` },
      (copy) => { copy.packages[1].filename = copy.packages[2].filename },
      (copy) => { copy.packages[0].sha256 = '' },
      (copy) => { copy.packages[0].bytes = 0 },
      (copy) => { copy.sbom.filename = copy.packages[0].filename },
      (copy) => { delete copy.sbom },
    ]) assert.throws(() => validateNativeBetaManifest(changed(change)), change.toString())
    validateNativeBetaManifest(manifest)
  })
  assert.ok(![RELEASE_WORKFLOW, LINUX_RELEASE_WORKFLOW].includes(NATIVE_BETA_WORKFLOW))
})

test('the beta workflow runs only by hand and can publish nothing', () => {
  assert.match(workflow, /^on:\n {2}workflow_dispatch:\n\n/m)
  const permissions = Object.fromEntries(Object.entries(jobs).map(([name, job]) => [name, [...job.matchAll(/^ {4}permissions:(.*)\n((?: {6}.*\n)*)/gm)].map(([, inline, block]) => inline + block.replace(/\s+/g, ' ').trim())]))
  assert.deepEqual(permissions, {
    gate: ['actions: read contents: read'],
    linux: ['contents: read'],
    windows: ['contents: read'],
    sign: ['contents: read id-token: write'],
    verify: ['contents: read'],
  })
  assert.match(workflow, /^permissions:\n {2}contents: read\n\n/m)
  assert.deepEqual(Object.keys(jobs), ['gate', 'linux', 'windows', 'sign', 'verify'])
  assert.doesNotMatch(workflow, /secrets\.|contents: write|packages: write|environment:|gh release (?:create|upload|edit)|submit-release|continue-on-error/)
  assert.doesNotMatch(workflow, /SESAME_UPDATE|SESAME_NATIVE_UPDATE|SESAME_RELEASE_CANDIDATE/)
  assert.doesNotMatch(workflow, /rust-cache|^\s+cache:|CARGO_PROFILE_RELEASE_LTO/m)
  assert.equal(workflow.match(/persist-credentials: false/g).length, workflow.match(/uses: actions\/checkout@/g).length)
  for (const [name, job] of Object.entries(jobs)) {
    assert.equal(/id-token: write/.test(job), name === 'sign', name)
    if (['sign', 'verify'].includes(name)) assert.doesNotMatch(job, /npm |cargo|rust-toolchain|desktop:lattice/, name)
  }
  assert.match(jobs.gate, /run: node tools\/native-beta\.mjs gate$/m)
  for (const name of ['linux', 'windows']) assert.match(jobs[name], /^ {4}needs: gate$/m)
  assert.match(jobs.sign, /^ {4}needs: \[gate, linux, windows\]$/m)
  assert.match(jobs.verify, /^ {4}needs: sign$/m)
})

test('each platform checks its settings, builds, freezes, then tests what it froze', () => {
  for (const [name, folder] of [['linux', 'native-beta-checks'], ['windows', 'published']]) {
    const order = ['native-beta.mjs settings', 'refuse-insecure-update-build.mjs', 'npm run desktop:lattice:bundle', `native-beta.mjs freeze ${name} `, `--dir published`, `name: native-beta-part-${name}`].map((text) => jobs[name].indexOf(text))
    assert.ok(order.every((at, index) => at > (order[index - 1] ?? 0)), `${name}: ${order}`)
    const tests = jobs[name].slice(order[3] + 60, order[5])
    assert.doesNotMatch(tests, /target\/bundle/, name)
    assert.ok(tests.includes(folder), name)
  }
  assert.ok(jobs.linux.indexOf('./.github/actions/package-browser') > jobs.linux.indexOf('native-beta.mjs freeze'))
  assert.match(jobs.linux, /--native --switch \\\n +--package "\$native" --previous "\$current" --previous-sums published\/SHA256SUMS-linux/)
  assert.match(jobs.linux, /gate\.mjs --switch \\\n +--package "\$current" --previous "\$native"/)
  assert.match(jobs.linux, /for package in native-beta\/\*\.rpm native-beta\/\*\.AppImage; do/)
  assert.match(jobs.windows, /sha256sum --check --strict installer-sum/)
  assert.match(jobs.windows, /test-windows-app-switch\.ps1 -CurrentInstaller \$current\[0\]\.FullName -NativeInstaller \$native\[0\]\.FullName/)
})

test('only a verified beta gets the name testers are given', () => {
  const uploads = Object.entries(jobs).filter(([, job]) => /name: sesame-native-beta$/m.test(job))
  assert.deepEqual(uploads.map(([name]) => name), ['verify'])
  const verified = jobs.verify.search(/^ {8}run: node tools\/native-beta\.mjs verify native-beta$/m)
  assert.ok(verified > 0 && verified < jobs.verify.indexOf('name: sesame-native-beta'))
  assert.match(jobs.sign, /LINUX_PACKAGES: \$\{\{ needs\.linux\.outputs\.packages \}\}\n +WINDOWS_PACKAGES: \$\{\{ needs\.windows\.outputs\.packages \}\}\n +SBOM_SHA256: \$\{\{ needs\.gate\.outputs\.sbom \}\}/)
})

const runTool = (args, environment = {}) => {
  const inherited = Object.fromEntries(Object.entries(process.env).filter(([name]) => !settingsNoBetaMayCarry.includes(name)))
  return spawnSync(process.execPath, [path.join(root, 'tools', 'native-beta.mjs'), ...args], {
    encoding: 'utf8', env: { ...inherited, ...environment },
  })
}

test('a release job can check the beta settings although it carries its own update address', () => {
  const key = { SESAME_CAPABILITY_PUBLIC_KEY: 'A'.repeat(43) }
  for (const name of settingsNoBetaMayCarry) {
    const before = process.env[name]
    process.env[name] = 'https://updates.example/freshness.json'
    try {
      assert.equal(runTool(['settings'], key).status, 0, name)
      const carried = runTool(['settings'], { ...key, [name]: process.env[name] })
      assert.equal(carried.status, 1, name)
      assert.match(carried.stderr, new RegExp(name))
    } finally {
      if (before === undefined) delete process.env[name]
      else process.env[name] = before
    }
  }
})

test('the commands the workflow runs stop on what they check', { skip: process.platform === 'win32' }, () => {
  assert.equal(runTool(['settings'], { SESAME_CAPABILITY_PUBLIC_KEY: 'A'.repeat(43) }).status, 0)
  const settings = runTool(['settings'], { SESAME_CAPABILITY_PUBLIC_KEY: '' })
  assert.equal(settings.status, 1)
  assert.match(settings.stderr, /not a 32-byte/)

  const folder = mkdtempSync(path.join(tmpdir(), 'sesame-native-beta-gate-'))
  try {
    const gh = path.join(folder, 'gh')
    const gate = (answer, ref = 'refs/heads/main') => {
      writeFileSync(gh, `#!/bin/sh\ncase "$2" in\n*/ci.yml/*) echo '{"workflow_runs":[{"head_sha":"${commit}","path":".github/workflows/ci.yml","event":"push","conclusion":"success"}]}';;\n*) ${answer};;\nesac\n`)
      chmodSync(gh, 0o755)
      return runTool(['gate'], { PATH: `${folder}${path.delimiter}${process.env.PATH}`, GITHUB_REPOSITORY: 'usesesame/sesame-desktop', GITHUB_REF: ref, GITHUB_SHA: commit })
    }
    for (const [answer, ref, problem] of [
      ["echo 'gh: Not Found (HTTP 404)' >&2; exit 1", undefined, /not published yet/],
      ["echo 'gh: Not Found (HTTP 404)' >&2; exit 1", 'refs/heads/other', /only from main/],
      ["echo 'gh: Bad Gateway (HTTP 502)' >&2; exit 1", undefined, /HTTP 502/],
    ]) {
      const result = gate(answer, ref)
      assert.equal(result.status, 1)
      assert.match(result.stderr, problem)
    }
  } finally {
    rmSync(folder, { recursive: true, force: true })
  }
})

test('the package check knows the frozen AppImage by its beta name', async () => {
  await withBeta(async ({ beta, build }) => {
    const { packages } = await assembleNativeBeta(beta, build)
    const named = { version, architecture: 'amd64' }
    assert.ok(appImageNames({ ...named, native: true }).includes(packages[0].filename))
    assert.deepEqual(appImageNames(named), [`Sesame_${version}_amd64.AppImage`])
  })
})

test('an unknown command fails', () => {
  const result = runTool(['publish'])
  assert.equal(result.status, 1)
  assert.match(result.stderr, /Usage/)
})
