import { readFileSync, readdirSync } from 'node:fs'
import { basename, dirname, join, relative, sep } from 'node:path'

const skippedFolders = new Set(['target', 'tests', 'gen', 'vendor', 'fuzz', 'node_modules'])
const testFile = /_tests?\.rs$|^tests\.rs$/

const blank = (text) => text.replace(/[^\n]/g, ' ')
const identifierChar = /[A-Za-z0-9_]/
const notAfterIdentifier = '(?<![A-Za-z0-9_])'

const literalAt = (text, at) => {
  const before = at > 0 ? text[at - 1] : ''
  if (identifierChar.test(before)) return 0
  const raw = /^[bc]?r(#*)"/.exec(text.slice(at, at + 260))
  if (raw) {
    const close = `"${raw[1]}`
    const end = text.indexOf(close, at + raw[0].length)
    return end < 0 ? text.length - at : end + close.length - at
  }
  const quoted = /^[bc]?"/.exec(text.slice(at, at + 2))
  if (quoted) {
    let index = at + quoted[0].length
    while (index < text.length && text[index] !== '"') index += text[index] === '\\' ? 2 : 1
    return Math.min(index + 1, text.length) - at
  }
  const character = /^b?'(?:\\(?:u\{[0-9A-Fa-f]{1,6}\}|x[0-9A-Fa-f]{2}|[^\n])|[^\\'\n])'/u.exec(text.slice(at, at + 14))
  return character ? character[0].length : 0
}

export const lexRust = (text) => {
  let out = ''
  let at = 0
  while (at < text.length) {
    if (text.startsWith('//', at)) {
      const end = text.indexOf('\n', at)
      const stop = end < 0 ? text.length : end
      out += blank(text.slice(at, stop))
      at = stop
      continue
    }
    if (text.startsWith('/*', at)) {
      let depth = 1
      let index = at + 2
      while (index < text.length && depth > 0) {
        if (text.startsWith('/*', index)) {
          depth += 1
          index += 2
        } else if (text.startsWith('*/', index)) {
          depth -= 1
          index += 2
        } else {
          index += 1
        }
      }
      out += blank(text.slice(at, index))
      at = index
      continue
    }
    const literal = literalAt(text, at)
    if (literal > 0) {
      out += blank(text.slice(at, at + literal))
      at += literal
      continue
    }
    out += text[at]
    at += 1
  }
  return out
}

const opening = { '(': ')', '[': ']', '{': '}' }
const closing = new Set([')', ']', '}'])

const closeOf = (code, open) => {
  const stack = []
  for (let index = open; index < code.length; index += 1) {
    const char = code[index]
    if (opening[char]) stack.push(opening[char])
    else if (closing.has(char)) {
      if (stack.pop() !== char) return -1
      if (stack.length === 0) return index + 1
    }
  }
  return -1
}

const braceBodied = /^(?:pub(?:\s*\([^)]*\))?\s+)?(?:(?:const|async|unsafe|default|extern)\s+)*(?:fn|mod|impl|struct|enum|trait|union)\b|^(?:[A-Za-z_]\w*\s*::\s*)*[A-Za-z_]\w*\s*!/

const attributeEnd = (code, at, where) => {
  let index = at
  for (;;) {
    while (/\s/.test(code[index] ?? '')) index += 1
    if (!code.startsWith('#[', index)) return index
    const end = closeOf(code, index + 1)
    if (end < 0) throw new Error(`an attribute in ${where} never closes`)
    index = end
  }
}

