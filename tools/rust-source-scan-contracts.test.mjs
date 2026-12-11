import assert from 'node:assert/strict'
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import test from 'node:test'
import { lexRust, rustScan, withoutTestItems } from './rust-source-scan.mjs'

const crate = (files) => {
  const root = mkdtempSync(join(tmpdir(), 'sesame-scan-'))
  for (const [name, text] of Object.entries(files)) {
    mkdirSync(join(root, name, '..'), { recursive: true })
    writeFileSync(join(root, name), text)
  }
  return root
}

const scanned = (files, run) => {
  const root = crate(files)
  try {
    return run(rustScan(root))
  } finally {
    rmSync(root, { recursive: true, force: true })
  }
}

test('comments and literals never count as calls', () => {
  const source = [
    'fn quiet() {',
    '    // gate_check(',
    '    /* outer /* gate_check( */ still a comment gate_check( */',
    '    let text = "gate_check( {";',
    '    let raw = r#"gate_check( " { "#;',
    '    let bytes = b"gate_check(";',
    "    let brace = '{';",
    "    let quote = '\\'';",
    '}',
    "fn loud<'a>(value: &'a str) -> &'a str {",
    '    gate_check(value)',
    '}',
  ].join('\n')
  assert.deepEqual(scanned({ 'src/lib.rs': source }, (scan) => [...scan.functionsCalling(['gate_check('])]), ['src/lib.rs::loud'])
  assert.equal(lexRust(source).length, source.length)
})

test('a call split across lines and spaces is still found', () => {
  const source = 'fn split(presence: &Gate) {\n    presence\n        .  require (0);\n    other :: gate_check (1);\n}\nfn chained(gate: &Gate) {\n    gate\n        .since_check (2);\n}\n'
  const found = scanned({ 'src/lib.rs': source }, (scan) => [...scan.functionsCalling(['presence.require(', 'other::gate_check(', '.since_check('])].sort())
  assert.deepEqual(found, ['src/lib.rs::chained', 'src/lib.rs::split'])
})

test('test items are dropped and the code after them is still scanned', () => {
  const source = [
    '#[cfg(test)]',
    'mod first_tests {',
    "    fn inside() { let brace = '}'; let text = \"}\"; gate_check(); }",
    '}',
    '#[cfg(test)]',
    'pub fn helper_for_tests() { gate_check(); }',
    '#[cfg(test)]',
    'mod declared_elsewhere;',
    'fn after_the_tests() { gate_check(); }',
  ].join('\n')
  assert.deepEqual(scanned({ 'src/lib.rs': source }, (scan) => [...scan.functionsCalling(['gate_check('])]), ['src/lib.rs::after_the_tests'])
})

test('a test item that never closes stops the scan instead of hiding code', () => {
  assert.throws(() => withoutTestItems(lexRust('#[cfg(test)]\nmod broken {\n    fn a() {\n'), 'src/lib.rs'), /never closes/)
})

test('callers are named by their path, so files with the same name stay apart', () => {
  const found = scanned({
    'core/src/logins.rs': 'fn save() { gate_check(); }\n',
    'app/src/logins.rs': 'fn save() {}\n',
    'app/src/logins_tests.rs': 'fn save() { gate_check(); }\n',
  }, (scan) => [...scan.functionsCalling(['gate_check('])])
  assert.deepEqual(found, ['core/src/logins.rs::save'])
})

test('a definition is not a call', () => {
  assert.deepEqual(scanned({ 'src/lib.rs': 'pub fn gate_check(x: u8) -> u8 { x }\n' }, (scan) => [...scan.functionsCalling(['gate_check('])]), [])
})

test('every receiver of a checked method is reported, including unusual ones', () => {
  const source = [
    'fn a(presence: &Gate, context: &Context, proof: &Proof) {',
    '    presence.require(1);',
    '    context.presence.require(2);',
    '    state.gate().require(3);',
    '    make_proof()?.require(4);',
    '    return proof . require (5);',
    '}',
  ].join('\n')
  const receivers = scanned({ 'src/lib.rs': source }, (scan) => [...scan.receiversOf(['require']).keys()].sort())
  assert.deepEqual(receivers, ['src/lib.rs:<unknown>', 'src/lib.rs:context.presence', 'src/lib.rs:presence', 'src/lib.rs:proof', 'src/lib.rs:state.gate()'])
})

test('a C string literal does not turn the rest of the file inside out', () => {
  const source = 'fn quiet() {\n    let name = c"}";\n    let raw = cr##"x" gate_check( } "# "##;\n}\nfn loud() {\n    gate_check();\n}\n'
  assert.deepEqual(scanned({ 'src/lib.rs': source }, (scan) => [...scan.functionsCalling(['gate_check('])]), ['src/lib.rs::loud'])
})

