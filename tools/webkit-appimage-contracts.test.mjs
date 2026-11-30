import assert from 'node:assert/strict'
import { mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { test } from 'node:test'

import { checkedUpstream, collectSbomAdvisories } from './audit-sbom.mjs'
import { advisoryLinks, compareVersions, findMissingFixes, fixedVersions, shippedVersion } from './check-webkitgtk-advisories.mjs'
import { buildInventory, readBuildId } from './create-appimage-sbom.mjs'
import { isLinkedFile, linkCheckFailure, missingLibraries, ownerLookupFailure, parseOwners, planInstall } from './install-webkit-runtime.mjs'
import { runtimeCached } from './wait-for-webkit-runtime.mjs'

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
      'fail-on-cache-miss: true',
      '--bundles deb,rpm\n',
      'install-webkit-runtime.mjs --runtime webkit-runtime-output',
      '--bundles appimage\n',
      'install-webkit-runtime.mjs --restore',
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

test('a run that a newer push cannot cancel builds and keeps the runtime that CI and releases restore', () => {
  const producer = read('.github', 'workflows', 'webkit-runtime.yml')
  assert.match(producer, /cancel-in-progress: false/)
  assert.match(producer, /pull_request:/)
  assert.match(producer, /push:\n\s+branches: \[main\]/)
  assert.match(producer, /actions\/cache\/restore@[0-9a-f]{40}/)
  assert.match(producer, /lookup-only: true/)
  assert.match(producer, /actions\/cache\/save@[0-9a-f]{40}/)
  assert.match(producer, /desktop:webkit:build/)
  assert.equal(producer.split(cacheKey).length - 1, 2)
  const ci = read('.github', 'workflows', 'ci.yml')
  const job = ci.slice(ci.indexOf('\n  webkit-runtime:'), ci.indexOf('\n  linux-bundles:'))
  assert.match(job, /wait-for-webkit-runtime\.mjs "webkit-runtime-\$\{\{ hashFiles\('tools\/webkit-runtime\/\*\*', 'tools\/build-webkit-runtime\.mjs'\) \}\}"/)
  assert.match(job, /actions: read/)
  assert.doesNotMatch(job, /desktop:webkit:build|actions\/cache\/save/)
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
