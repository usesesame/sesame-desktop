import assert from 'node:assert/strict'
import { readFileSync, readdirSync, statSync } from 'node:fs'
import { dirname, join, relative } from 'node:path'
import { fileURLToPath } from 'node:url'
import test from 'node:test'
import ts from 'typescript'

const root = dirname(dirname(fileURLToPath(import.meta.url)))
const controllers = join(root, 'src', 'lib', 'controllers')

function linesUsingThis(source, name = 'fixture.ts') {
  const file = ts.createSourceFile(name, source, ts.ScriptTarget.Latest, true, ts.ScriptKind.TS)
  const lines = []
  const visit = (node) => {
    if (node.kind === ts.SyntaxKind.ThisKeyword) {
      lines.push(file.getLineAndCharacterOfPosition(node.getStart(file)).line + 1)
    }
    ts.forEachChild(node, visit)
  }
  visit(file)
  return lines
}

function controllerFiles(directory) {
  return readdirSync(directory).flatMap((entry) => {
    const path = join(directory, entry)
    if (statSync(path).isDirectory()) return controllerFiles(path)
    return entry.endsWith('.ts') && !entry.endsWith('.test.ts') ? [path] : []
  })
}

const MISSED_SHAPES = {
  'inside a template interpolation': 'const api = {\n  label() {\n    return `${this.name}`\n  },\n}\n',
  'after two slashes inside a string': "const api = {\n  run() {\n    const site = 'https://example.test'; return this.push()\n  },\n}\n",
  'after a quote inside a regex literal': "const api = {\n  run(text: string) {\n    return /'/.test(text) && this.push()\n  },\n}\n",
  'inside a nested arrow': 'const api = {\n  run() {\n    return [1].map(() => this.push())\n  },\n}\n',
}

test('the this check catches every shape a regex scan has missed', () => {
  for (const [shape, source] of Object.entries(MISSED_SHAPES)) {
    assert.ok(linesUsingThis(source).length > 0, `the check misses this ${shape}`)
  }
  assert.deepEqual(linesUsingThis("const api = { note: 'this is fine', run() { return 1 } }\n"), [])
})

test('the controller scan reaches files in nested folders', () => {
  const files = controllerFiles(controllers).map((path) => relative(root, path))
  assert.ok(files.includes(join('src', 'lib', 'controllers', 'sync-controller.ts')))
  assert.ok(files.every((path) => !path.endsWith('.test.ts')))
})

test('no controller method depends on this, so a handler passed on its own still works', () => {
  const offenders = []
  for (const path of controllerFiles(controllers)) {
    const location = relative(root, path)
    for (const line of linesUsingThis(readFileSync(path, 'utf8'), path)) offenders.push(`${location}:${line}`)
  }
  assert.deepEqual(offenders, [], `these controller lines use this, which is undefined when a component passes the method on its own:\n  ${offenders.join('\n  ')}`)
})
