import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import test from 'node:test'

import {
  cargoDependencyRoles,
  compiledCrates,
  dependencyRoleProperty,
  describedApp,
  markDependencyRoles,
  markNeverCompiled,
  markVendoredGlib,
  npmComponents,
  neverCompiledProperty,
  pulledInByProperty,
  vendorTreeDigest,
} from './create-sbom.mjs'
import { assertSbomOfApp, chosenApp, releasedPlatforms } from './release-app.mjs'
import { packageNameFromModuleId, readShippedPackages, shippedInventory } from './shipped-packages.mjs'

const root = dirname(dirname(fileURLToPath(import.meta.url)))
const version = JSON.parse(readFileSync(join(root, 'package.json'), 'utf8')).version
const shippedFixture = ['@tauri-apps/api', '@tauri-apps/plugin-dialog', 'svelte']

function readNpmLock() {
  return JSON.parse(readFileSync(join(root, 'package-lock.json'), 'utf8'))
}

function lockName(location, entry) {
  return entry.name ?? location.slice(location.lastIndexOf('node_modules/') + 'node_modules/'.length)
}

function generate(shipped = shippedFixture, args = []) {
  const output = mkdtempSync(join(tmpdir(), 'sesame-sbom-'))
  try {
    const shippedFile = join(output, 'shipped-npm-packages.json')
    const moduleIds = shipped.map((name) => join(root, 'node_modules', name, 'index.js'))
    writeFileSync(shippedFile, `${JSON.stringify(shippedInventory(moduleIds, root), null, 2)}\n`)
    execFileSync(process.execPath, [join(root, 'tools', 'create-sbom.mjs'), ...args], {
      cwd: root,
      env: {
        ...process.env,
        SESAME_SBOM_OUTPUT_DIR: output,
        SESAME_SHIPPED_PACKAGES: shippedFile,
      },
    })
    return {
      bom: JSON.parse(readFileSync(join(output, `sesame-${version}.cdx.json`), 'utf8')),
      provenance: JSON.parse(readFileSync(join(output, `sesame-${version}.provenance.json`), 'utf8')),
    }
  } finally {
    rmSync(output, { recursive: true, force: true })
  }
}

test('the bill of materials records a hash and an accurate scope for every npm package', () => {
  const { bom } = generate()
  assert.ok(bom.components.length > 500, 'the bill of materials is missing most of the graph')
  const registry = bom.components.filter((component) => component.purl.startsWith('pkg:cargo/'))
  const withoutHash = registry.filter((component) => !component.hashes?.length)
  const pathSources = withoutHash.filter((component) =>
    component.properties?.some((property) => property.name === 'sesame:source' && property.value === 'path'),
  )
  assert.deepEqual(
    withoutHash.map((component) => component.name).sort(),
    pathSources.map((component) => component.name).sort(),
    'a registry package has no checksum and is not declared as a path source',
  )
  const scopes = new Map()
  for (const [location, entry] of Object.entries(readNpmLock().packages ?? {})) {
    if (!location.includes('node_modules/')) continue
    const name = lockName(location, entry)
    scopes.set(
      `${name}@${entry.version}`,
      entry.dev && !shippedFixture.includes(name) ? 'excluded' : 'required',
    )
  }
  const npm = bom.components.filter((component) => component.purl.startsWith('pkg:npm/'))
  assert.ok(npm.length > 100, 'the npm packages are missing')
  assert.ok(npm.some((component) => component.scope === 'excluded'), 'no build-only npm package is marked excluded')
  assert.ok(npm.some((component) => component.scope === 'required'), 'no shipped npm package is marked required')
  for (const component of npm) {
    assert.ok(component.hashes?.length === 1, `${component.name} has no integrity hash`)
    assert.equal(
      component.scope,
      scopes.get(`${component.name}@${component.version}`),
      `${component.name} has the wrong scope for its lock entry`,
    )
  }
  for (const component of npm) {
    if (shippedFixture.includes(component.name)) {
      assert.equal(
        component.scope,
        'required',
        `${component.name} builds into the shipped bundle and must be required`,
      )
    }
  }
  const scopeOf = (name) => npm.find((component) => component.name === name)?.scope
  assert.equal(scopeOf('svelte'), 'required', 'svelte compiles into the shipped frontend')
  assert.equal(scopeOf('@tauri-apps/api'), 'required', 'scoped runtime dependencies stay required')
  assert.equal(scopeOf('vite'), 'excluded', 'vite modules are virtual in the bundle and it stays build-only')
  assert.equal(scopeOf('vitest'), 'excluded', 'vitest is build-only and must be excluded')
})

