import assert from 'node:assert/strict'
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { test } from 'node:test'
import { fileURLToPath } from 'node:url'

import { findMissingFixes } from './check-webkitgtk-advisories.mjs'
import { containerArguments, containerName, containerState, readSource, tarballName, verifyTarball } from './build-webkit-runtime.mjs'

const recipe = fileURLToPath(new URL('./webkit-runtime/', import.meta.url))
const read = (name) => readFileSync(join(recipe, name), 'utf8').replace(/\r\n/g, '\n')

test('the pinned source names a current release, both hashes and the upstream key', () => {
  const source = readSource()
  assert.equal(source.apiVersion, '4.1')
  assert.equal(source.signingKeyFingerprint, '5AA3BC334FD7E3369E7C77B291C559DBE4C9123B')
  assert.equal(tarballName(source), `webkitgtk-${source.version}.tar.xz`)
  assert.equal(source.url, `https://webkitgtk.org/releases/${tarballName(source)}`)
  assert.equal(source.signatureUrl, `${source.url}.asc`)
})

test('the pinned runtime covers WSA-2026-0008', () => {
  const source = readSource()
  const advisory = { id: 'WSA-2026-0008', fixed: ['2.54.3', '2.54.4'] }
  assert.deepEqual(findMissingFixes('2.54.3', [advisory]), [{ id: advisory.id, needed: '2.54.4' }])
  assert.deepEqual(findMissingFixes(source.version, [advisory]), [])
  assert.ok(source.fixes.includes(advisory.id))
})

test('a tarball that differs from the pinned hashes is refused', () => {
  const source = readSource()
  assert.throws(() => verifyTarball(Buffer.from('fictional tarball'), source), /does not match the pinned hashes/)
})

test('a source file with a loose pin is refused', () => {
  const folder = mkdtempSync(join(tmpdir(), 'sesame-webkit-source-'))
  try {
    const pinned = readSource()
    const cases = [
      [{ builderImage: 'ubuntu:24.04' }, /pinned by digest/],
      [{ sha256: 'ABC' }, /SHA-256/],
      [{ signingKeyFingerprint: '6C1009B693975393' }, /full key fingerprint/],
      [{ aptSnapshot: 'latest' }, /UTC timestamp/],
      [{ url: '' }, /needs url/],
    ]
    for (const [change, message] of cases) {
      const file = join(folder, 'source.json')
      writeFileSync(file, JSON.stringify({ ...pinned, ...change }))
      assert.throws(() => readSource(file), message)
    }
  } finally {
    rmSync(folder, { recursive: true, force: true })
  }
})

test('the builder image matches the pinned digest', () => {
  const source = readSource()
  assert.match(read('Dockerfile'), new RegExp(`^FROM ${source.builderImage.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}$`, 'm'))
})

test('the builder image takes every package from the pinned snapshot', () => {
  const dockerfile = read('Dockerfile')
  assert.ok(dockerfile.includes(`-e 's#^URIs: http://\\(archive\\|security\\)\\.ubuntu\\.com/ubuntu/$#URIs: https://snapshot.ubuntu.com/ubuntu/'"$APT_SNAPSHOT"'/#'`))
  assert.match(dockerfile, /! grep -v "\^URIs: https:\/\/snapshot\.ubuntu\.com\/ubuntu\/\$APT_SNAPSHOT\/\$"/)
  assert.doesNotMatch(dockerfile, /APT::Snapshot/)
  const commands = dockerfile.match(/apt-get [^\n&]*/g).map((command) => command.replace(/\s*\\$/, ''))
  const unverified = commands.filter((command) => command.includes('Verify-Peer=false'))
  assert.deepEqual(unverified, [
    'apt-get -o Acquire::https::Verify-Peer=false update',
    'apt-get -o Acquire::https::Verify-Peer=false install -y --no-install-recommends ca-certificates',
  ])
  const firstVerified = dockerfile.indexOf('apt-get update')
  assert.ok(firstVerified > dockerfile.lastIndexOf('Verify-Peer=false') && firstVerified < dockerfile.indexOf('build-dep'))
})