test('a test attribute is removed whatever its spacing', () => {
  const source = [
    '#[cfg( test )]',
    'mod spaced_tests { fn inside() { gate_check(); } }',
    '# [ cfg (test) ]',
    'fn helper_for_tests() { gate_check(); }',
    'fn shipped() { gate_check(); }',
  ].join('\n')
  assert.deepEqual(scanned({ 'src/lib.rs': source }, (scan) => [...scan.functionsCalling(['gate_check('])]), ['src/lib.rs::shipped'])
})

test('the attributes before a test attribute go with the test item', () => {
  const source = '#[cfg(unix)]\n#[cfg( test )]\nfn probe() { gate_check(); }\nfn shipped() { gate_check(); }\n'
  const found = scanned({ 'src/lib.rs': source }, (scan) => scan.guardProfile(['gate_check(']))
  assert.deepEqual(found, ['src/lib.rs::shipped gate_check( result ;', 'src/lib.rs::shipped gate_check( top'])
})

test('a module with a raw identifier keeps the calls made through it', () => {
  const source = 'mod r#helpers { pub fn inspect(entry: &Entry) -> String { entry.password.clone() } }\nfn command(entry: &Entry) { let _ = r#helpers::inspect(entry); }\n'
  const found = scanned({ 'src/lib.rs': source }, (scan) => Object.fromEntries(scan.fieldReads(new Map([['command', ['src/lib.rs::command']]]), ['password'])))
  assert.deepEqual(found, { command: ['password'] })
})

test('the guard profile leaves out a call through a path outside the repository', () => {
  const source = 'fn checked() { gate_check(); }\nfn command() { checked(); other::checked(); }\n'
  const found = scanned({ 'src/lib.rs': source }, (scan) => scan.guardProfile(['gate_check(']).filter((line) => line.startsWith('src/lib.rs::command')))
  assert.deepEqual(found, ['src/lib.rs::command checked( result ;', 'src/lib.rs::command checked( top'])
})

test('an else written against its closing brace is part of the same statement', () => {
  const tight = 'fn chain(kind: &str) -> R {\n    if kind == "note" {\n        gate_check()?;\n    }else {\n        gate_check()?;\n    }\n    Ok(())\n}\n'
  const spaced = tight.replace('}else {', '} else {')
  const profile = (source) => scanned({ 'src/lib.rs': source }, (scan) => scan.guardProfile(['gate_check(']))
  assert.deepEqual(profile(tight), profile(spaced))
  assert.deepEqual(profile(spaced), [
    'src/lib.rs::chain gate_check( inside if kind == | else',
    'src/lib.rs::chain gate_check( inside if kind == | else',
  ])
})

test('a method call with a space before its parenthesis is not a field read', () => {
  const source = 'fn spaced(entry: &Entry) -> u8 { entry.password ().len() }\nfn cloned(entry: &Entry) -> String { entry.password.clone() }\n'
  const found = scanned({ 'src/lib.rs': source }, (scan) => Object.fromEntries(scan.fieldReads(new Map([['spaced', ['src/lib.rs::spaced']], ['cloned', ['src/lib.rs::cloned']]]), ['password'])))
  assert.deepEqual(found, { spaced: [], cloned: ['password'] })
})

test('a call through a path outside the repository does not reach a function that shares its name', () => {
  const source = [
    'struct Vault;',
    'impl Vault { fn parse(entry: &Entry) -> String { entry.password.clone() } }',
    'fn page(link: &str) { let _ = url::Url::parse(link); }',
    'fn typed(entry: &Entry) { let _ = Vault::parse(entry); }',
    'fn own(entry: &Entry) { let _ = crate::parse_tools::parse(entry); }',
    'fn bare(entry: &Entry) { let _ = parse(entry); }',
  ].join('\n')
  const roots = new Map(['page', 'typed', 'own', 'bare'].map((name) => [name, [`src/lib.rs::${name}`]]))
  const found = scanned({ 'src/lib.rs': source }, (scan) => Object.fromEntries(scan.fieldReads(roots, ['password'])))
  assert.deepEqual(found, { page: [], typed: ['password'], own: ['password'], bare: ['password'] })
})

test('a test item ends where its own body ends, whatever its header holds', () => {
  const source = [
    '#[cfg(test)]',
    '#[allow(dead_code)]',
    'pub fn adopt(key: [u8; 32], pair: (u8, u8)) -> Vec<[u8; 2]> { gate_check(); vec![] }',
    '#[cfg(test)]',
    'struct Pair<A, B> { left: A, right: B }',
    '#[cfg(test)]',
    'thread_local! { static COUNT: u8 = 0; }',
    'fn production(count: &Cell<u8>) {',
    '    #[cfg(test)]',
    '    COUNT.with(|count| gate_check(count, 1));',
    '    #[cfg(test)]',
    '    let probe: HashMap<u8, u8> = HashMap::new();',
    '    gate_check();',
    '}',
  ].join('\n')
  assert.deepEqual(scanned({ 'src/lib.rs': source }, (scan) => [...scan.functionsCalling(['gate_check('])]), ['src/lib.rs::production'])
})

