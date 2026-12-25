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

const run = (args, environment = {}) => spawnSync(process.execPath, [tool, ...args], { encoding: 'utf8', env: { PATH: process.env.PATH, ...environment } })

async function recorded(t) {
  const directory = await mkdtemp(path.join(tmpdir(), 'sesame-package-digests-'))
  t.after(() => rm(directory, { recursive: true, force: true }))
  const bundle = path.join(directory, 'bundle')
  const packages = path.join(directory, 'packages')
  for (const [format, name] of Object.entries(names)) {
    await mkdir(path.join(bundle, format), { recursive: true })
    await writeFile(path.join(bundle, format, name), `fictional ${format} package`)
  }
  const record = async (...formats) => {
    const output = path.join(directory, `output-${formats.join('-')}`)
    const result = run(['record', bundle, packages, ...formats], { GITHUB_OUTPUT: output })
    assert.equal(result.status, 0, result.stderr)
    return (await readFile(output, 'utf8')).match(/^packages=(.*)\n$/)[1]
  }
  const environment = { SESAME_DEB_RPM_DIGESTS: await record('deb', 'rpm'), SESAME_APPIMAGE_DIGESTS: await record('appimage') }
  return { directory, bundle, packages, environment, verify: (extra = {}) => run(['verify', packages], { ...environment, ...extra }) }
}

test('the recorded digests describe the built packages and verify an untouched copy', async (t) => {
  const { environment, verify } = await recorded(t)
  assert.deepEqual(JSON.parse(environment.SESAME_DEB_RPM_DIGESTS), ['deb', 'rpm'].map((format) => ({
    format,
    filename: names[format],
    sha256: createHash('sha256').update(`fictional ${format} package`).digest('hex'),
    bytes: `fictional ${format} package`.length,
  })))
  const result = verify()
  assert.equal(result.status, 0, result.stderr)
  assert.equal(result.stdout.match(/^Verified /gm).length, 3)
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
  const record = (...formats) => run(['record', bundle, packages, ...formats], { GITHUB_OUTPUT: path.join(directory, 'later-output') })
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
  assert.match(build[debRpm + 1], /id: deb-rpm\n\s+run: node tools\/linux-package-digests\.mjs record src-tauri\/target\/release\/bundle release-packages deb rpm\s*$/)
  const appimage = at(build, /npx tauri build --verbose --bundles appimage/)
  assert.match(build[appimage + 1], /run: node tools\/strip-appimage-host-libs\.mjs "[^\n]*"\s*$/)
  assert.match(build[appimage + 2], /id: appimage\n\s+run: node tools\/linux-package-digests\.mjs record src-tauri\/target\/release\/bundle release-packages appimage\s*$/)
  assert.match(build[appimage + 3], /uses: actions\/upload-artifact@/)
  assert.equal(build.length, appimage + 4, 'the build job runs something else after the packages are finished')
  assert.match(job('build-and-test'), /outputs:\n\s+deb-rpm-digests: \$\{\{ steps\.deb-rpm\.outputs\.packages \}\}\n\s+appimage-digests: \$\{\{ steps\.appimage\.outputs\.packages \}\}\n/)
})

const verifies = (directory) => new RegExp(`env:\\n\\s+SESAME_DEB_RPM_DIGESTS: \\$\\{\\{ needs\\.build-and-test\\.outputs\\.deb-rpm-digests \\}\\}\\n\\s+SESAME_APPIMAGE_DIGESTS: \\$\\{\\{ needs\\.build-and-test\\.outputs\\.appimage-digests \\}\\}\\n\\s+run: node tools/linux-package-digests\\.mjs verify ${directory}\\s*$`)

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
    assert.match(list[at(list, action) - 1], verifies('release-handoff'), `${name} does not check the packages in the step before it uses them`)
    assert.match(job(name), /\n {4}needs: \[build-and-test, /, `${name} cannot read the digests from the build job`)
  }
})

test('recorded digests reach every job as environment data and never as script text', () => {
  const lines = workflow.split('\n').filter((entry) => /outputs\.(?:packages|[a-z-]*digests)/.test(entry))
  assert.equal(lines.length, 12)
  for (const line of lines) {
    assert.match(line, /^\s+(?:SESAME_(?:DEB_RPM|APPIMAGE)_DIGESTS|deb-rpm-digests|appimage-digests): \$\{\{ [a-z.-]+ \}\}$/, line)
  }
})