test('aliased npm packages are recorded under the real package name', () => {
  const { bom } = generate()
  const aliases = Object.entries(readNpmLock().packages ?? {}).filter(
    ([location, entry]) => location.includes('node_modules/') && entry.name,
  )
  assert.ok(aliases.length > 0, 'the lockfile has no aliased packages, so this test would prove nothing')
  const npm = bom.components.filter((component) => component.purl.startsWith('pkg:npm/'))
  for (const [location, entry] of aliases) {
    assert.ok(
      npm.some(
        (component) =>
          component.name === entry.name &&
          component.version === entry.version &&
          component.purl === `pkg:npm/${entry.name}@${entry.version}`,
      ),
      `${location} is not recorded as ${entry.name}@${entry.version}`,
    )
  }
})

test('the vendored glib tree is recorded by digest', () => {
  const { bom, provenance } = generate()
  const glib = bom.components.find((component) => component.name === 'glib' && component.purl.startsWith('pkg:cargo/'))
  assert.ok(glib, 'the vendored glib package is missing')
  const property = glib.properties?.find((entry) => entry.name === 'sesame:vendor-tree-sha256')
  assert.match(property?.value ?? '', /^[0-9a-f]{64}$/)
  assert.equal(provenance.source.vendorTreeSha256, property.value)
})

test('the vendored tree digest hashes forward-slash relative paths in a nested tree', async () => {
  const tree = mkdtempSync(join(tmpdir(), 'sesame-vendor-tree-'))
  try {
    mkdirSync(join(tree, 'nested', 'deeper'), { recursive: true })
    writeFileSync(join(tree, 'top.txt'), 'fictional top')
    writeFileSync(join(tree, 'nested', 'deeper', 'leaf.txt'), 'fictional leaf')
    const expected = createHash('sha256')
    for (const [relative, content] of [
      ['nested/deeper/leaf.txt', 'fictional leaf'],
      ['top.txt', 'fictional top'],
    ]) {
      expected.update(relative)
      expected.update('\0')
      expected.update(content)
      expected.update('\0')
    }
    assert.equal(await vendorTreeDigest(tree, tree), expected.digest('hex'))
  } finally {
    rmSync(tree, { recursive: true, force: true })
  }
})

test('module ids map to npm package names, including scoped packages', () => {
  assert.equal(packageNameFromModuleId('/repo/node_modules/svelte/src/index-client.js'), 'svelte')
  assert.equal(
    packageNameFromModuleId('/repo/node_modules/@sveltejs/vite-plugin-svelte/src/index.js'),
    '@sveltejs/vite-plugin-svelte',
  )
  assert.equal(packageNameFromModuleId('C:\\repo\\node_modules\\@scope\\pkg\\index.js'), '@scope/pkg')
  assert.equal(
    packageNameFromModuleId('/repo/node_modules/.pnpm/@scope+pkg@1.0.0/node_modules/@scope/pkg/index.js'),
    '@scope/pkg',
  )
  assert.equal(packageNameFromModuleId('\0vite/modulepreload-polyfill.js'), null)
  assert.equal(packageNameFromModuleId('/repo/src/main.ts'), null)
})

test('the bill of materials refuses to classify npm packages without a shipped manifest', () => {
  const output = mkdtempSync(join(tmpdir(), 'sesame-sbom-missing-'))
  try {
    assert.throws(
      () =>
        execFileSync(process.execPath, [join(root, 'tools', 'create-sbom.mjs')], {
          cwd: root,
          env: {
            ...process.env,
            SESAME_SBOM_OUTPUT_DIR: output,
            SESAME_SHIPPED_PACKAGES: join(output, 'missing.json'),
          },
          stdio: 'pipe',
        }),
      (error) => {
        assert.equal(error.status, 1)
        assert.match(String(error.stderr), /npm run desktop:build/)
        return true
      },
    )
  } finally {
    rmSync(output, { recursive: true, force: true })
  }
})