test('a test attribute on a field or a match arm stops the scan instead of hiding code', () => {
  assert.throws(() => withoutTestItems(lexRust('struct S {\n    #[cfg(test)]\n    probe: u8,\n}\nfn production() { gate_check(); }\n'), 'src/lib.rs'), /cannot remove safely/)
  assert.throws(() => withoutTestItems(lexRust('fn a(x: u8) {\n    match x {\n        #[cfg(test)]\n        0 => gate_check(),\n        _ => {}\n    }\n}\n'), 'src/lib.rs'), /cannot remove safely/)
})

test('functions with the same name in one file are told apart by their impl', () => {
  const source = [
    'impl NewMasterWrap {',
    '    pub fn derive(password: &str) -> Self { Self }',
    '}',
    'impl<T: Clone> Sealer for NewKeyWraps<T> {',
    '    fn derive(password: &str) -> Self { gate_check(); Self }',
    '}',
    'fn unique() { gate_check(); }',
  ].join('\n')
  assert.deepEqual(scanned({ 'src/lib.rs': source }, (scan) => [...scan.functionsCalling(['gate_check('])].sort()), ['src/lib.rs::NewKeyWraps::derive', 'src/lib.rs::unique'])
})

test('a call outside every function body is reported as none, not as the function above it', () => {
  const source = 'fn before() {}\nstatic GATE: u8 = gate_check();\n'
  assert.deepEqual(scanned({ 'src/lib.rs': source }, (scan) => [...scan.functionsCalling(['gate_check('])]), ['src/lib.rs::none'])
})

test('a needle does not match the end of a longer name', () => {
  const source = 'fn advance_gate_check() {}\nfn caller() { advance_gate_check(); }\n'
  assert.deepEqual(scanned({ 'src/lib.rs': source }, (scan) => [...scan.functionsCalling(['gate_check('])]), [])
})

test('a checked method called through its type path is reported and counted', () => {
  const source = 'fn a(presence: &Gate) {\n    Gate::require(presence, 1);\n    crate::release::Gate::require(presence, 2);\n    presence.require(3);\n    presence.require(4);\n}\n'
  const receivers = scanned({ 'src/lib.rs': source }, (scan) => Object.fromEntries(scan.receiversOf(['require'])))
  assert.deepEqual(receivers, { 'src/lib.rs:Gate::': 1, 'src/lib.rs:crate::release::Gate::': 1, 'src/lib.rs:presence': 2 })
})

test('a check passed around as a value is reported, but an import is not', () => {
  const source = [
    'use crate::release::{',
    '    gate_check, other,',
    '};',
    'fn a() {',
    '    let gate = gate_check;',
    '    gate();',
    '}',
    'fn b() { gate_check(); gate_check::<u8>(); }',
  ].join('\n')
  assert.deepEqual(scanned({ 'src/lib.rs': source }, (scan) => [...scan.referencesWithoutCall(['gate_check'])]), ['src/lib.rs::a'])
})

test('a test attribute on a statement that ends in a block removes only that block', () => {
  const source = [
    'fn production(flag: bool, items: &[u8]) {',
    '    #[cfg(test)]',
    '    if flag { pause(); } else if items.is_empty() { pause(); } else { pause(); }',
    '    gate_check(1);',
    '    #[cfg(test)]',
    '    match flag { true => pause(), false => {} }',
    '    gate_check(2);',
    '    #[cfg(test)]',
    '    { pause(); }',
    '    gate_check(3);',
    '    #[cfg(test)]',
    "    'outer: for item in items { if *item == 0 { break 'outer; } }",
    '    gate_check(4);',
    '    #[cfg(test)]',
    '    unsafe { pause(); }',
    '    gate_check(5);',
    '}',
    '#[cfg(test)]',
    'extern "C" { fn probe(); }',
    'fn after_the_block() { gate_check(6); }',
  ].join('\n')
  const found = scanned({ 'src/lib.rs': source }, (scan) => scan.guardProfile(['gate_check(']))
  assert.deepEqual(found, [
    'src/lib.rs::after_the_block gate_check( result ;',
    'src/lib.rs::after_the_block gate_check( top',
    ...Array(5).fill('src/lib.rs::production gate_check( result ;'),
    ...Array(5).fill('src/lib.rs::production gate_check( top'),
  ])
})