test('the build checks the hash and the signature before it unpacks anything', () => {
  const script = read('build-inside.sh')
  const hash = script.indexOf('sha256sum --check --strict')
  const signature = script.indexOf('VALIDSIG ${WEBKIT_KEY_FINGERPRINT}')
  const unpack = script.indexOf('tar -xJf')
  assert.ok(hash > 0 && signature > hash && unpack > signature)
  assert.match(script, /^set -euo pipefail$/m)
})

test('the build keeps the Tauri interface and every engine default that Sesame relies on', () => {
  const script = read('build-inside.sh')
  assert.match(script, /-DUSE_GTK4=OFF/)
  assert.match(script, /-DUSE_AVIF=OFF/)
  assert.match(script, /-DUSE_JPEGXL=OFF/)
  assert.match(script, /-DCMAKE_BUILD_TYPE=Release/)
  for (const forbidden of ['ENABLE_JIT', 'ENABLE_BUBBLEWRAP_SANDBOX', 'ENABLE_WEBGL', 'USE_SKIA', 'ENABLE_MEDIA_SOURCE', 'ENABLE_MEDIA_STREAM', 'USE_SYSTEM_MALLOC']) {
    assert.doesNotMatch(script, new RegExp(`-D${forbidden}=`), forbidden)
  }
})

test('the container build has no network and no extra privileges', () => {
  const source = readSource()
  const args = containerArguments({ source, input: '/fictional/input', output: '/fictional/output', work: '/fictional/work', image: 'fictional-image', user: '4242:4242' })
  assert.deepEqual(args.slice(args.indexOf('--user'), args.indexOf('--user') + 2), ['--user', '4242:4242'])
  assert.deepEqual(args.slice(args.indexOf('--network'), args.indexOf('--network') + 2), ['--network', 'none'])
  assert.ok(args.includes('no-new-privileges'))
  assert.deepEqual(args.slice(args.indexOf('--cap-drop'), args.indexOf('--cap-drop') + 2), ['--cap-drop', 'ALL'])
  assert.ok(args.includes('/fictional/input:/input:ro'))
  assert.ok(args.includes('--detach'))
  assert.ok(!args.includes('--rm'))
})

test('a rebuild reuses the unpacked source only for the same tarball', () => {
  const script = read('build-inside.sh')
  assert.match(script, /stamp="\$work\/source-\$\{WEBKIT_SHA256\}"/)
  assert.ok(script.indexOf('if [ ! -f "$stamp" ]') < script.indexOf('tar -xJf'))
})

test('a build owns the container of its own work folder and leaves a running one alone', () => {
  const source = readSource()
  assert.equal(containerName(source, '/fictional/work-a'), containerName(source, '/fictional/work-a'))
  assert.notEqual(containerName(source, '/fictional/work-a'), containerName(source, '/fictional/work-b'))
  assert.match(containerName(source, '/fictional/work-a'), /^sesame-webkitgtk-build-[0-9.]+-[0-9a-f]{12}$/)
  assert.equal(containerState({ status: 1, stdout: '' }), 'absent')
  assert.equal(containerState({ status: 0, stdout: 'true\n' }), 'running')
  assert.equal(containerState({ status: 0, stdout: 'false\n' }), 'stopped')
  const script = readFileSync(fileURLToPath(new URL('./build-webkit-runtime.mjs', import.meta.url)), 'utf8')
  assert.doesNotMatch(script, /'rm', '--force'/)
  assert.ok(script.indexOf("state === 'running'") < script.indexOf("run('docker', ['rm', name])"))
})

test('the old engine notice uses the pinned WebKitGTK release as its floor', () => {
  const source = readSource()
  const engine = readFileSync(fileURLToPath(new URL('../src-tauri/src/adapters/platform/web_engine.rs', import.meta.url)), 'utf8')
  const floor = engine.match(/pub const WEBKITGTK_FLOOR: \(u32, u32, u32\) = \((\d+), (\d+), (\d+)\);/)
  assert.ok(floor, 'web_engine.rs declares WEBKITGTK_FLOOR')
  assert.equal(floor.slice(1).join('.'), source.version)
})