test('a crate the lock file lists and no build compiles is marked and the built crates are not', () => {
  const { bom } = generate()
  const crate = (name) => bom.components.filter((component) => component.purl?.startsWith(`pkg:cargo/${name}@`))
  const marked = (component) =>
    (component.properties ?? []).some(
      (property) => property.name === neverCompiledProperty.name && property.value === neverCompiledProperty.value,
    )
  for (const name of ['sesame', 'sesame-core', 'sesame-app', 'sesame-sync', 'tauri', 'time', 'glib', 'serde_with']) {
    const found = crate(name)
    assert.ok(found.length > 0, `${name} is missing from the bill of materials`)
    assert.ok(!found.some(marked), `${name} is built and must be audited`)
  }
  const unbuilt = bom.components.filter(marked)
  assert.ok(unbuilt.length > 0 && unbuilt.length < 60, `${unbuilt.length} crates are marked as never compiled`)
  assert.ok(unbuilt.every((component) => component.purl.startsWith('pkg:cargo/') && component.scope === 'excluded'))
  assert.deepEqual(crate('pkcs8').map(marked), [true])
})

test('cargo tree lines are read as crate names and versions', () => {
  const compiled = compiledCrates(
    'fictional-app v0.1.0 (/work/fictional-app)\nfictional-macro v2.0.1 (proc-macro)\nfictional-lib v1.2.3\nfictional-lib v1.2.3\n\n',
  )
  assert.deepEqual([...compiled].sort(), ['fictional-app@0.1.0', 'fictional-lib@1.2.3', 'fictional-macro@2.0.1'])
})

test('the bill of materials refuses a crate list that leaves out a workspace crate', () => {
  const components = () => [
    { name: 'fictional-app', version: '0.1.0', properties: [{ name: 'sesame:source', value: 'path' }] },
    { name: 'fictional-lib', version: '1.2.3' },
    { name: 'fictional-optional', version: '3.0.0' },
  ]
  assert.throws(() => markNeverCompiled(components(), new Set()), /workspace crates/)
  assert.throws(() => markNeverCompiled(components(), new Set(['fictional-lib@1.2.3'])), /workspace crates/)
  const listed = components()
  markNeverCompiled(listed, new Set(['fictional-app@0.1.0', 'fictional-lib@1.2.3']))
  assert.deepEqual(
    listed.map((component) => component.scope ?? 'built'),
    ['built', 'built', 'excluded'],
  )
})

const fictionalMetadata = () => {
  const ids = {
    app: 'path+file:///work/app#fictional-app@0.1.0',
    core: 'path+file:///work/core#fictional-core@0.1.0',
    framework: 'registry+https://github.com/rust-lang/crates.io-index#fictional-framework@2.0.0',
    bus: 'registry+https://github.com/rust-lang/crates.io-index#fictional-bus@5.0.0',
    names: 'registry+https://github.com/rust-lang/crates.io-index#fictional-names@4.0.0',
    shared: 'registry+https://github.com/rust-lang/crates.io-index#fictional-shared@1.0.0',
    stray: 'registry+https://github.com/rust-lang/crates.io-index#fictional-stray@1.0.0',
  }
  const packages = Object.values(ids).map((id) => {
    const [name, version] = id.split('#')[1].split('@')
    return { id, name, version }
  })
  const node = (id, deps) => ({ id, deps: deps.map((pkg) => ({ pkg })) })
  return {
    ids,
    metadata: {
      packages,
      workspace_members: [ids.app, ids.core],
      resolve: {
        nodes: [
          node(ids.app, [ids.core, ids.framework, ids.bus]),
          node(ids.core, [ids.shared]),
          node(ids.framework, [ids.bus, ids.shared]),
          node(ids.bus, [ids.names]),
          node(ids.names, []),
          node(ids.shared, []),
          node(ids.stray, []),
        ],
      },
    },
  }
}

test('crates a workspace member names are direct and the rest record what pulls them in', () => {
  const { metadata } = fictionalMetadata()
  const roles = cargoDependencyRoles(metadata)
  const shown = Object.fromEntries([...roles].map(([key, role]) => [key, [role.direct, [...role.pulledInBy].sort()]]))
  assert.deepEqual(shown, {
    'fictional-app@0.1.0': [true, []],
    'fictional-core@0.1.0': [true, []],
    'fictional-framework@2.0.0': [true, []],
    'fictional-bus@5.0.0': [true, []],
    'fictional-names@4.0.0': [false, ['fictional-bus', 'fictional-framework']],
    'fictional-shared@1.0.0': [true, []],
    'fictional-stray@1.0.0': [true, []],
  })
  assert.throws(() => cargoDependencyRoles({ ...metadata, workspace_members: [] }), /workspace crates/)
})