test('a test attribute on an expression with a block in it stops the scan', () => {
  assert.throws(() => withoutTestItems(lexRust('fn a() {\n    #[cfg(test)]\n    Probe { value: 1 }.record();\n    gate_check();\n}\n'), 'src/lib.rs'), /cannot remove safely/)
})

test('a character outside the basic plane is one character literal', () => {
  const source = "fn quiet() {\n    let pair = ('\u{1F600}','{');\n    gate_check();\n}\n"
  assert.deepEqual(scanned({ 'src/lib.rs': source }, (scan) => [...scan.functionsCalling(['gate_check('])]), ['src/lib.rs::quiet'])
})

test('an impl with an attribute on the same line still names its methods', () => {
  const source = '#[cfg(windows)] impl Windows {\n    fn open() { gate_check(); }\n}\nimpl Linux {\n    fn open() {}\n}\n'
  assert.deepEqual(scanned({ 'src/lib.rs': source }, (scan) => [...scan.functionsCalling(['gate_check('])]), ['src/lib.rs::Windows::open'])
})

test('Self calls inside an impl count as calls through the type', () => {
  const source = 'impl NewKeyWraps {\n    fn derive() {}\n    fn fresh() { Self::derive(); }\n}\nimpl Other {\n    fn derive() {}\n    fn fresh() { Self::derive(); }\n}\n'
  const found = scanned({ 'src/lib.rs': source }, (scan) => [...scan.functionsCalling(['NewKeyWraps::derive('])])
  assert.deepEqual(found, ['src/lib.rs::NewKeyWraps::fresh'])
})

test('an import under another name is reported', () => {
  const source = 'use crate::release::{gate_check as recent_check, other};\nuse crate::kit::Maker as Fresh;\nfn a(value: u64) -> u32 { value as u32 }\n'
  const found = scanned({ 'src/lib.rs': source }, (scan) => [...scan.renamedImports(['gate_check', 'Maker', 'value'])].sort())
  assert.deepEqual(found, ['src/lib.rs:Maker as Fresh', 'src/lib.rs:gate_check as recent_check'])
})

test('what happens to each check result is reported', () => {
  const source = [
    'fn propagated() -> R { gate_check(1)?; Ok(()) }',
    'fn mapped() -> R { gate_check(2).map_err(|error| error.to_string()).map_err(wrap)?; Ok(()) }',
    'fn returned() -> R { gate_check(3) }',
    'fn dropped() { let _ = gate_check(4); }',
    'fn ignored() { gate_check(5).ok(); }',
    'fn bound() -> R { let checked = gate_check(6); checked }',
    'async fn awaited() -> R { helper().await?; Ok(()) }',
    'async fn helper() -> R { gate_check(7) }',
    'fn returning() -> R { return gate_check(8); }',
    'fn fallback() -> R { match helper_now() { Ok(value) => Ok(value), Err(_) => Ok(()) } }',
    'fn helper_now() -> R { gate_check(9) }',
    'fn lazily(cached: Option<R>) -> R { cached.unwrap_or_else(|| helper_now()) }',
    'fn either(ready: bool) -> bool { ready || helper_now().is_ok() }',
  ].join('\n')
  const found = scanned({ 'src/lib.rs': source }, (scan) => scan.guardProfile(['gate_check(']))
  assert.deepEqual(found, [
    'src/lib.rs::awaited helper( top',
    'src/lib.rs::bound gate_check( bound checked }',
    'src/lib.rs::bound gate_check( result let checked',
    'src/lib.rs::bound gate_check( top',
    'src/lib.rs::dropped gate_check( result let _',
    'src/lib.rs::dropped gate_check( top',
    'src/lib.rs::either helper_now( result .is_ok',
    'src/lib.rs::either helper_now( top',
    'src/lib.rs::fallback helper_now( result {',
    'src/lib.rs::fallback helper_now( top',
    'src/lib.rs::helper gate_check( top',
    'src/lib.rs::helper_now gate_check( top',
    'src/lib.rs::ignored gate_check( result .ok',
    'src/lib.rs::ignored gate_check( top',
    'src/lib.rs::lazily helper_now( result )',
    'src/lib.rs::lazily helper_now( top',
    'src/lib.rs::mapped gate_check( top',
    'src/lib.rs::propagated gate_check( top',
    'src/lib.rs::returned gate_check( top',
    'src/lib.rs::returning gate_check( top',
  ])
})

