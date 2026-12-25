import assert from 'node:assert/strict'
import { readdirSync, readFileSync } from 'node:fs'
import { dirname, join, relative, resolve, sep } from 'node:path'
import test from 'node:test'
import { fileURLToPath } from 'node:url'

const root = dirname(dirname(fileURLToPath(import.meta.url)))
const read = (...parts) => readFileSync(join(root, ...parts), 'utf8')

function rustFiles(folder) {
  return readdirSync(folder, { withFileTypes: true }).flatMap((entry) => {
    const path = join(folder, entry.name)
    if (entry.isDirectory()) return entry.name === 'target' ? [] : rustFiles(path)
    return entry.name.endsWith('.rs') ? [path] : []
  })
}

function borrowedPaths(source) {
  return [...source.matchAll(/(?:include(?:_str|_bytes)?!\(\s*|#\[path\s*=\s*)"([^"]+)"/g)].map((match) => match[1])
}

test('the native app takes no source, style or font from outside its own folder', () => {
  const files = [...rustFiles(join(root, 'src-lattice', 'src')), ...rustFiles(join(root, 'src-lattice', 'ui', 'src'))]
  assert.ok(files.length > 50, 'the native sources moved')
  const native = join(root, 'src-lattice') + sep
  const borrowed = files.flatMap((file) => borrowedPaths(readFileSync(file, 'utf8'))
    .filter((path) => !resolve(dirname(file), path).startsWith(native))
    .map((path) => `${relative(root, file)} takes ${path}`))
  assert.deepEqual(borrowed, [])
})

test('a borrowed source file is recognised in every form Rust accepts', () => {
  assert.deepEqual(borrowedPaths('include!("../../src-tauri/src/a.rs");'), ['../../src-tauri/src/a.rs'])
  assert.deepEqual(borrowedPaths('include_str!(\n    "../../src-tauri/src/a.css")'), ['../../src-tauri/src/a.css'])
  assert.deepEqual(borrowedPaths('#[path = "../../src-tauri/src/b.rs"]\nmod b;'), ['../../src-tauri/src/b.rs'])
})

test('the crates both desktop apps share do not depend on Tauri or a window toolkit', () => {
  for (const name of ['sesame-core', 'sesame-app', 'sesame-sync', 'sesame-platform']) {
    const manifest = read('src-tauri', name, 'Cargo.toml')
    assert.doesNotMatch(manifest, /^(?:tauri|webkit2gtk|webview2-com|wry|tao|latticeui)[\w-]*\s*=/m, name)
    for (const file of rustFiles(join(root, 'src-tauri', name, 'src'))) {
      assert.doesNotMatch(readFileSync(file, 'utf8'), /\b(?:tauri|webkit2gtk|webview2_com|latticeui)::/, relative(root, file))
    }
  }
})

test('only the native trial asks for the separate trial connection names', () => {
  assert.match(read('src-lattice', 'Cargo.toml'), /^sesame-platform = \{ path = "\.\.\/src-tauri\/sesame-platform" \}$/m)
  const tauri = read('src-tauri', 'Cargo.toml')
  assert.match(tauri, /^sesame-platform = \{ path = "sesame-platform" \}$/m)
  assert.doesNotMatch(tauri, /sesame-platform\/trial/)
})

test('the native app starts without an assets folder', () => {
  const sources = rustFiles(join(root, 'src-lattice')).map((file) => readFileSync(file, 'utf8')).join('\n')
  assert.doesNotMatch(sources, /resolve_assets_dir|"--assets"|tauri\.conf\.json/)
  assert.doesNotMatch(read('tools', 'package-native-desktop.mjs'), /'design\/|'src\/app\.css'/)
})

function typefaces(css) {
  return {
    faces: css.match(/@font-face\s*\{[^}]*\}/g).map((face) => face.replace(/\s+/g, ' ')),
    leads: ['ui', 'display', 'code'].map((use) => css.match(new RegExp(`--font-${use}:\\s*("[^"]+")`))[1]),
  }
}

test('both desktop apps use the same typefaces', () => {
  const native = typefaces(read('src-lattice', 'ui', 'design', 'tokens.css'))
  assert.equal(native.faces.length, 3)
  assert.deepEqual(native, typefaces(read('design', 'tokens.css')))
  for (const font of readdirSync(join(root, 'design', 'fonts'))) {
    assert.deepEqual(readFileSync(join(root, 'src-lattice', 'ui', 'design', 'fonts', font)), readFileSync(join(root, 'design', 'fonts', font)), font)
  }
})

test('both desktop apps trust the same update key', () => {
  const pinned = read('src-lattice', 'src', 'updater_bridge.rs').match(/PINNED_MINISIGN_PUBKEY: &str = "([^"]+)"/)
  assert.ok(pinned, 'the native update key moved')
  assert.equal(pinned[1], JSON.parse(read('src-tauri', 'tauri.conf.json')).plugins.updater.pubkey)
})