test('a crate the metadata does not place is marked direct', () => {
  const { metadata } = fictionalMetadata()
  const components = [
    { name: 'fictional-app', version: '0.1.0', properties: [{ name: 'sesame:source', value: 'path' }] },
    { name: 'fictional-names', version: '4.0.0' },
    { name: 'fictional-bus', version: '5.0.0' },
    { name: 'fictional-unknown', version: '9.0.0' },
  ]
  markDependencyRoles(components, cargoDependencyRoles(metadata))
  const role = (component) => component.properties.filter((property) => property.name === dependencyRoleProperty).map((property) => property.value)
  assert.deepEqual(components.map(role), [['direct'], ['transitive'], ['direct'], ['direct']])
  assert.deepEqual(
    components[1].properties.find((property) => property.name === pulledInByProperty).value,
    'fictional-bus, fictional-framework',
  )
  assert.ok(components.every((component, index) => index === 1 || !component.properties.some((property) => property.name === pulledInByProperty)))
  const orphan = [{ name: 'fictional-missing', version: '0.1.0', properties: [{ name: 'sesame:source', value: 'path' }] }]
  assert.throws(() => markDependencyRoles(orphan, cargoDependencyRoles(metadata)), /workspace crates/)
})

test('every cargo crate in the bill of materials says whether a Sesame crate names it directly', () => {
  const { bom } = generate()
  const cargo = bom.components.filter((component) => component.purl.startsWith('pkg:cargo/'))
  const role = (component) =>
    component.properties.filter((property) => property.name === dependencyRoleProperty).map((property) => property.value)
  for (const component of cargo) {
    assert.equal(role(component).length, 1, `${component.name} has no single dependency role`)
  }
  const roleOf = (name) => cargo.filter((component) => component.name === name).map((component) => role(component)[0])
  for (const name of ['sesame', 'sesame-core', 'sesame-app', 'sesame-sync', 'tauri', 'zbus', 'time', 'serde']) {
    assert.ok(roleOf(name).includes('direct'), `${name} is named by a workspace crate`)
  }
  const zvariant = cargo.find((component) => component.name === 'zvariant')
  assert.deepEqual(role(zvariant), ['transitive'])
  assert.match(zvariant.properties.find((property) => property.name === pulledInByProperty).value, /\bzbus\b/)
})

test('an aliased npm package that the bundle lists under its folder name is required', () => {
  const lock = {
    packages: {
      '': { name: 'example-app' },
      'node_modules/example-alias': { name: 'example-real', version: '3.0.0', dev: true, integrity: 'sha512-AAAA' },
      'node_modules/@example/scoped-alias': { name: '@example/scoped-real', version: '1.0.0', dev: true },
      'node_modules/example-tool': { version: '2.0.0', dev: true },
    },
  }
  const scopes = (shipped) =>
    Object.fromEntries(npmComponents(lock, new Set(shipped)).map((component) => [component.purl, component.scope]))
  assert.deepEqual(scopes(['example-alias', '@example/scoped-alias']), {
    'pkg:npm/example-real@3.0.0': 'required',
    'pkg:npm/@example/scoped-real@1.0.0': 'required',
    'pkg:npm/example-tool@2.0.0': 'excluded',
  })
  assert.deepEqual(scopes(['example-real']), {
    'pkg:npm/example-real@3.0.0': 'required',
    'pkg:npm/@example/scoped-real@1.0.0': 'excluded',
    'pkg:npm/example-tool@2.0.0': 'excluded',
  })
  assert.deepEqual(Object.values(scopes([])), ['excluded', 'excluded', 'excluded'])
})

test('only the vendored glib crate carries the vendor tree digest', () => {
  const vendored = { name: 'glib', version: '0.18.5', purl: 'pkg:cargo/glib@0.18.5', properties: [{ name: 'sesame:source', value: 'path' }] }
  const registry = { name: 'glib', version: '0.20.0', purl: 'pkg:cargo/glib@0.20.0', properties: [{ name: dependencyRoleProperty, value: 'direct' }] }
  const bare = { name: 'glib', version: '0.19.0', purl: 'pkg:cargo/glib@0.19.0' }
  const other = { name: 'example-crate', version: '1.0.0', purl: 'pkg:cargo/example-crate@1.0.0', properties: [{ name: 'sesame:source', value: 'path' }] }
  markVendoredGlib([vendored, registry, bare, other], 'a'.repeat(64))
  const digestOf = (component) => component.properties?.find((property) => property.name === 'sesame:vendor-tree-sha256')?.value
  assert.equal(digestOf(vendored), 'a'.repeat(64))
  assert.equal(digestOf(registry), undefined)
  assert.equal(digestOf(bare), undefined)
  assert.equal(digestOf(other), undefined)
})