test('a function reaches a check only through calls whose every same-named target reaches it', () => {
  const source = [
    'fn gated() { gate_check(); }',
    'fn wrapper() { gated(); }',
    'fn command() { wrapper(); }',
    'fn trim() { gate_check(); }',
    'fn view(text: &str) { text.trim(); }',
    'mod a { pub fn open() { super::gate_check(); } }',
    'mod b { pub fn open() {} }',
    'fn ambiguous() { open(); }',
  ].join('\n')
  const found = scanned({ 'src/lib.rs': source }, (scan) => {
    const seeds = [...scan.functionsCalling(['gate_check('])]
    return [...scan.reaching(seeds).reached].sort()
  })
  assert.deepEqual(found, ['src/lib.rs::a::open', 'src/lib.rs::command', 'src/lib.rs::gated', 'src/lib.rs::trim', 'src/lib.rs::wrapper'])
})

test('a skipped test file must be declared under cfg(test), by path or by include', () => {
  const files = {
    'src/lib.rs': [
      '#[cfg(test)]',
      'mod lib_tests;',
      '#[cfg(test)]',
      '#[path = "named_tests.rs"]',
      'mod renamed;',
      'mod real_tests;',
      '#[cfg_attr(windows, cfg(test))]',
      'mod conditional_tests;',
      '#[ cfg( test ) ]',
      'mod spaced_tests;',
      'pub mod store;',
    ].join('\n'),
    'src/lib_tests.rs': 'mod inner { include!("more_tests.rs"); }',
    'src/more_tests.rs': 'fn more() {}',
    'src/named_tests.rs': 'fn named() {}',
    'src/real_tests.rs': 'pub fn shipped() {}',
    'src/store.rs': '#[cfg(test)]\nmod tests;\ninclude!("stray_tests.rs");',
    'src/store/tests.rs': 'fn store_test() {}',
    'src/stray_tests.rs': 'pub fn stray() {}',
    'src/orphan_tests.rs': 'pub fn orphan() {}',
    'src/conditional_tests.rs': 'pub fn conditional() {}',
    'src/spaced_tests.rs': 'fn spaced() {}',
  }
  const found = scanned(files, (scan) => scan.testFilesWithoutDeclaration())
  assert.deepEqual(found, ['src/conditional_tests.rs', 'src/orphan_tests.rs', 'src/real_tests.rs', 'src/stray_tests.rs'])
})

test('the guard profile lists each check under a condition and each early return, through helpers too', () => {
  const source = [
    'fn always() -> R {',
    '    gate_check()?;',
    '    Ok(())',
    '}',
    'fn sometimes(kind: &str, field: &str) -> R {',
    '    if kind == "note" {',
    '        gate_check()?;',
    '    } else if field != "number" {',
    '        if kind == "wifi" {',
    '            return Ok(field_value(kind));',
    '        }',
    '        gate_check()?;',
    '    }',
    '    Ok(())',
    '}',
    'fn wrapper(kind: &str) -> R {',
    '    if kind.is_empty() {',
    '        return Err("Choose a kind.".into());',
    '    }',
    '    always()',
    '}',
    'fn shortcut(kind: &str) -> R {',
    '    if kind == "codes" {',
    '        return Ok(codes.join("\\n"));',
    '    }',
    '    always()',
    '}',
    'fn expression(kind: &str) -> R {',
    '    let value = if kind == "codes" { codes_of(kind)? } else { wrapper(kind)? };',
    '    Ok(value)',
    '}',
    'fn delegating(kind: &str) -> R {',
    '    let pick = |value: u8| { return value; };',
    '    return wrapper(kind);',
    '}',
    'fn helper() -> u8 { return 1; }',
    'fn unrelated() -> R { text.always(); Ok(()) }',
  ].join('\n')
  const found = scanned({ 'src/lib.rs': source }, (scan) => scan.guardProfile(['gate_check(']))
  assert.deepEqual(found, [
    'src/lib.rs::always gate_check( top',
    'src/lib.rs::delegating return value',
    'src/lib.rs::delegating wrapper( top',
    'src/lib.rs::expression wrapper( inside let value = if kind == | else',
    'src/lib.rs::shortcut always( top',
    'src/lib.rs::shortcut return Ok(codes.join( ))',
    'src/lib.rs::sometimes gate_check( inside if kind == | else if field != | if kind ==',
    'src/lib.rs::sometimes gate_check( inside if kind == | else if field != | if kind ==',
    'src/lib.rs::sometimes return Ok(field_value(kind))',
    'src/lib.rs::wrapper always( top',
  ])
})

