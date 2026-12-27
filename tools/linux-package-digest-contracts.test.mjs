import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { mkdir, mkdtemp, readFile, rename, rm, symlink, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import path from 'node:path'
import test from 'node:test'

const root = path.resolve(import.meta.dirname, '..')
const tool = path.join(root, 'tools', 'linux-package-digests.mjs')
const names = { appimage: 'Sesame_1.2.3_amd64.AppImage', deb: 'Sesame_1.2.3_amd64.deb', rpm: 'Sesame-1.2.3-1.x86_64.rpm' }

const run = (args, environment = {}, cwd = root) => spawnSync(process.execPath, [tool, ...args], { cwd, encoding: 'utf8', env: { PATH: process.env.PATH, ...environment } })
const bundles = { native: 'src-lattice/target/bundle/release/bundle', tauri: 'src-tauri/target/release/bundle' }

async function choose(directory, linux) {
  await mkdir(path.join(directory, 'release'), { recursive: true })
  await writeFile(path.join(directory, 'release', 'desktop-app.json'), `${JSON.stringify({ linux, windows: 'native' }, null, 2)}\n`)
}

async function recorded(t, app = 'native') {
  const directory = await mkdtemp(path.join(tmpdir(), 'sesame-package-digests-'))
  t.after(() => rm(directory, { recursive: true, force: true }))
  await choose(directory, app)
  const bundle = path.join(directory, bundles[app])
  const packages = path.join(directory, 'packages')
  for (const [format, name] of Object.entries(names)) {
    await mkdir(path.join(bundle, format), { recursive: true })
    await writeFile(path.join(bundle, format, name), `fictional ${format} package`)
  }
  const record = async (...formats) => {
    const output = path.join(directory, `output-${formats.join('-')}`)
    const result = run(['record', packages, ...formats], { GITHUB_OUTPUT: output }, directory)
    assert.equal(result.status, 0, result.stderr)
    return (await readFile(output, 'utf8')).match(/^packages=(.*)\n$/)[1]
  }
  const environment = { SESAME_DEB_RPM_DIGESTS: await record('deb', 'rpm'), SESAME_APPIMAGE_DIGESTS: await record('appimage') }
  return { directory, bundle, packages, environment, verify: (extra = {}) => run(['verify', packages], { ...environment, ...extra }) }
}

test('the recorded digests describe the packages of the chosen app and verify an untouched copy', async (t) => {
  for (const app of Object.keys(bundles)) {
    const { environment, verify } = await recorded(t, app)
    assert.deepEqual(JSON.parse(environment.SESAME_DEB_RPM_DIGESTS), ['deb', 'rpm'].map((format) => ({
      format,
      filename: names[format],
      sha256: createHash('sha256').update(`fictional ${format} package`).digest('hex'),
      bytes: `fictional ${format} package`.length,
    })))
    const result = verify()
    assert.equal(result.status, 0, result.stderr)
    assert.equal(result.stdout.match(/^Verified /gm).length, 3)
  }
})

test('packages of the app this release does not ship are never recorded', async (t) => {
  for (const [app, other] of [['native', 'tauri'], ['tauri', 'native']]) {
    const { directory, packages } = await recorded(t, app)
    await rm(packages, { recursive: true })
    const record = () => run(['record', packages, 'deb'], { GITHUB_OUTPUT: path.join(directory, 'later-output') }, directory)
    await choose(directory, other)
    const wrongApp = record()
    assert.equal(wrongApp.status, 1, `a deb of the ${app} app was recorded for a release of the ${other} app`)
    assert.match(wrongApp.stderr, new RegExp(`ships the ${other} app for linux, but .* holds packages of the ${app} app`))
    await choose(directory, app)
    await mkdir(path.join(directory, bundles[other], 'rpm'), { recursive: true })
    assert.equal(record().status, 0, 'an empty folder of the other app was refused')
    await rm(packages, { recursive: true })
    await writeFile(path.join(directory, bundles[other], 'rpm', names.rpm), 'fictional')
    assert.equal(record().status, 1, 'a build that made both apps was recorded')
  }
})

test('a package swapped after it was recorded is refused', async (t) => {
  for (const [format, name] of Object.entries(names)) {
    const { packages, verify } = await recorded(t)
    await writeFile(path.join(packages, name), `altered!! ${format} package`)
    const result = verify()
    assert.equal(result.status, 1, `a swapped ${format} was accepted`)
    assert.match(result.stderr, /is not the package the build job recorded/)
  }
})

test('a missing, renamed, added or linked package is refused', async (t) => {
  const changes = {
    missing: ({ packages }) => rm(path.join(packages, names.rpm)),
    renamed: ({ packages }) => rename(path.join(packages, names.deb), path.join(packages, 'Sesame_1.2.4_amd64.deb')),
    added: ({ packages }) => writeFile(path.join(packages, 'Another_1.2.3_amd64.deb'), 'fictional'),
    'added with other capitals': ({ packages }) => writeFile(path.join(packages, 'Another_1.2.3_amd64.APPIMAGE'), 'fictional'),
    linked: async ({ packages, bundle }) => {
      await rm(path.join(packages, names.deb))
      await symlink(path.join(bundle, 'deb', names.deb), path.join(packages, names.deb))
    },
  }
  for (const [label, change] of Object.entries(changes)) {
    const value = await recorded(t)
    await change(value)
    assert.equal(value.verify().status, 1, `a ${label} package was accepted`)
  }
})

test('missing or malformed recorded digests are refused instead of skipped', async (t) => {
  const { environment, verify } = await recorded(t)
  const [appimage] = JSON.parse(environment.SESAME_APPIMAGE_DIGESTS)
  const [deb, rpm] = JSON.parse(environment.SESAME_DEB_RPM_DIGESTS)
  for (const value of ['', '[]', '{}', 'null', '[null]', 'not json']) {
    for (const name of ['SESAME_DEB_RPM_DIGESTS', 'SESAME_APPIMAGE_DIGESTS']) {
      assert.equal(verify({ [name]: value }).status, 1, `${name}=${JSON.stringify(value)} was accepted`)
    }
  }
  const refused = [
    [deb],
    [deb, deb],
    [deb, rpm, appimage],
    [{ ...deb, sha256: deb.sha256.toUpperCase() }, rpm],
    [{ ...deb, sha256: '' }, rpm],
    [{ ...deb, bytes: `${deb.bytes}` }, rpm],
    [{ ...deb, filename: `../packages/${deb.filename}` }, rpm],
    [{ ...deb, filename: rpm.filename }, rpm],
  ]
  for (const records of refused) {
    assert.equal(verify({ SESAME_DEB_RPM_DIGESTS: JSON.stringify(records) }).status, 1, `${JSON.stringify(records)} was accepted`)
  }
})

test('recording refuses an unclear build result and never replaces a recorded package', async (t) => {
  const { directory, bundle, packages } = await recorded(t)
  const record = (...formats) => run(['record', packages, ...formats], { GITHUB_OUTPUT: path.join(directory, 'later-output') }, directory)
  assert.equal(record('deb').status, 1)
  assert.equal(await readFile(path.join(packages, names.deb), 'utf8'), 'fictional deb package')
  await rm(packages, { recursive: true })
  assert.equal(record('deb', 'deb').status, 1)
  assert.equal(record('msi').status, 1)
  await writeFile(path.join(bundle, 'deb', 'Another_1.2.3_amd64.deb'), 'fictional')
  assert.equal(record('deb').status, 1)
  await assert.rejects(readFile(path.join(directory, 'later-output')), { code: 'ENOENT' })
})

const workflow = (await readFile(path.join(root, '.github', 'workflows', 'release-linux-early-access.yml'), 'utf8')).replaceAll('\r\n', '\n')
const job = (name) => {
  const body = workflow.split(/\n(?= {2}[a-z0-9_-]+:\n)/).find((block) => block.startsWith(`  ${name}:\n`))
  assert.ok(body, `the ${name} job is missing`)
  return body
}
const steps = (name) => job(name).split(/\n(?= {6}- )/).slice(1)
const at = (list, pattern) => {
  const index = list.findIndex((step) => pattern.test(step))
  assert.ok(index >= 0, `no step matches ${pattern}`)
  return index
}

test('the build job records each package in the step after it is finished', () => {
  const build = steps('build-and-test')
  const debRpm = at(build, /npx tauri build --bundles deb,rpm/)
  assert.match(build[debRpm + 1], /id: deb-rpm\n\s+run: node tools\/linux-package-digests\.mjs record release-packages deb rpm\s*$/)
  const native = at(build, /desktop:lattice:bundle/)
  assert.match(build[native], /\n {8}if: needs\.gate\.outputs\.linux == 'native'\n/)
  assert.match(build[native + 1], /^ {6}- name: [^\n]+\n {8}run: node tools\/refuse-insecure-update-build\.mjs\s*$/)
  assert.match(build[debRpm], /\n {8}if: needs\.gate\.outputs\.linux == 'tauri'\n/)
  assert.equal(debRpm, native + 2, 'something else runs between the native build and its digests')
  const appimage = at(build, /npx tauri build --verbose --bundles appimage/)
  assert.match(build[appimage + 1], /run: node tools\/strip-appimage-host-libs\.mjs "[^\n]*"\s*$/)
  assert.match(build[appimage + 2], /id: appimage\n\s+run: node tools\/linux-package-digests\.mjs record release-packages appimage\s*$/)
  assert.match(build[appimage + 3], /uses: actions\/upload-artifact@/)
  assert.equal(build.length, appimage + 4, 'the build job runs something else after the packages are finished')
  assert.match(job('build-and-test'), /outputs:\n\s+deb-rpm-digests: \$\{\{ steps\.deb-rpm\.outputs\.packages \}\}\n\s+appimage-digests: \$\{\{ steps\.appimage\.outputs\.packages \}\}\n/)
})

const verifies = (directory) => new RegExp(`^ {6}- name: [^\\n]+\\n {8}env:\\n {10}SESAME_DEB_RPM_DIGESTS: \\$\\{\\{ needs\\.build-and-test\\.outputs\\.deb-rpm-digests \\}\\}\\n {10}SESAME_APPIMAGE_DIGESTS: \\$\\{\\{ needs\\.build-and-test\\.outputs\\.appimage-digests \\}\\}\\n {8}run: node tools/linux-package-digests\\.mjs verify ${directory}\\s*$`)

const downloads = {
  'sesame-linux-packages': { path: undefined, directory: 'release-packages' },
  'sesame-linux-build': { path: 'release-handoff', directory: 'release-handoff' },
  'sesame-linux-release': { path: undefined, directory: 'release-handoff' },
}
const downloadStep = /^ {6}- (?:name: [^\n]+\n {8})?uses: actions\/download-artifact@[0-9a-f]{40}(?: # [^\n]+)?\n {8}with:\n {10}name: (sesame-linux-[a-z]+)-\$\{\{ github\.ref_name \}\}(?:\n {10}path: (\S+))?\s*$/

const reviewDownloads = (text) => {
  const problems = []
  let checked = 0
  for (const block of text.slice(text.indexOf('\njobs:\n') + 6).split(/\n(?= {2}[A-Za-z0-9_-]+:)/)) {
    const list = block.split(/\n(?= {6}- )/)
    const name = list[0].trim().split(':')[0]
    for (const [index, step] of list.entries()) {
      if (!/download-artifact|gh run download|actions\/artifacts/.test(step)) continue
      const [, artifact, target] = step.match(downloadStep) ?? []
      const expected = downloads[artifact]
      if (!expected || target !== expected.path) problems.push(`${name} downloads an artifact in a form this contract does not know`)
      else if (!verifies(expected.directory).test(list[index + 1] ?? '')) problems.push(`${name} does not check the digests in the step after its download`)
      else if (!/\n {4}needs: (?:build-and-test|\[build-and-test, [^\]\n]+\])\n/.test(list[0])) problems.push(`${name} cannot read the digests from the build job`)
      else checked += 1
    }
  }
  return { checked, problems }
}

test('every job that downloads the packages checks their digests in the next step', () => {
  assert.deepEqual(reviewDownloads(workflow), { checked: 4, problems: [] })
})

test('a job or step that uses downloaded packages before the check is refused', () => {
  const inJob = (name, change) => {
    const before = job(name)
    const after = change(before)
    assert.notEqual(after, before, `the sample did not change ${name}`)
    return workflow.replace(before, () => after)
  }
  const beforeCheck = (step) => (body) => body.replace('      - name: Check the packages against', (check) => `${step}\n${check}`)
  const download = steps('publish').find((step) => step.includes('download-artifact')).trimEnd()
  const newJob = (needs, ...list) => `${workflow.trimEnd()}\n\n  install-rpm:\n    needs: ${needs}\n    runs-on: ubuntu-24.04\n    steps:\n${list.join('\n\n')}\n`
  const install = '      - run: sudo rpm --install release-handoff/*.rpm'
  const check = steps('publish').find((step) => step.includes('linux-package-digests.mjs')).trimEnd()
  assert.deepEqual(reviewDownloads(newJob('[build-and-test, sign-and-attest]', download, check, install)), { checked: 5, problems: [] })
  const samples = {
    'a new job installs an unchecked rpm': newJob('[build-and-test, sign-and-attest]', download, install),
    'publish uploads before the check': inJob('publish', beforeCheck('      - run: gh release upload "$GITHUB_REF_NAME" release-handoff/*.deb\n')),
    'signing attests before the check': inJob('sign-and-attest', beforeCheck('      - run: cosign attest-blob --yes --predicate predicate.json release-handoff/*.deb\n')),
    'a new job checks after it installs': newJob('[build-and-test, sign-and-attest]', download, install, check),
    'a new job cannot read the digests': newJob('sign-and-attest', download, check, install),
    'a second download follows the check': newJob('[build-and-test, sign-and-attest]', download, check, download, install),
    'a download goes to another folder': newJob('[build-and-test, sign-and-attest]', `${download}\n          path: elsewhere`, check),
    'a download takes every artifact': newJob('[build-and-test, sign-and-attest]', download.replace(/\n {8}with:[\s\S]*$/, ''), check),
    'a script downloads the artifact': newJob('[build-and-test, sign-and-attest]', '      - run: gh run download "$GITHUB_RUN_ID"', install),
    'the check may be skipped': newJob('[build-and-test, sign-and-attest]', download, check.replace('\n        env:', '\n        if: false\n        env:'), install),
    'the check may fail': newJob('[build-and-test, sign-and-attest]', download, `${check}\n        continue-on-error: true`, install),
  }
  for (const [label, sample] of Object.entries(samples)) {
    assert.equal(reviewDownloads(sample).problems.length, 1, `${label}, and the contract accepted it`)
  }
})

test('the test job checks the packages before any other code runs and again before it freezes them', () => {
  const tests = steps('test-packages')
  const first = at(tests, verifies('release-packages'))
  for (const step of tests.slice(0, first)) assert.match(step, /uses: actions\/(?:checkout|setup-node|download-artifact)@[0-9a-f]{40}/)
  const freeze = at(tests, /prepare-linux-release-evidence\.mjs/)
  assert.match(tests[freeze - 1], verifies('release-packages'))
  assert.ok(first < freeze - 1)
})

test('signing, fresh verification and publication each check the digests from the build job', () => {
  for (const [name, action] of [
    ['sign-and-attest', /cosign sign-blob/],
    ['verify-fresh', /verify-linux-release-evidence\.mjs/],
    ['publish', /publish-linux-release\.mjs/],
  ]) {
    const list = steps(name)
    const use = at(list, action)
    const check = at(list, verifies('release-handoff'))
    assert.ok(check < use, `${name} uses the packages before it checks them`)
    for (const step of list.slice(check + 1, use)) assert.match(step, /\n {8}run: node tools\/verify-linux-handoff\.mjs release-handoff [^\n]+\s*$/, `${name} runs something else between the check and its use of the packages`)
  }
})

test('recorded digests reach every job as environment data and never as script text', () => {
  const lines = workflow.split('\n').filter((entry) => /outputs\.(?:packages|[a-z-]*digests)/.test(entry))
  assert.ok(lines.length >= 12)
  for (const line of lines) {
    assert.match(line, /^\s+(?:SESAME_(?:DEB_RPM|APPIMAGE)_DIGESTS|deb-rpm-digests|appimage-digests): \$\{\{ [a-z.-]+ \}\}$/, line)
  }
})