test('the shipped package list is accepted only for the inputs it was built from', async () => {
  const base = mkdtempSync(join(tmpdir(), 'sesame-shipped-inputs-'))
  try {
    mkdirSync(join(base, 'src'), { recursive: true })
    writeFileSync(join(base, 'package-lock.json'), '{"name":"example-app"}\n')
    writeFileSync(join(base, 'vite.config.ts'), 'export default {}\n')
    writeFileSync(join(base, 'index.html'), '<script type="module" src="/src/main.ts"></script>\n')
    writeFileSync(join(base, 'src', 'main.ts'), "import 'example-ui'\n")
    const moduleIds = [
      join(base, 'index.html'),
      `${join(base, 'src', 'main.ts')}?used`,
      join(base, 'node_modules', 'example-ui', 'index.js'),
      join(base, 'node_modules', '@example', 'widgets', 'index.js'),
      '\0vite/modulepreload-polyfill.js',
    ]
    const inventory = shippedInventory(moduleIds, base)
    assert.deepEqual(inventory.packages, ['@example/widgets', 'example-ui'])
    assert.deepEqual(inventory.inputs.map((input) => input.path), ['index.html', 'package-lock.json', 'src/main.ts', 'vite.config.ts'])
    const file = join(base, 'shipped-npm-packages.json')
    const write = (value) => writeFileSync(file, `${JSON.stringify(value)}\n`)
    write(inventory)
    assert.deepEqual([...(await readShippedPackages(file, base))], ['@example/widgets', 'example-ui'])

    writeFileSync(join(base, 'src', 'main.ts'), "import 'example-ui'\nimport 'example-dev-tool'\n")
    await assert.rejects(readShippedPackages(file, base), /src\/main\.ts has changed/)
    writeFileSync(join(base, 'src', 'main.ts'), "import 'example-ui'\n")
    await readShippedPackages(file, base)
    writeFileSync(join(base, 'package-lock.json'), '{"name":"example-app","lockfileVersion":3}\n')
    await assert.rejects(readShippedPackages(file, base), /package-lock\.json has changed/)
    writeFileSync(join(base, 'package-lock.json'), '{"name":"example-app"}\n')

    const rejected = {
      'an older plain list': inventory.packages,
      'no inputs': { packages: inventory.packages },
      'empty inputs': { packages: inventory.packages, inputs: [] },
      'no lock file': { packages: inventory.packages, inputs: inventory.inputs.filter((input) => input.path !== 'package-lock.json') },
      'a path outside the tree': { ...inventory, inputs: [...inventory.inputs, { path: '../outside.ts', sha256: 'a'.repeat(64) }] },
      'an absolute path': { ...inventory, inputs: [...inventory.inputs, { path: join(base, 'index.html'), sha256: inventory.inputs[0].sha256 }] },
      'a missing input': { ...inventory, inputs: [...inventory.inputs, { path: 'src/gone.ts', sha256: 'a'.repeat(64) }] },
      'a malformed digest': { ...inventory, inputs: inventory.inputs.map((input) => ({ ...input, sha256: input.sha256.toUpperCase() })) },
      'a package that is not a name': { ...inventory, packages: [1] },
    }
    for (const [label, value] of Object.entries(rejected)) {
      write(value)
      await assert.rejects(readShippedPackages(file, base), /npm run desktop:build|must list/, label)
    }
  } finally {
    rmSync(base, { recursive: true, force: true })
  }
})

test('a release describes the app its system ships under the published name', () => {
  assert.deepEqual(describedApp([]), { app: 'tauri', filename: 'sesame' })
  assert.deepEqual(describedApp(['--native']), { app: 'native', filename: 'sesame-native' })
  for (const platform of releasedPlatforms) assert.deepEqual(describedApp(['--release', platform]), { app: chosenApp(platform), filename: 'sesame' })
  for (const argv of [['--release'], ['--release', 'macos'], ['--release', 'linux', '--native'], ['--native', 'linux'], ['linux']]) {
    assert.throws(() => describedApp(argv), undefined, argv.join(' '))
  }
  for (const platform of releasedPlatforms) {
    const { bom } = generate(shippedFixture, ['--release', platform])
    assert.equal(assertSbomOfApp(bom, chosenApp(platform), version), bom)
  }
})
