import assert from 'node:assert/strict'
import { mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { test } from 'node:test'

import { checkedUpstream, collectSbomAdvisories } from './audit-sbom.mjs'
import { advisoryLinks, compareVersions, findMissingFixes, fixedVersions, shippedVersion } from './check-webkitgtk-advisories.mjs'
import { buildInventory, readBuildId } from './create-appimage-sbom.mjs'
import { isLinkedFile, linkCheckFailure, missingLibraries, ownerLookupFailure, parseOwners, planInstall } from './install-webkit-runtime.mjs'
import { runtimeCached, waitForRuntime } from './wait-for-webkit-runtime.mjs'
import { archiveProblems, linkEscapes, publishedRelease, RUNTIME_SIGNER, runtimeAssets } from './fetch-webkit-runtime.mjs'
import { selectPreviousLinuxRelease } from './previous-linux-release.mjs'

const read = (...parts) => readFileSync(join(process.cwd(), ...parts), 'utf8')

function elfWithBuildId(buildId) {
  const shstrtab = Buffer.from('\0.shstrtab\0.note.gnu.build-id\0')
  const id = Buffer.from(buildId, 'hex')
  const note = Buffer.alloc(16 + id.length)
  note.writeUInt32LE(4, 0)
  note.writeUInt32LE(id.length, 4)
  note.writeUInt32LE(3, 8)
  note.write('GNU\0', 12, 'latin1')
  id.copy(note, 16)
  const header = Buffer.alloc(64)
  header.write('\x7fELF', 0, 'latin1')
  header[4] = 2
  header[5] = 1
  header.writeUInt16LE(3, 16)
  const sectionsAt = 64 + shstrtab.length + note.length
  header.writeBigUInt64LE(BigInt(sectionsAt), 40)
  header.writeUInt16LE(64, 58)
  header.writeUInt16LE(3, 60)
  header.writeUInt16LE(1, 62)
  const section = (nameOffset, offset, size) => {
    const entry = Buffer.alloc(64)
    entry.writeUInt32LE(nameOffset, 0)
    entry.writeBigUInt64LE(BigInt(offset), 24)
    entry.writeBigUInt64LE(BigInt(size), 32)
    return entry
  }
  return Buffer.concat([
    header,
    shstrtab,
    note,
    Buffer.alloc(64),
    section(1, 64, shstrtab.length),
    section(11, 64 + shstrtab.length, note.length),
  ])
}

test('a bundled WebKitGTK is named by the pinned build only when its build id matches', async () => {
  const pinned = 'aa'.repeat(20)
  assert.equal(readBuildId(elfWithBuildId(pinned)), pinned)
  const folder = mkdtempSync(join(tmpdir(), 'sesame-webkit-inventory-'))
  try {
    mkdirSync(join(folder, 'usr', 'lib'), { recursive: true })
    writeFileSync(join(folder, 'usr', 'lib', 'libwebkit2gtk-4.1.so.0'), elfWithBuildId(pinned))
    const runtime = { version: '2.54.3', buildIds: new Map([[pinned, 'libwebkit2gtk-4.1.so.0']]) }
    const own = await buildInventory(folder, { runtime, resolvePackage: async () => null })
    assert.deepEqual(own.components.map((component) => component.purl), ['pkg:generic/webkitgtk@2.54.3'])
    assert.deepEqual(own.foreignRuntime, [])
    writeFileSync(join(folder, 'usr', 'lib', 'libwebkit2gtk-4.1.so.0'), elfWithBuildId('bb'.repeat(20)))
    const foreign = await buildInventory(folder, { runtime, resolvePackage: async () => ({ name: 'webkit2gtk', version: '2.52.6' }) })
    assert.deepEqual(foreign.foreignRuntime, ['libwebkit2gtk-4.1.so.0'])
    assert.deepEqual(foreign.components, [])
    writeFileSync(join(folder, 'usr', 'lib', 'libwebkit2gtk-4.1.so.0'), elfWithBuildId(pinned))
    writeFileSync(join(folder, 'usr', 'lib', 'libwebkit2gtkinjectedbundle.so'), elfWithBuildId('cc'.repeat(20)))
    const mixed = await buildInventory(folder, { runtime, resolvePackage: async () => ({ name: 'webkit2gtk', version: '2.52.6' }) })
    assert.deepEqual(mixed.foreignRuntime, ['libwebkit2gtkinjectedbundle.so'])
  } finally {
    rmSync(folder, { recursive: true, force: true })
  }
})

test('the OSV audit leaves the pinned WebKitGTK to the upstream advisory check', async () => {
  const queried = []
  const bom = {
    components: [
      { name: 'webkitgtk', version: '2.54.3', purl: 'pkg:generic/webkitgtk@2.54.3' },
      { name: 'glib2.0', version: '2.80.0', purl: 'pkg:deb/ubuntu/glib2.0@2.80.0' },
    ],
  }
  assert.ok(checkedUpstream(bom.components[0]))
  await collectSbomAdvisories([{ bom }], { query: async (purl) => { queried.push(purl); return [] } })
  assert.deepEqual(queried, ['pkg:deb/ubuntu/glib2.0@2.80.0'])
})

test('upstream advisories are read in both of their wordings and a missing fix fails', () => {
  const modern = '<p>CVE-1 Versions affected: WebKitGTK and WPE WebKit before 2.54.3.</p><p>CVE-2 Versions affected: WebKitGTK and WPE WebKit before 2.54.0.</p>'
  const older = '<p>Versions affected: WebKitGTK+ before 2.28.3 and WPE WebKit before 2.28.3.</p>'
  assert.deepEqual(fixedVersions(modern), ['2.54.3', '2.54.0'])
  assert.deepEqual(fixedVersions(older), ['2.28.3'])
  assert.deepEqual(
    advisoryLinks('<a href="/security/WSA-2019-0001.html">x</a><a href="/security/WSA-2026-0007.html">y</a>'),
    ['/security/WSA-2026-0007.html'],
  )
  assert.ok(compareVersions('2.54.10', '2.54.9') > 0)
  const advisories = [{ id: 'WSA-2026-0007', fixed: ['2.54.3', '2.54.0'] }, { id: 'WSA-2026-0006', fixed: ['2.54.0'] }]
  assert.deepEqual(findMissingFixes('2.54.3', advisories), [])
  assert.deepEqual(findMissingFixes('2.52.6', advisories), [
    { id: 'WSA-2026-0007', needed: '2.54.3' },
    { id: 'WSA-2026-0006', needed: '2.54.0' },
  ])
})

test('the advisory check refuses an inventory without exactly one pinned WebKitGTK', () => {
  assert.equal(shippedVersion({ components: [{ purl: 'pkg:generic/webkitgtk@2.54.3' }] }), '2.54.3')
  assert.equal(shippedVersion({ components: [{ purl: 'pkg:deb/ubuntu/webkit2gtk@2.52.6' }] }), null)
  assert.equal(shippedVersion({ components: [{ purl: 'pkg:generic/webkitgtk@2.54.3' }, { purl: 'pkg:generic/webkitgtk@2.54.2' }] }), null)
})

test('the runtime swap records the Ubuntu packages it must reinstall and the files it adds', () => {
  const owners = parseOwners('libwebkit2gtk-4.1-0:amd64: /usr/lib/x86_64-linux-gnu/libwebkit2gtk-4.1.so.0\nlibjavascriptcoregtk-4.1-0:amd64, libjavascriptcoregtk-4.1-dev:amd64: /usr/lib/x86_64-linux-gnu/libjavascriptcoregtk-4.1.so\ndpkg-query: no path found matching pattern /usr/lib/x86_64-linux-gnu/libwebkit2gtk-4.1.so.0.24.6\n')
  const plan = planInstall([
    '/usr/lib/x86_64-linux-gnu/libjavascriptcoregtk-4.1.so',
    '/usr/lib/x86_64-linux-gnu/libwebkit2gtk-4.1.so.0',
    '/usr/lib/x86_64-linux-gnu/libwebkit2gtk-4.1.so.0.24.6',
  ], owners)
  assert.deepEqual(plan.packages, ['libjavascriptcoregtk-4.1-0:amd64', 'libjavascriptcoregtk-4.1-dev:amd64', 'libwebkit2gtk-4.1-0:amd64'])
  assert.deepEqual(plan.added, ['/usr/lib/x86_64-linux-gnu/libwebkit2gtk-4.1.so.0.24.6'])
})

const cacheKey = "webkit-runtime-${{ hashFiles('tools/webkit-runtime/**', 'tools/build-webkit-runtime.mjs') }}"

for (const workflow of ['ci.yml', 'release-linux-early-access.yml']) {
  test(`${workflow} ships the pinned WebKitGTK only in the AppImage and checks it`, () => {
    const body = read('.github', 'workflows', workflow)
    const order = [
      'fetch-webkit-runtime.mjs --key',
      '--bundles deb,rpm\n',
      'install-webkit-runtime.mjs --runtime webkit-runtime-output',
      '--bundles appimage\n',
      workflow === 'ci.yml' ? 'install-webkit-runtime.mjs --restore' : '\n  test-packages:\n',
      '--runtime webkit-runtime-output \\',
      'check-webkitgtk-advisories.mjs --sbom',
    ].map((marker) => [marker, body.indexOf(marker)])
    for (const [marker, at] of order) assert.ok(at >= 0, `${workflow} is missing ${marker}`)
    for (let index = 1; index < order.length; index += 1) {
      assert.ok(order[index - 1][1] < order[index][1], `${workflow}: ${order[index - 1][0]} must come before ${order[index][0]}`)
    }
    assert.ok(body.includes(cacheKey), `${workflow} restores the runtime under a different key`)
    assert.doesNotMatch(body, /--bundles deb,rpm,appimage/)
  })
}

test('the release tests its packages on a runner that never had the pinned WebKitGTK installed', () => {
  const body = read('.github', 'workflows', 'release-linux-early-access.yml')
  const [build, tests] = body.split('\n  test-packages:\n')
  assert.doesNotMatch(tests, /install-webkit-runtime\.mjs/)
  assert.doesNotMatch(build, /linux-(?:shipped|installed)-package-gate\.mjs/)
})

const jobOf = (body, name, next) => body.slice(body.indexOf(`\n  ${name}:\n`), next ? body.indexOf(`\n  ${next}:\n`) : undefined)

test('only main publishes the runtime, from a job that never runs the WebKitGTK build', () => {
  const producer = read('.github', 'workflows', 'webkit-runtime.yml')
  assert.doesNotMatch(producer.slice(0, producer.indexOf('\njobs:')), /concurrency:/)
  assert.match(jobOf(producer, 'build', 'publish'), /concurrency:\n\s+group: webkit-runtime-\$\{\{ needs\.key\.outputs\.key \}\}-\$\{\{ github\.ref \}\}\n\s+cancel-in-progress: false/)
  assert.match(jobOf(producer, 'key', 'build'), /outputs:\n\s+key: \$\{\{ steps\.key\.outputs\.key \}\}/)
  assert.match(jobOf(producer, 'key', 'build'), /key=webkit-runtime-\$\{\{ hashFiles\('tools\/webkit-runtime\/\*\*', 'tools\/build-webkit-runtime\.mjs'\) \}\}/)
  assert.match(producer, /pull_request:/)
  assert.match(producer, /push:\n\s+branches: \[main\]/)
  const build = jobOf(producer, 'build', 'publish')
  const publish = jobOf(producer, 'publish')
  assert.doesNotMatch(build, /permissions:/)
  assert.match(producer.slice(0, producer.indexOf('\njobs:')), /permissions:\n\s+contents: read\n/)
  assert.match(build, /desktop:webkit:build/)
  assert.match(build, /fetch-webkit-runtime\.mjs --key "\$KEY" --check/)
  assert.match(build, /name: Keep this pull request's runtime build\n\s+if: [^\n]*github\.event_name == 'pull_request'/)
  assert.match(build, /name: Pack the runtime for publishing\n\s+id: pack\n\s+if: [^\n]*github\.event_name != 'pull_request' && github\.ref == 'refs\/heads\/main'/)
  assert.match(publish, /if: github\.ref == 'refs\/heads\/main' && github\.event_name != 'pull_request' && needs\.build\.outputs\.packed == 'true'/)
  assert.match(publish, /contents: write\n\s+id-token: write\n/)
  assert.doesNotMatch(publish, /desktop:webkit:build|npm (ci|install|run)/)
  assert.match(publish, /cosign sign-blob --yes "\$KEY\.tar\.gz" --bundle "\$KEY\.tar\.gz\.sigstore\.json"/)
  assert.match(publish, /--prerelease \\\n\s+--latest=false/)
  assert.match(publish, /fetch-webkit-runtime\.mjs --key "\$KEY" --out published-runtime-check/)
  const ci = read('.github', 'workflows', 'ci.yml')
  const wait = jobOf(ci, 'webkit-runtime', 'linux-bundles')
  assert.match(wait, /wait-for-webkit-runtime\.mjs "webkit-runtime-\$\{\{ hashFiles\('tools\/webkit-runtime\/\*\*', 'tools\/build-webkit-runtime\.mjs'\) \}\}"/)
  assert.doesNotMatch(wait, /desktop:webkit:build|actions\/cache\/save/)
})

test('CI falls back to a cached build only on a pull request, and a release never does', () => {
  const ci = read('.github', 'workflows', 'ci.yml')
  assert.match(ci, /fetch-webkit-runtime\.mjs --key "webkit-runtime-[^"]+" --out webkit-runtime-output \$\{\{ github\.event_name == 'pull_request' && '--allow-missing' \|\| '' \}\}/)
  assert.match(ci, /name: Restore this pull request's own WebKitGTK runtime build\n\s+if: steps\.published-runtime\.outputs\.found != 'true' && github\.event_name == 'pull_request'/)
  const runtimeJob = jobOf(ci, 'webkit-runtime', 'linux-bundles')
  assert.ok(runtimeJob.indexOf('fetch-webkit-runtime.mjs') > runtimeJob.indexOf('wait-for-webkit-runtime.mjs'))
  assert.match(runtimeJob, /name: webkit-runtime-verified/)
  assert.match(jobOf(ci, 'linux-bundles', 'linux-installed'), /name: webkit-runtime-verified\n[\s\S]*tar -xf webkit-runtime-verified\.tar -C webkit-runtime-output --no-same-owner/)
  const release = read('.github', 'workflows', 'release-linux-early-access.yml')
  assert.match(release, /fetch-webkit-runtime\.mjs --key "webkit-runtime-[^"]+" --out webkit-runtime-output\n/)
  assert.doesNotMatch(release, /--allow-missing|path: webkit-runtime-output/)
})

test('a runtime release is checked by name, signer, archive members and links', () => {
  const key = `webkit-runtime-${'a'.repeat(64)}`
  assert.deepEqual(runtimeAssets(key), { tag: key, tarball: `${key}.tar.gz`, bundle: `${key}.tar.gz.sigstore.json` })
  assert.throws(() => runtimeAssets('webkit-runtime-../../etc'), /not a WebKitGTK runtime cache key/)
  assert.equal(RUNTIME_SIGNER, 'https://github.com/usesesame/sesame-desktop/.github/workflows/webkit-runtime.yml@refs/heads/main')
  const release = { tag_name: key, draft: false, prerelease: true, assets: [{ name: `${key}.tar.gz`, state: 'uploaded' }, { name: `${key}.tar.gz.sigstore.json`, state: 'uploaded' }] }
  assert.equal(publishedRelease(release, key), true)
  assert.equal(publishedRelease({ ...release, prerelease: false }, key), false)
  assert.equal(publishedRelease({ ...release, draft: true }, key), false)
  assert.equal(publishedRelease({ ...release, assets: release.assets.slice(0, 1) }, key), false)
  assert.equal(publishedRelease({ ...release, assets: [release.assets[0], { ...release.assets[1], state: 'starter' }] }, key), false)
  assert.equal(publishedRelease(null, key), false)
  assert.deepEqual(archiveProblems(['./', './build-record.txt', './stage/', './stage/usr/lib/x86_64-linux-gnu/libwebkit2gtk-4.1.so.0', './stage-sha256.txt']), [])
  assert.deepEqual(archiveProblems(['./build-record.txt', './stage/../../etc/passwd', './stage-sha256.txt', './stage/']), ['./stage/../../etc/passwd leaves the runtime folder'])
  assert.deepEqual(archiveProblems(['/etc/passwd', './build-record.txt', './stage/', './stage-sha256.txt']), ['/etc/passwd leaves the runtime folder'])
  assert.deepEqual(archiveProblems(['./build-record.txt', './stage/', './stage-sha256.txt', './extra.sh']), ['./extra.sh is not part of a runtime'])
  assert.deepEqual(archiveProblems(['./stage/']), ['the archive has no build-record.txt', 'the archive has no stage-sha256.txt'])
  const root = '/fictional/runtime'
  assert.equal(linkEscapes(root, `${root}/stage/usr/lib/libwebkit2gtk-4.1.so`, 'libwebkit2gtk-4.1.so.0'), false)
  assert.equal(linkEscapes(root, `${root}/stage/usr/lib/libz.so`, '/usr/lib/libz.so.1'), true)
  assert.equal(linkEscapes(root, `${root}/stage/usr/lib/escape`, '../../../../etc/shadow'), true)
  assert.equal(linkEscapes(root, `${root}/stage/usr/lib/sibling`, '../../../../runtime-other/file'), true)
})

test('no app release tool mistakes a runtime release for a Sesame release', () => {
  const key = `webkit-runtime-${'b'.repeat(64)}`
  const app = { tag_name: 'v0.6.0', draft: false, prerelease: false, assets: [{ name: 'Sesame_0.6.0_amd64.deb', state: 'uploaded' }, { name: 'SHA256SUMS-linux', state: 'uploaded' }] }
  const runtime = { tag_name: key, draft: false, prerelease: true, assets: [{ name: 'Sesame_0.7.0_amd64.deb', state: 'uploaded' }, { name: 'SHA256SUMS-linux', state: 'uploaded' }] }
  assert.equal(selectPreviousLinuxRelease([[runtime, app]], '0.7.0').tag, 'v0.6.0')
  assert.ok(!new RegExp('^v[0-9]+\\.[0-9]+\\.[0-9]+$').test(key))
  assert.match(read('.github', 'workflows', 'update-freshness.yml'), /--exclude-pre-releases/)
  for (const workflow of ['release-early-access.yml', 'release-linux-early-access.yml']) {
    assert.match(read('.github', 'workflows', workflow), /tags: \['v\*\.\*\.\*'\]/)
  }
})

test('the wait ends only on the exact runtime key in a cache this run can restore', () => {
  const key = 'webkit-runtime-aaaa'
  const refs = ['refs/pull/401/merge', 'refs/heads/main']
  assert.equal(runtimeCached([], key, refs), false)
  assert.equal(runtimeCached([{ key: 'webkit-runtime-aaaabbbb', ref: 'refs/heads/main' }], key, refs), false)
  assert.equal(runtimeCached([{ key, ref: 'refs/pull/7/merge' }], key, refs), false)
  assert.equal(runtimeCached([{ key, ref: 'refs/pull/401/merge' }], key, refs), true)
  assert.equal(runtimeCached([{ key, ref: 'refs/heads/main' }], key, refs), true)
})

const unpublishedWait = (event, extra = {}) => {
  const calls = { sleeps: 0, cacheLookups: 0 }
  const run = waitForRuntime({
    key: 'webkit-runtime-aaaa',
    event,
    ref: 'refs/pull/7/merge',
    deadline: Date.now() + 30 * 60_000,
    isPublished: async () => false,
    cachedRuntimes: async () => { calls.cacheLookups += 1; return [] },
    sleep: async () => { calls.sleeps += 1; if (calls.sleeps > 2) throw new Error('kept waiting') },
    log: () => {},
    ...extra,
  })
  return { run, calls }
}

test('a merge queue run stops at once when the runtime is not published', async () => {
  const { run, calls } = unpublishedWait('merge_group')
  await assert.rejects(run, /merge queue uses only a published WebKitGTK runtime, and webkit-runtime-aaaa is not published/)
  assert.deepEqual(calls, { sleeps: 0, cacheLookups: 0 })
})

test('a pull request run still waits for its own cached build, and a merge queue run never reads one', async () => {
  const pull = unpublishedWait('pull_request')
  await assert.rejects(pull.run, /kept waiting/)
  assert.equal(pull.calls.cacheLookups, 3)
  const cached = unpublishedWait('pull_request', { cachedRuntimes: async () => [{ key: 'webkit-runtime-aaaa', ref: 'refs/pull/7/merge' }] })
  await cached.run
  const queue = unpublishedWait('merge_group', { cachedRuntimes: async () => [{ key: 'webkit-runtime-aaaa', ref: 'refs/pull/7/merge' }] })
  await assert.rejects(queue.run, /merge queue uses only a published/)
  const published = unpublishedWait('merge_group', { isPublished: async () => true })
  await published.run
  assert.equal(published.calls.sleeps, 0)
})

test('the merge queue and pull requests run CI, and the release workflows do not', () => {
  const source = read('.github', 'workflows', 'ci.yml')
  assert.match(source.slice(0, source.indexOf('\njobs:')), /\non:\n {2}pull_request:\n {2}merge_group:\n/, 'ci.yml')
  for (const workflow of ['release-early-access.yml', 'release-linux-early-access.yml', 'webkit-runtime.yml', 'update-freshness.yml']) {
    assert.doesNotMatch(read('.github', 'workflows', workflow), /merge_group/, workflow)
  }
})

test('the installer stops when dpkg cannot say who owns the files it would replace', () => {
  const unowned = Object.assign(new Error('Command failed'), { code: 1, stderr: 'dpkg-query: no path found matching pattern /usr/lib/x86_64-linux-gnu/webkit2gtk-4.1/WebKitGPUProcess\n', stdout: '' })
  assert.equal(ownerLookupFailure({ stdout: 'libwebkit2gtk-4.1-0:amd64: /usr/lib/x86_64-linux-gnu/libwebkit2gtk-4.1.so.0\n' }), null)
  assert.equal(ownerLookupFailure(unowned), null)
  assert.match(ownerLookupFailure(Object.assign(new Error('spawn dpkg-query ENOENT'), { code: 'ENOENT' })), /ENOENT/)
  assert.match(ownerLookupFailure(Object.assign(new Error('Command failed'), { code: 2, stderr: 'dpkg-query: error: cannot access archive\n' })), /cannot access archive/)
  assert.match(ownerLookupFailure(Object.assign(new Error('Command failed'), { code: null, signal: 'SIGKILL', stderr: '' })), /SIGKILL/)
  assert.match(ownerLookupFailure(Object.assign(new Error('Command failed'), { code: 1, stderr: 'dpkg-query: error: database is locked\n' })), /database is locked/)
})

test('the installer names each library the pinned WebKitGTK needs and the system lacks', () => {
  assert.ok(isLinkedFile('/usr/lib/x86_64-linux-gnu/libwebkit2gtk-4.1.so.0.24.6'))
  assert.ok(isLinkedFile('/usr/lib/x86_64-linux-gnu/webkit2gtk-4.1/WebKitWebProcess'))
  assert.ok(!isLinkedFile('/usr/lib/x86_64-linux-gnu/pkgconfig/webkit2gtk-4.1.pc'))
  const output = '\tlinux-vdso.so.1 (0x00007ffd)\n\tlibavif.so.16 => not found\n\tlibz.so.1 => /lib/x86_64-linux-gnu/libz.so.1 (0x00007f)\n\tlibjxl.so.0.7 => not found\n'
  assert.deepEqual(missingLibraries('/usr/lib/x86_64-linux-gnu/webkit2gtk-4.1/WebKitWebProcess', output), [
    '/usr/lib/x86_64-linux-gnu/webkit2gtk-4.1/WebKitWebProcess needs libavif.so.16',
    '/usr/lib/x86_64-linux-gnu/webkit2gtk-4.1/WebKitWebProcess needs libjxl.so.0.7',
  ])
  assert.deepEqual(missingLibraries('/usr/lib/x86_64-linux-gnu/libz.so.1', '\tlibc.so.6 => /lib/x86_64-linux-gnu/libc.so.6 (0x7f)\n'), [])
})

test('the installer stops when ldd cannot check a file', () => {
  const file = '/usr/lib/x86_64-linux-gnu/libwebkit2gtk-4.1.so.0.24.6'
  assert.equal(linkCheckFailure(file, { stdout: '\tlibz.so.1 => /lib/x86_64-linux-gnu/libz.so.1 (0x7f)\n' }), null)
  assert.match(linkCheckFailure(file, Object.assign(new Error('spawn ldd ENOENT'), { code: 'ENOENT' })), /ldd could not check .*libwebkit2gtk.*ENOENT/)
  assert.match(linkCheckFailure(file, Object.assign(new Error('Command failed'), { code: 1, stderr: 'ldd: exited with unknown exit code (139)\n' })), /unknown exit code/)
  assert.match(linkCheckFailure(file, Object.assign(new Error('Command failed'), { code: null, signal: 'SIGKILL' })), /SIGKILL/)
})