test('a method call with the name of a function that reaches a check is not a guard call', () => {
  const source = [
    'fn join() -> R { gate_check() }',
    'mod other { pub fn release() {} }',
    'fn release() -> R { gate_check() }',
    'fn joined(codes: &[String]) -> R {',
    '    if codes.is_empty() {',
    '        return Ok(codes.join(","));',
    '    }',
    '    join()',
    '}',
    'fn released() -> R {',
    '    if ready() {',
    '        return Ok(release());',
    '    }',
    '    join()',
    '}',
  ].join('\n')
  const found = scanned({ 'src/lib.rs': source }, (scan) => scan.guardProfile(['gate_check(']))
  assert.deepEqual(found, [
    'src/lib.rs::crate::release gate_check( top',
    'src/lib.rs::join gate_check( top',
    'src/lib.rs::joined join( top',
    'src/lib.rs::joined return Ok(codes.join( ))',
    'src/lib.rs::released join( top',
    'src/lib.rs::released return Ok(release())',
  ])
})

test('a check inside a block is pinned with every branch and arm of its statement', () => {
  const source = [
    'fn chain(kind: &str, force: bool) -> R {',
    '    if kind == "note" {',
    '        gate_check()?;',
    '    } else if force {',
    '        forget()?;',
    '    } else {',
    '        gate_check()?;',
    '    }',
    '    Ok(())',
    '}',
    'fn arms(kind: Kind) -> R {',
    '    match kind {',
    '        Kind::A => gate_check()?,',
    '        Kind::B => {}',
    '        _ => gate_check()?,',
    '    }',
    '    Ok(())',
    '}',
    'fn nested(ready: bool, kind: &str) -> R {',
    '    if ready {',
    '        if kind == "wifi" {',
    '            gate_check()?;',
    '        }',
    '    }',
    '    Ok(())',
    '}',
  ].join('\n')
  const found = scanned({ 'src/lib.rs': source }, (scan) => scan.guardProfile(['gate_check(']))
  assert.deepEqual(found, [
    'src/lib.rs::arms gate_check( inside match kind | Kind::A => | Kind::B => | _ =>',
    'src/lib.rs::arms gate_check( inside match kind | Kind::A => | Kind::B => | _ =>',
    'src/lib.rs::chain gate_check( inside if kind == | else if force | else',
    'src/lib.rs::chain gate_check( inside if kind == | else if force | else',
    'src/lib.rs::nested gate_check( inside if ready | if kind ==',
  ])
})

test('a break, a continue or a return before a later helper that shares a name is listed', () => {
  const source = [
    'fn release() -> R { gate_check() }',
    'mod other { pub fn release() {} }',
    'fn answer(items: &[u8]) -> R {',
    '    gate_check()?;',
    '    for item in items {',
    '        if *item == 0 { continue; }',
    '        if *item == 9 { break; }',
    '    }',
    '    if items.is_empty() {',
    '        return Ok(Vec::new());',
    '    }',
    '    release()',
    '}',
  ].join('\n')
  const found = scanned({ 'src/lib.rs': source }, (scan) => scan.guardProfile(['gate_check(']))
  assert.deepEqual(found, [
    'src/lib.rs::answer break',
    'src/lib.rs::answer continue',
    'src/lib.rs::answer gate_check( top',
    'src/lib.rs::answer return Ok(Vec::new())',
    'src/lib.rs::crate::release gate_check( top',
  ])
})

test('every check call is listed, top-level calls whose result is passed on included', () => {
  const source = [
    'fn helper() -> R { gate_check(1) }',
    'fn both() -> R {',
    '    helper()?;',
    '    gate_check(2)?;',
    '    Ok(())',
    '}',
    'fn one() -> R {',
    '    gate_check(2)?;',
    '    Ok(())',
    '}',
  ].join('\n')
  const found = scanned({ 'src/lib.rs': source }, (scan) => scan.guardProfile(['gate_check(']))
  assert.deepEqual(found, [
    'src/lib.rs::both gate_check( top',
    'src/lib.rs::both helper( top',
    'src/lib.rs::helper gate_check( top',
    'src/lib.rs::one gate_check( top',
  ])
})

test('each later use of a bound check result or of a closure holding a check is listed', () => {
  const source = [
    'fn ignored() -> R { let allowed = gate_check(1); allowed.ok(); Ok(()) }',
    'fn passed() -> R { let allowed = gate_check(2); allowed?; Ok(()) }',
    'fn dropped() -> R { let check = || gate_check(3); let _ = check(); Ok(()) }',
    'fn braced() -> R { let check = move || { gate_check(4)?; Ok(()) }; check()?; Ok(()) }',
    'fn unwrapped() -> R { let token = gate_check(5)?; use_it(token); Ok(()) }',
  ].join('\n')
  const found = scanned({ 'src/lib.rs': source }, (scan) => scan.guardProfile(['gate_check(']))
  assert.deepEqual(found, [
    'src/lib.rs::braced gate_check( bound check() ?',
    'src/lib.rs::braced gate_check( inside let check = move ||',
    'src/lib.rs::dropped gate_check( bound check() let _',
    'src/lib.rs::dropped gate_check( result ;',
    'src/lib.rs::dropped gate_check( top',
    'src/lib.rs::ignored gate_check( bound allowed .ok',
    'src/lib.rs::ignored gate_check( result let allowed',
    'src/lib.rs::ignored gate_check( top',
    'src/lib.rs::passed gate_check( bound allowed ?',
    'src/lib.rs::passed gate_check( result let allowed',
    'src/lib.rs::passed gate_check( top',
    'src/lib.rs::unwrapped gate_check( top',
  ])
})

