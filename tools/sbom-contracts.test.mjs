import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { mkdtempSync, readFileSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import test from 'node:test'

import {
  cargoDependencyRoles,
  compiledCrates,
  dependencyRoleProperty,
  markDependencyRoles,
  markNeverCompiled,
  neverCompiledProperty,
  pulledInByProperty,
} from './create-sbom.mjs'
import { assertSbomOfApp } from './release-app.mjs'

const root = dirname(dirname(fileURLToPath(import.meta.url)))
const version = JSON.parse(readFileSync(join(root, 'package.json'), 'utf8')).version

function generate() {
  const output = mkdtempSync(join(tmpdir(), 'sesame-sbom-'))
  try {
    execFileSync(process.execPath, [join(root, 'tools', 'create-sbom.mjs')], {
      cwd: root,
      env: { ...process.env, SESAME_SBOM_OUTPUT_DIR: output },
    })
    return JSON.parse(readFileSync(join(output, `sesame-${version}.cdx.json`), 'utf8'))
  } finally {
    rmSync(output, { recursive: true, force: true })
  }
}

test('the bill of materials describes the app and records a hash for every crate from a registry', () => {
  const bom = generate()
  assert.equal(assertSbomOfApp(bom, version), bom)
  assert.ok(bom.components.length > 300, 'the bill of materials is missing most of the graph')
  const registry = bom.components.filter((component) => component.purl.startsWith('pkg:cargo/'))
  const withoutHash = registry.filter((component) => !component.hashes?.length)
  const pinnedSources = withoutHash.filter((component) =>
    component.properties?.some((property) =>
      (property.name === 'sesame:source' && property.value === 'path') ||
      (property.name === 'sesame:git-source' && /#[0-9a-f]{40}$/.test(property.value))),
  )
  assert.deepEqual(
    withoutHash.map((component) => component.name).sort(),
    pinnedSources.map((component) => component.name).sort(),
    'a registry package has no checksum and is not declared as a path or pinned git source',
  )
  assert.deepEqual(bom.components.filter((component) => !component.purl.startsWith('pkg:cargo/')), [])
})

test('a crate the lock file lists and no build compiles is marked and the built crates are not', () => {
  const bom = generate()
  const crate = (name) => bom.components.filter((component) => component.purl?.startsWith(`pkg:cargo/${name}@`))
  const marked = (component) =>
    (component.properties ?? []).some(
      (property) => property.name === neverCompiledProperty.name && property.value === neverCompiledProperty.value,
    )
  for (const name of ['sesame-lattice', 'sesame-core', 'sesame-app', 'sesame-sync', 'sesame-platform', 'latticeui', 'zbus']) {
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
  const bom = generate()
  const cargo = bom.components.filter((component) => component.purl.startsWith('pkg:cargo/'))
  const role = (component) =>
    component.properties.filter((property) => property.name === dependencyRoleProperty).map((property) => property.value)
  for (const component of cargo) {
    assert.equal(role(component).length, 1, `${component.name} has no single dependency role`)
  }
  const roleOf = (name) => cargo.filter((component) => component.name === name).map((component) => role(component)[0])
  for (const name of ['sesame-lattice', 'sesame-core', 'sesame-app', 'latticeui', 'zbus', 'serde']) {
    assert.ok(roleOf(name).includes('direct'), `${name} is named by a workspace crate`)
  }
  const zvariant = cargo.find((component) => component.name === 'zvariant')
  assert.deepEqual(role(zvariant), ['transitive'])
  assert.match(zvariant.properties.find((property) => property.name === pulledInByProperty).value, /\bzbus\b/)
})