const keywordStatement = /^(?:pub(?:\s*\([^)]*\))?\s+)?(?:const|static|use|type|let|extern\s+crate)\b/
const blockStatement = /^(?:'[A-Za-z_]\w*\s*:\s*)?(?:if|match|for|while|loop|unsafe|async|extern)\b|^\{/

const blockEnd = (code, start, where) => {
  let index = start
  for (;;) {
    while (index < code.length && code[index] !== '{') {
      if (code[index] === ';' || closing.has(code[index])) throw new Error(`a #[cfg(test)] block in ${where} has no body the scan can find`)
      if (code[index] === '(' || code[index] === '[') {
        const end = closeOf(code, index)
        if (end < 0) break
        index = end
      } else index += 1
    }
    const end = index < code.length ? closeOf(code, index) : -1
    if (end < 0) throw new Error(`a #[cfg(test)] item in ${where} never closes`)
    const next = /^\s*else\b/.exec(code.slice(end, end + 40))
    if (!next) return end
    index = end + next[0].length
  }
}

const testItemEnd = (code, start, where) => {
  const header = code.slice(start, start + 200)
  const bodied = braceBodied.test(header)
  const keyword = keywordStatement.test(header)
  if (!bodied && !keyword && blockStatement.test(header)) return blockEnd(code, start, where)
  for (let index = start; index < code.length; index += 1) {
    const char = code[index]
    if (char === ';') return index + 1
    if (closing.has(char) || (char === ',' && !bodied && !keyword) || (char === '{' && !bodied && !keyword)) {
      throw new Error(`a #[cfg(test)] in ${where} is on a field, an argument, a match arm or an expression the scan cannot remove safely`)
    }
    if (opening[char]) {
      const end = closeOf(code, index)
      if (end < 0) break
      if (char === '{' && bodied) return end
      index = end - 1
    }
  }
  throw new Error(`a #[cfg(test)] item in ${where} never closes`)
}

const testAttribute = /#\s*\[\s*cfg\s*\(\s*test\s*\)\s*\]/

const attributesBefore = (code, at) => {
  let first = at
  for (;;) {
    let index = first - 1
    while (index >= 0 && /\s/.test(code[index])) index -= 1
    if (code[index] !== ']') return first
    let depth = 0
    for (; index >= 0; index -= 1) {
      if (code[index] === ']') depth += 1
      if (code[index] === '[' && --depth === 0) break
    }
    let hash = index - 1
    while (hash >= 0 && /\s/.test(code[hash])) hash -= 1
    if (index < 0 || code[hash] !== '#') return first
    first = hash
  }
}

export const withoutTestItems = (lexed, where = 'source') => {
  let code = lexed
  for (let found = testAttribute.exec(code); found; found = testAttribute.exec(code)) {
    const first = attributesBefore(code, found.index)
    const start = attributeEnd(code, found.index + found[0].length, where)
    const end = testItemEnd(code, start, where)
    code = code.slice(0, first) + blank(code.slice(first, end)) + code.slice(end)
  }
  return code
}

const escape = (text) => text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
const callPattern = (needle) => new RegExp((identifierChar.test(needle[0]) ? notAfterIdentifier : '') + escape(needle)
  .replace(/\\\./g, '\\s*\\.\\s*')
  .replace(/::/g, '\\s*::\\s*')
  .replace(/\\\(/g, '\\s*\\(')
  .replace(/^\\s\*/, ''), 'g')

const blocks = (code, pattern) => [...code.matchAll(pattern)].flatMap((match) => {
  const header = match.index + match[0].length
  let index = header
  while (index < code.length && code[index] !== '{' && code[index] !== ';') {
    if (code[index] === '(' || code[index] === '[') {
      const end = closeOf(code, index)
      if (end < 0) return []
      index = end
    } else index += 1
  }
  if (code[index] !== '{') return []
  const end = closeOf(code, index)
  return end < 0 ? [] : [{ name: match[1] ?? match.groups?.name, start: match.index, end, header: code.slice(header, index) }]
})

const implType = (header) => {
  let text = header.trim()
  if (text.startsWith('<')) {
    let depth = 0
    let index = 0
    for (; index < text.length; index += 1) {
      if (text[index] === '<') depth += 1
      if (text[index] === '>' && --depth === 0) break
    }
    text = text.slice(index + 1)
  }
  const target = text.split(/\sfor\s/).at(-1)
  return target.replace(/<[\s\S]*$/, '').trim().split('::').at(-1).replace(/^[&\s]+/, '') || 'impl'
}

const outline = (code) => {
  const owners = [
    ...blocks(code, /^[ \t]*(?:#\[[^\]\n]*\]\s*)*(?:(?:unsafe|default)\s+)*impl\b/gm).map((block) => ({ ...block, name: implType(block.header) })),
    ...blocks(code, /^[ \t]*(?:#\[[^\]\n]*\]\s*)*(?:pub(?:\s*\([^)]*\))?\s+)?(?:unsafe\s+)?trait\s+([A-Za-z_]\w*)/gm),
    ...blocks(code, /^[ \t]*(?:#\[[^\]\n]*\]\s*)*(?:pub(?:\s*\([^)]*\))?\s+)?mod\s+([A-Za-z_]\w*)/gm),
  ]
  const functions = blocks(code, /\bfn\s+([A-Za-z_]\w*)/g).map((fn) => {
    const owner = owners.filter((block) => block.start < fn.start && fn.end <= block.end).sort((a, b) => b.start - a.start)[0]
    return { ...fn, owner: owner?.name ?? 'crate' }
  })
  const counts = new Map()
  for (const fn of functions) counts.set(fn.name, (counts.get(fn.name) ?? 0) + 1)
  return {
    owners,
    functions: functions.map((fn) => ({ ...fn, label: counts.get(fn.name) > 1 ? `${fn.owner}::${fn.name}` : fn.name })),
  }
}

export const rustScan = (crateRoot) => {
  const allSources = (dir) => readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const path = join(dir, entry.name)
    if (entry.isDirectory()) return skippedFolders.has(entry.name) ? [] : allSources(path)
    return entry.name.endsWith('.rs') ? [path] : []
  })
  const everySource = allSources(crateRoot)
  const sources = () => everySource.filter((path) => !testFile.test(basename(path)))
  const testFilesWithoutDeclaration = () => {
    const declared = new Map()
    for (const path of everySource) {
      const raw = readFileSync(path, 'utf8')
      const lexed = lexRust(raw)
      const folder = dirname(path)
      const own = ['mod.rs', 'lib.rs', 'main.rs'].includes(basename(path)) ? folder : join(folder, basename(path, '.rs'))
      for (const match of lexed.matchAll(/((?:#\s*\[[^\]]*\]\s*)+)(?:pub(?:\s*\([^)]*\))?\s+)?mod\s+([A-Za-z_]\w*)\s*;/g)) {
        if (!/cfg\s*\(\s*test\s*\)/.test(match[1])) continue
        const attribute = /#\s*\[\s*path\s*=\s*"([^"]+)"/.exec(raw.slice(match.index, match.index + match[1].length))
        declared.set(attribute ? join(folder, attribute[1]) : join(own, `${match[2]}.rs`), 'module')
      }
      for (const match of lexed.matchAll(/(?<![A-Za-z0-9_])include!\s*\(/g)) {
        const literal = /^\s*"([^"]+)"/.exec(raw.slice(match.index + match[0].length))
        if (literal) declared.set(join(folder, literal[1]), declared.get(join(folder, literal[1])) ?? path)
      }
    }
    const accepted = (path, seen = new Set()) => {
      const by = declared.get(path)
      if (by === 'module') return true
      if (!by || seen.has(path) || !testFile.test(basename(by))) return false
      return accepted(by, new Set([...seen, path]))
    }
    return everySource.filter((path) => testFile.test(basename(path)) && !accepted(path)).map((path) => relative(crateRoot, path).split(sep).join('/')).sort()
  }
  const files = sources().map((path) => {
    const name = relative(crateRoot, path).split(sep).join('/')
    const raw = readFileSync(path, 'utf8')
    const code = withoutTestItems(lexRust(raw), name)
    return { name, raw, code, ...outline(code) }
  })
  const enclosing = (file, at) => file.functions
    .filter((fn) => fn.start <= at && at < fn.end)
    .sort((a, b) => b.start - a.start)[0]?.label ?? 'none'
  const isDefinition = (code, at) => /\bfn\s+$/.test(code.slice(Math.max(0, at - 8), at))
  const ownerAt = (file, at) => file.owners
    .filter((block) => block.start < at && at < block.end)
    .sort((a, b) => b.start - a.start)[0]?.name
  const matchesOf = (file, needle) => {
    const direct = [...file.code.matchAll(callPattern(needle))]
    const typed = /^([A-Za-z_]\w*)::([A-Za-z_]\w*\()$/.exec(needle)
    if (!typed) return direct
    const viaSelf = [...file.code.matchAll(callPattern(`Self::${typed[2]}`))].filter((match) => ownerAt(file, match.index) === typed[1])
    return [...direct, ...viaSelf]
  }

  const functionsCalling = (needles) => {
    const found = new Set()
    for (const file of files) {
      for (const needle of needles) {
        for (const match of matchesOf(file, needle)) {
          if (isDefinition(file.code, match.index)) continue
          found.add(`${file.name}::${enclosing(file, match.index)}`)
        }
      }
    }
    return found
  }

  const receiversOf = (methods) => {
    const found = new Map()
    const pattern = new RegExp(`(\\.|::)\\s*(?:${methods.map(escape).join('|')})\\s*\\(`, 'g')
    for (const { name, code } of files) {
      for (const match of code.matchAll(pattern)) {
        const before = code.slice(Math.max(0, match.index - 80), match.index)
        const chain = match[1] === '.'
          ? before.match(/(?:[A-Za-z_]\w*(?:\(\s*\))?\s*\.\s*)*[A-Za-z_]\w*(?:\(\s*\))?\s*$/)
          : before.match(/(?:[A-Za-z_]\w*\s*::\s*)*[A-Za-z_]\w*\s*$/)
        const receiver = `${name}:${chain ? chain[0].replace(/\s+/g, '') + (match[1] === '::' ? '::' : '') : '<unknown>'}`
        found.set(receiver, (found.get(receiver) ?? 0) + 1)
      }
    }
    return found
  }

  const insideUse = /(?:^|[;}])\s*(?:#\[[^\]]*\]\s*)*(?:pub(?:\s*\([^)]*\))?\s+)?use\b[^;]*$/
  const referencesWithoutCall = (names) => {
    const found = new Set()
    const pattern = new RegExp(`${notAfterIdentifier}(?:${names.map(escape).join('|')})(?![A-Za-z0-9_])(?!\\s*(?:\\(|::\\s*<))`, 'g')
    for (const file of files) {
      for (const match of file.code.matchAll(pattern)) {
        if (isDefinition(file.code, match.index)) continue
        if (insideUse.test(file.code.slice(Math.max(0, match.index - 2000), match.index))) continue
        found.add(`${file.name}::${enclosing(file, match.index)}`)
      }
    }
    return found
  }

  const renamedImports = (names) => {
    const found = new Set()
    const pattern = new RegExp(`${notAfterIdentifier}(?:${names.map(escape).join('|')})\\s+as\\s+[A-Za-z_]\\w*`, 'g')
    for (const file of files) {
      for (const match of file.code.matchAll(pattern)) {
        if (insideUse.test(file.code.slice(Math.max(0, match.index - 2000), match.index))) found.add(`${file.name}:${match[0].replace(/\s+/g, ' ')}`)
      }
    }
    return found
  }

  const importsAs = (names) => {
    const found = new Set()
    const pattern = new RegExp(`(?<![A-Za-z0-9_])[A-Za-z_]\\w*\\s+as\\s+(?:${names.map(escape).join('|')})(?![A-Za-z0-9_])`, 'g')
    for (const file of files) {
      for (const match of file.code.matchAll(pattern)) {
        if (insideUse.test(file.code.slice(Math.max(0, match.index - 2000), match.index))) found.add(`${file.name}:${match[0].replace(/\s+/g, ' ')}`)
      }
    }
    return found
  }

  const repositoryNames = () => {
    const names = new Set(['Self', 'self', 'crate', 'super'])
    for (const file of files) {
      for (const segment of file.name.replace(/\.rs$/, '').split('/')) names.add(segment.replace(/-/g, '_'))
      for (const match of file.code.matchAll(/(?<![A-Za-z0-9_])(?:struct|enum|trait|type|union|mod)\s+(?:r#)?([A-Za-z_]\w*)/g)) names.add(match[1])
      for (const owner of file.owners) names.add(owner.name)
      for (const match of file.code.matchAll(/(?<![A-Za-z0-9_])as\s+([A-Za-z_]\w*)/g)) names.add(match[1])
    }
    return names
  }

  const outsideRepository = (code, at, names) => {
    const qualifier = /((?:[A-Za-z_]\w*\s*(?:<[^()]*?>\s*)?::\s*)+)$/.exec(code.slice(Math.max(0, at - 300), at))
    if (!qualifier) return false
    const segments = [...qualifier[1].matchAll(/[A-Za-z_]\w*/g)].map((match) => match[0])
    return !segments.some((segment) => names.has(segment))
  }

  const callGraph = () => {
    const graph = new Map()
    const byName = new Map()
    const names = repositoryNames()
    for (const file of files) {
      for (const fn of file.functions) {
        const key = `${file.name}::${fn.label}`
        byName.set(fn.name, [...(byName.get(fn.name) ?? []), key])
        const inner = file.functions.filter((other) => other !== fn && other.start > fn.start && other.end <= fn.end)
        const callees = new Set()
        const body = file.code.slice(fn.start, fn.end)
        for (const match of body.matchAll(/(?<![A-Za-z0-9_])([A-Za-z_]\w*)\s*(?:::\s*<[^()]*?>\s*)?\(/g)) {
          const at = fn.start + match.index
          if (/\.\s*$/.test(file.code.slice(Math.max(0, at - 20), at))) continue
          if (inner.some((other) => other.start <= at && at < other.end)) continue
          if (isDefinition(file.code, at)) continue
          if (outsideRepository(file.code, at, names)) continue
          callees.add(match[1])
        }
        graph.set(key, callees)
      }
    }
    return { graph, byName }
  }

  const reaching = (seeds) => {
    const { graph, byName } = callGraph()
    const reached = new Set(seeds)
    for (let grew = true; grew;) {
      grew = false
      for (const [key, callees] of graph) {
        if (reached.has(key)) continue
        const reaches = [...callees].some((name) => {
          const targets = byName.get(name) ?? []
          return targets.length > 0 && targets.every((target) => reached.has(target))
        })
        if (reaches) {
          reached.add(key)
          grew = true
        }
      }
    }
    return { reached, byName }
  }

  const freeCalls = (code, from, to) => [...code.slice(from, to).matchAll(/(?<![A-Za-z0-9_])([A-Za-z_]\w*)\s*(?:::\s*<[^()]*?>\s*)?\(/g)]
    .map((match) => ({ name: match[1], at: from + match.index, end: from + match.index + match[0].length }))
    .filter(({ at }) => !/\.\s*$/.test(code.slice(Math.max(0, at - 20), at)) && !isDefinition(code, at))

  const matchingOpen = (code, close, floor) => {
    for (let index = close - 1, unclosed = 0; index > floor; index -= 1) {
      if (code[index] === '}') unclosed += 1
      if (code[index] === '{' && unclosed-- === 0) return index
    }
    return -1
  }
  const headerStart = (code, open, floor) => {
    for (let index = open - 1; index > floor; index -= 1) {
      if (code[index] === ';' || code[index] === '{' || code[index] === '}') return index + 1
    }
    return floor + 1
  }
  const depthAt = (code, body, at) => {
    let depth = 0
    for (let index = body + 1; index < at; index += 1) {
      if (code[index] === '{') depth += 1
      if (code[index] === '}') depth -= 1
    }
    return depth
  }
  const statementOutline = (code, body, end, at) => {
    let open = -1
    for (let index = at - 1, unclosed = 0; index > body; index -= 1) {
      if (code[index] === '}') unclosed += 1
      if (code[index] === '{') {
        if (unclosed === 0 && depthAt(code, body, index) === 0) {
          open = index
          break
        }
        if (unclosed > 0) unclosed -= 1
      }
    }
    let start = headerStart(code, open, body)
    while (/^\s*else\b/.test(code.slice(start, open))) {
      const previous = matchingOpen(code, start - 1, body)
      if (previous < 0) break
      open = previous
      start = headerStart(code, open, body)
    }
    let finish = closeOf(code, open)
    for (let next = /^\s*else\b[^{;]*\{/.exec(code.slice(finish)); finish > 0 && next; next = /^\s*else\b[^{;]*\{/.exec(code.slice(finish))) {
      finish = closeOf(code, finish + next[0].length - 1)
    }
    const span = code.slice(start, Math.min(finish + 1, end))
    const parts = []
    for (let index = 0; index < span.length; index += 1) {
      if (span[index] === '{' && !/=>\s*$/.test(span.slice(0, index))) parts.push(span.slice(headerStart(span, index, -1), index).replace(/\s+/g, ' ').trim())
      if (span.startsWith('=>', index)) {
        let from = index - 1
        while (from >= 0 && !',{}'.includes(span[from])) from -= 1
        parts.push(`${span.slice(from + 1, index).replace(/\s+/g, ' ').trim()} =>`)
      }
    }
    return parts.join(' | ')
  }
  const resultUse = (code, body, at, open) => {
    let end = closeOf(code, open)
    for (let chained = /^\s*\.\s*(?:map_err\s*\(|await\b)/.exec(code.slice(end)); end > 0 && chained; chained = /^\s*\.\s*(?:map_err\s*\(|await\b)/.exec(code.slice(end))) {
      end = chained[0].endsWith('(') ? closeOf(code, end + chained[0].length - 1) : end + chained[0].length
    }
    const after = end < 0 ? '' : code.slice(end, end + 40).replace(/\s+/g, '')
    if (after.startsWith('?') || after.startsWith('}')) return ''
    const statement = code.slice(headerStart(code, at, body), at)
    if (/^\s*return\b/.test(statement) && (after.startsWith(';') || after.startsWith('}'))) return ''
    const bound = /^\s*let\s+(.+?)\s*(?::[^=]*)?=\s*$/.exec(statement)
    if (bound && after.startsWith(';')) return `let ${bound[1].replace(/\s+/g, ' ')}`
    return /^\.[A-Za-z_]\w*/.exec(after)?.[0] ?? after.slice(0, 1)
  }

  const topStatement = (code, body, end, at) => {
    let start = body + 1
    let depth = 0
    for (let index = body + 1; index < at; index += 1) {
      if (code[index] === '{') depth += 1
      if (code[index] === '}') depth -= 1
      if (depth === 0 && (code[index] === ';' || code[index] === '}')) start = index + 1
    }
    let finish = end
    for (let index = at; index < end; index += 1) {
      if (code[index] === '{') depth += 1
      if (code[index] === '}') depth -= 1
      if (depth < 0 || (depth === 0 && code[index] === ';')) {
        finish = index
        break
      }
    }
    return { start, finish }
  }
  const boundName = (code, body, end, at, use, depth) => {
    const { start, finish } = topStatement(code, body, end, at)
    const head = /^\s*let\s+(?:mut\s+)?([A-Za-z_]\w*)\s*(?::[^=]*)?=\s*((?:move\s*)?\|)?/.exec(code.slice(start, at))
    if (!head || head[1] === '_') return null
    if (!head[2] && !use && depth === 0) return null
    if (!head[2] && depth === 0 && use !== `let ${head[1]}`) return null
    return { name: head[1], after: finish }
  }
  const usesOf = (code, body, name, from, to) => [...code.slice(from, to).matchAll(new RegExp(`(?<![A-Za-z0-9_.])${escape(name)}(?![A-Za-z0-9_])`, 'g'))]
    .map((match) => {
      const at = from + match.index
      const next = /^\s*(?:::\s*<[^()]*?>\s*)?\(/.exec(code.slice(at + name.length))
      if (next) return `${name}() ${resultUse(code, body, at, at + name.length + next[0].length - 1) || '?'}`
      const after = code.slice(at + name.length, at + name.length + 40).replace(/\s+/g, '')
      const statement = code.slice(headerStart(code, at, body), at).replace(/\s+/g, ' ').trim()
      return `${statement ? `${statement} ` : ''}${name} ${/^\.[A-Za-z_]\w*/.exec(after)?.[0] ?? after.slice(0, 1)}`
    })

  const moduleFiles = (file, name) => {
    const folder = dirname(file.name)
    const own = ['mod.rs', 'lib.rs', 'main.rs'].includes(basename(file.name)) ? folder : join(folder, basename(file.name, '.rs'))
    const wanted = new Set([join(own, `${name}.rs`), join(own, name, 'mod.rs')].map((path) => path.split(sep).join('/')))
    return files.filter((other) => wanted.has(other.name))
  }
  const itemEnd = (code, from) => {
    for (let index = from; index < code.length; index += 1) {
      if (code[index] === ';') return index + 1
      if (code[index] === '{') return closeOf(code, index)
      if (code[index] === '(' || code[index] === '[') {
        const end = closeOf(code, index)
        if (end < 0) return code.length
        index = end - 1
      }
      if (closing.has(code[index])) return index
    }
    return code.length
  }
  const conditionsOn = (reached) => {
    const found = []
    const names = new Set([...reached].map((key) => key.split('::').at(-1)))
    const usesName = (text) => [...text.matchAll(/[A-Za-z_]\w*/g)].some(([word]) => names.has(word))
    const touched = (file, from, to, text) => {
      for (const fn of file.functions) {
        const key = `${file.name}::${fn.label}`
        if (reached.has(key) && from < fn.end && to > fn.start) found.push(`${key} condition ${text}`)
      }
    }
    for (const file of files) {
      for (const match of file.code.matchAll(/#\s*(!?)\s*\[\s*cfg(?:_attr)?(?![A-Za-z0-9_])|(?<![A-Za-z0-9_])(cfg|debug_assert(?:_eq|_ne)?)\s*!\s*[([{]/g)) {
        const open = match.index + match[0].length - 1
        const end = match[2] ? closeOf(file.code, open) : closeOf(file.code, file.code.indexOf('[', match.index))
        const text = match[2] === 'cfg' || !match[2] ? file.raw.slice(match.index, end).replace(/\s+/g, ' ') : `${match[2]}!`
        if (match[2]) {
          touched(file, match.index, end, text)
          continue
        }
        if (match[1]) {
          touched(file, 0, file.code.length, text)
          continue
        }
        const after = attributeEnd(file.code, end, file.name)
        const declared = /^(?:pub(?:\s*\([^)]*\))?\s+)?mod\s+([A-Za-z_]\w*)\s*;/.exec(file.code.slice(after, after + 200))
        if (declared) {
          for (const other of moduleFiles(file, declared[1])) touched(other, 0, other.code.length, text)
          continue
        }
        const imported = /^(?:pub(?:\s*\([^)]*\))?\s+)?use\b[^;]*;/.exec(file.code.slice(after, after + 2000))
        if (imported) {
          if (usesName(imported[0])) found.push(`${file.name} condition ${text} on ${imported[0].replace(/\s+/g, ' ')}`)
          continue
        }
        touched(file, after, itemEnd(file.code, after), text)
      }
    }
    return found
  }
  const enclosingMacros = (code, body, at) => {
    const names = []
    for (let index = at - 1, unclosed = 0; index > body; index -= 1) {
      if (closing.has(code[index])) unclosed += 1
      else if (opening[code[index]]) {
        if (unclosed > 0) unclosed -= 1
        else {
          const name = /([A-Za-z_]\w*)\s*!\s*$/.exec(code.slice(Math.max(0, index - 60), index))
          if (name) names.push(`${name[1]}!`)
        }
      }
    }
    return names
  }
  const definitionsOf = (needles) => {
    const names = new Set(needles.map((needle) => /([A-Za-z_]\w*)\s*\($/.exec(needle)?.[1]).filter(Boolean))
    return files.flatMap((file) => file.functions.filter((fn) => names.has(fn.name)).map((fn) => `${fn.name} defined ${file.name}::${fn.label}`))
  }

  const checkInternals = (needles) => {
    const { graph, byName } = callGraph()
    const names = new Set(needles.map((needle) => /([A-Za-z_]\w*)\s*\($/.exec(needle)?.[1]).filter(Boolean))
    const inside = new Set([...names].flatMap((name) => byName.get(name) ?? []))
    const bodies = new Map(files.flatMap((file) => file.functions.map((fn) => [`${file.name}::${fn.label}`, file.code.slice(fn.start, fn.end)])))
    for (const key of inside) {
      const methods = [...(bodies.get(key) ?? '').matchAll(/\.\s*([A-Za-z_]\w*)\s*(?:::\s*<[^()]*?>\s*)?\(/g)].map((match) => match[1])
      for (const callee of graph.get(key) ?? []) {
        for (const target of byName.get(callee) ?? []) inside.add(target)
      }
      const file = key.slice(0, key.indexOf('::'))
      for (const method of methods) {
        for (const target of byName.get(method) ?? []) {
          if (target.startsWith(`${file}::`)) inside.add(target)
        }
      }
    }
    return inside
  }

  const fieldReads = (roots, fields, depth = Infinity) => {
    const { graph, byName } = callGraph()
    const own = new Map()
    const pattern = new RegExp(`(?:\\.\\s*|[{,]\\s*(?:ref\\s+)?(?:mut\\s+)?)(${fields.map(escape).join('|')})(?![A-Za-z0-9_])(?!\\s*(?:::|\\())`, 'g')
    for (const file of files) {
      for (const fn of file.functions) {
        const inner = file.functions.filter((other) => other !== fn && other.start > fn.start && other.end <= fn.end)
        const found = new Set()
        for (const match of file.code.slice(fn.start, fn.end).matchAll(pattern)) {
          const at = fn.start + match.index
          if (!inner.some((other) => other.start <= at && at < other.end)) found.add(match[1])
        }
        own.set(`${file.name}::${fn.label}`, found)
      }
    }
    const result = new Map()
    for (const [root, keys] of roots) {
      const seen = new Set(keys)
      let frontier = [...keys]
      for (let level = 0; level < depth && frontier.length > 0; level += 1) {
        const next = []
        for (const key of frontier) {
          for (const callee of graph.get(key) ?? []) {
            for (const target of byName.get(callee) ?? []) {
              if (!seen.has(target)) {
                seen.add(target)
                next.push(target)
              }
            }
          }
        }
        frontier = next
      }
      result.set(root, [...new Set([...seen].flatMap((key) => [...(own.get(key) ?? [])]))].sort())
    }
    return result
  }

  const hiddenCode = () => {
    const walk = (dir, underSource) => readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
      const path = join(dir, entry.name)
      if (entry.isDirectory()) return !underSource && ['target', 'node_modules', 'vendor'].includes(entry.name) ? [] : walk(path, underSource || entry.name === 'src')
      return entry.name.endsWith('.rs') ? [path] : []
    })
    const hidden = walk(crateRoot, false)
      .map((path) => relative(crateRoot, path).split(sep).join('/'))
      .filter((name) => {
        const parts = name.split('/')
        const src = parts.indexOf('src')
        return src >= 0 && parts.slice(src + 1, -1).some((part) => skippedFolders.has(part))
      })
      .map((name) => `${name} is skipped by the scan`)
    const pulled = files.flatMap((file) => [...file.code.matchAll(/#\s*\[\s*path\s*=|(?<![A-Za-z0-9_])include\s*!/g)]
      .map((match) => `${file.name} ${file.raw.slice(match.index, file.raw.indexOf('\n', match.index)).trim()}`))
    return [...hidden, ...pulled].sort()
  }

  const guardProfile = (needles) => {
    const { reached, byName } = reaching([...functionsCalling(needles)])
    const guardNames = new Set([...byName].filter(([, keys]) => keys.every((key) => reached.has(key))).map(([name]) => name))
    const touchNames = new Set([...byName].filter(([, keys]) => keys.some((key) => reached.has(key))).map(([name]) => name))
    const names = repositoryNames()
    const found = []
    for (const file of files) {
      for (const fn of file.functions) {
        const key = `${file.name}::${fn.label}`
        if (!reached.has(key)) continue
        const body = file.code.indexOf('{', fn.start + fn.header.length)
        const inner = file.functions.filter((other) => other !== fn && other.start > fn.start && other.end <= fn.end)
        const own = (at) => at > body && at < fn.end && !inner.some((other) => other.start <= at && at < other.end)
        const guards = new Map()
        for (const needle of needles) {
          for (const match of matchesOf(file, needle)) {
            if (own(match.index) && !isDefinition(file.code, match.index)) guards.set(match.index, { name: match[0].replace(/\s+/g, ''), open: match.index + match[0].length - 1 })
          }
        }
        let last = -1
        for (const call of freeCalls(file.code, body, fn.end)) {
          if (!own(call.at) || outsideRepository(file.code, call.at, names)) continue
          if (touchNames.has(call.name)) last = Math.max(last, call.at)
          if (guardNames.has(call.name) && !guards.has(call.at)) guards.set(call.at, { name: `${call.name}(`, open: call.end - 1 })
        }
        if (guards.size === 0) continue
        for (const at of guards.keys()) last = Math.max(last, at)
        for (const [at, { name, open }] of guards) {
          const depth = depthAt(file.code, body, at)
          const macros = enclosingMacros(file.code, body, at)
          if (macros.length > 0) found.push(`${key} ${name} within ${macros.join(' ')}`)
          found.push(depth > 0 ? `${key} ${name} inside ${statementOutline(file.code, body, fn.end, at)}` : `${key} ${name} top`)
          const use = resultUse(file.code, body, at, open)
          if (use) found.push(`${key} ${name} result ${use}`)
          const bound = boundName(file.code, body, fn.end, at, use, depth)
          if (!bound) continue
          for (const later of usesOf(file.code, body, bound.name, bound.after, fn.end)) found.push(`${key} ${name} bound ${later}`)
        }
        for (const match of file.code.slice(body, fn.end).matchAll(/(?<![A-Za-z0-9_])(?:return|break|continue)(?![A-Za-z0-9_])[^;}]*/g)) {
          const at = body + match.index
          const end = at + match[0].length
          if (at >= last || !own(at)) continue
          const failing = /^return\s+Err\s*\(/.exec(match[0])
          if (failing) {
            const close = closeOf(file.code, at + failing[0].length - 1)
            if (close > 0 && /^\s*[;},]/.test(file.code.slice(close, close + 20))) continue
          }
          if ([...guards.keys()].some((guard) => guard > at && guard < end)) continue
          found.push(`${key} ${match[0].replace(/\s+/g, ' ').trim()}`)
        }
      }
    }
    return [...found, ...conditionsOn(new Set([...reached, ...checkInternals(needles)])), ...definitionsOf(needles)].sort()
  }

  return { files: files.map((file) => file.name), checkInternals, fieldReads, hiddenCode, importsAs, functionsCalling, receiversOf, referencesWithoutCall, renamedImports, guardProfile, reaching, testFilesWithoutDeclaration }
}