test('a compile condition on or inside a function that reaches a check is listed', () => {
  const files = {
    'src/lib.rs': [
      'mod release;',
      '#[cfg(debug_assertions)] mod backups;',
      'fn debug_only() -> R {',
      '    #[cfg(debug_assertions)]',
      '    gate_check()?;',
      '    Ok(())',
      '}',
      'fn flagged() -> R { if cfg!(debug_assertions) { gate_check()?; } Ok(()) }',
      '#[cfg(unix)]',
      'fn unix_only() -> R { gate_check() }',
      '#[cfg_attr(windows, allow(dead_code))]',
      'impl Store { fn save(&self) -> R { gate_check() } }',
      '#[cfg(windows)]',
      'fn unrelated() {}',
    ].join('\n'),
    'src/backups.rs': 'fn export() -> R { gate_check()?; Ok(()) }\n',
    'src/release.rs': '#![cfg(feature = "extra")]\nfn other() -> R { gate_check() }\n',
  }
  const found = scanned(files, (scan) => scan.guardProfile(['gate_check(']).filter((line) => line.includes(' condition ')))
  assert.deepEqual(found, [
    'src/backups.rs::export condition #[cfg(debug_assertions)]',
    'src/lib.rs::debug_only condition #[cfg(debug_assertions)]',
    'src/lib.rs::flagged condition cfg!(debug_assertions)',
    'src/lib.rs::save condition #[cfg_attr(windows, allow(dead_code))]',
    'src/lib.rs::unix_only condition #[cfg(unix)]',
    'src/release.rs::other condition #![cfg(feature = "extra")]',
  ])
})

test('a check call inside a macro is listed with the macro', () => {
  const source = 'fn asserted() { debug_assert!(gate_check().is_ok()); }\nfn logged() -> R { log!("{:?}", helper()?); Ok(()) }\nfn helper() -> R { gate_check() }\n'
  const found = scanned({ 'src/lib.rs': source }, (scan) => scan.guardProfile(['gate_check(']).filter((line) => / within | condition /.test(line)))
  assert.deepEqual(found, [
    'src/lib.rs::asserted condition debug_assert!',
    'src/lib.rs::asserted gate_check( within debug_assert!',
    'src/lib.rs::logged helper( within log!',
  ])
})

test('every production definition of a check name is listed, so a local stub shows', () => {
  const files = {
    'src/lib.rs': 'pub fn gate_check() -> R { inner() }\n',
    'src/backups.rs': 'fn export() -> R { gate_check()?; Ok(()) }\n#[cfg(not(test))]\nfn gate_check() -> R { Ok(()) }\n#[cfg(test)]\nfn gate_check_for_tests() {}\n',
  }
  const found = scanned(files, (scan) => scan.guardProfile(['gate_check(']).filter((line) => line.includes(' defined ')))
  assert.deepEqual(found, ['gate_check defined src/backups.rs::gate_check', 'gate_check defined src/lib.rs::gate_check'])
})

test('a compile condition inside a check, a function it calls or a method in its file is listed, and so is one on a use of a check', () => {
  const files = {
    'src/lib.rs': [
      '#[cfg(debug_assertions)]',
      'use crate::release::gate_check;',
      '#[cfg(not(debug_assertions))]',
      'use crate::stub::gate_check;',
      '#[cfg(windows)]',
      'use crate::other::unrelated;',
      'fn export() -> R { gate_check()?; Ok(()) }',
    ].join('\n'),
    'src/release.rs': [
      'pub fn gate_check() -> R {',
      '    if cfg!(not(debug_assertions)) { return Ok(()); }',
      '    still_counting()?;',
      '    COUNT.trip()',
      '}',
      'impl Count {',
      '    fn trip(&self) -> R { if self.would_trip() { Err(()) } else { Ok(()) } }',
      '    fn would_trip(&self) -> bool {',
      '        #[cfg(not(debug_assertions))]',
      '        return false;',
      '        true',
      '    }',
      '}',
      'fn still_counting() -> R {',
      '    #[cfg(not(debug_assertions))]',
      '    return Ok(());',
      '    Err(())',
      '}',
    ].join('\n'),
  }
  const found = scanned(files, (scan) => scan.guardProfile(['gate_check(']).filter((line) => line.includes(' condition ')))
  assert.deepEqual(found, [
    'src/lib.rs condition #[cfg(debug_assertions)] on use crate::release::gate_check;',
    'src/lib.rs condition #[cfg(not(debug_assertions))] on use crate::stub::gate_check;',
    'src/release.rs::gate_check condition cfg!(not(debug_assertions))',
    'src/release.rs::still_counting condition #[cfg(not(debug_assertions))]',
    'src/release.rs::would_trip condition #[cfg(not(debug_assertions))]',
  ])
})

test('code in a folder the scan skips, or pulled in by path or include, is listed', () => {
  const files = {
    'src/lib.rs': '#[path = "gen/stub.rs"]\nmod stub;\nfn a() { include!("piece.rs"); }\nfn b() -> &str { include_str!("words.txt") }\n',
    'src/gen/stub.rs': 'pub fn gate_check() -> R { Ok(()) }\n',
    'src/piece.rs': 'gate_check();\n',
    'tests/outside.rs': 'fn integration() {}\n',
  }
  const found = scanned(files, (scan) => scan.hiddenCode())
  assert.deepEqual(found, ['src/gen/stub.rs is skipped by the scan', 'src/lib.rs #[path = "gen/stub.rs"]', 'src/lib.rs include!("piece.rs"); }'])
})

test('the secret fields each command reads are found through the functions it calls', () => {
  const source = [
    'fn suggest(entry: &Entry, field: &str) -> String { if field == "username" { entry.username.clone() } else { other(entry) } }',
    'fn other(entry: &Entry) -> String { entry.password.clone() }',
    'fn quiet(entry: &Entry) -> String { entry.username.clone() }',
    'fn method_only(entry: &Entry) -> String { entry.password_score().to_string() }',
  ].join('\n')
  const found = scanned({ 'src/lib.rs': source }, (scan) => Object.fromEntries(scan.fieldReads(new Map([['suggest', ['src/lib.rs::suggest']], ['quiet', ['src/lib.rs::quiet']], ['method_only', ['src/lib.rs::method_only']]]), ['password', 'number'])))
  assert.deepEqual(found, { suggest: ['password'], quiet: [], method_only: [] })
})

test('a return that starts with Err but goes on past it is listed, and a plain one is not', () => {
  const source = [
    'fn export(path: &str) -> R {',
    '    if path.is_empty() { return Err(String::new()); }',
    '    match path { "a" => return Err(String::from("a")), _ => {} }',
    '    if path.ends_with(".skip") { return Err(String::new()).or_else(|_: String| Ok(String::new())); }',
    '    gate_check()?;',
    '    Ok(String::new())',
    '}',
  ].join('\n')
  const found = scanned({ 'src/lib.rs': source }, (scan) => scan.guardProfile(['gate_check(']).filter((line) => line.includes(' return ')))
  assert.deepEqual(found, ['src/lib.rs::export return Err(String::new()).or_else(|_: String| Ok(String::new()))'])
})

test('a vendor, target or node_modules folder under src is listed as hidden', () => {
  const files = {
    'src/lib.rs': 'pub mod vendor;\n',
    'src/vendor/mod.rs': 'pub fn count_pin_unlock() {}\n',
    'vendor/outside/src/lib.rs': 'pub fn library() {}\n',
  }
  assert.deepEqual(scanned(files, (scan) => scan.hiddenCode()), ['src/vendor/mod.rs is skipped by the scan'])
})

test('an import renamed to a watched name is reported', () => {
  const source = 'use crate::file_choices::allow_export as gate_check;\nuse std::result::Result::Ok as Err;\nuse crate::other::{a as b};\n'
  assert.deepEqual(scanned({ 'src/lib.rs': source }, (scan) => [...scan.importsAs(['gate_check', 'Err'])].sort()), ['src/lib.rs:Ok as Err', 'src/lib.rs:allow_export as gate_check'])
})

test('a secret field taken out by destructuring counts as a read', () => {
  const source = 'fn summary(entry: &Entry) -> String { let Entry { password, .. } = entry; password.clone() }\nfn typed(entry: &Entry) -> String { let Entry { ref number, .. } = entry; number.clone() }\nfn path() -> u8 { password::LENGTH }\n'
  const found = scanned({ 'src/lib.rs': source }, (scan) => Object.fromEntries(scan.fieldReads(new Map([['summary', ['src/lib.rs::summary']], ['typed', ['src/lib.rs::typed']], ['path', ['src/lib.rs::path']]]), ['password', 'number'])))
  assert.deepEqual(found, { summary: ['password'], typed: ['number'], path: [] })
})
