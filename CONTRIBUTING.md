# Contributing to Sesame

This repository is the Sesame desktop app:

- `src-lattice/`: the desktop app, with its colours, spacing and fonts in
  `ui/design/`
- `src-tauri/`: the Rust vault core, the network and platform code the app
  uses, and the host of the previous app
- `src/` and `design/`: the interface of the previous app. Releases no longer
  build it. It stays for a while so we can go back if the new app has a serious
  fault
- `tools/`: contract checks, release helpers, and CI scripts
- `.github/`: delivery controls

The rest of Sesame lives in its own repositories, one per trust boundary:

- [sesame-browser-extension](https://github.com/usesesame/sesame-browser-extension):
  the Chrome and Edge extension
- `sesame-server`: the vault-blind Go API, the account portal, and the admin app
- `sesame-website`: the public site

Work on those belongs in those repositories. Keep a pull request here to one
thing. If a change here needs a matching change over there, open both, link
them, and say in each which one merges first.

Talk to the owner before you start, so that two people do not rewrite the same
file from different directions.

## Getting set up

You need Node.js 24.20 and Rust 1.98.0. Linux also needs the libraries listed
in [README.md](README.md), and `dbus-run-session` and `gnome-keyring-daemon` for
the tests.

```bash
npm ci
npm run desktop:lattice:test
```

That passes on a fresh clone with no `.env`, no API running, and no database.
If it fails before you have touched anything, the problem is your toolchain and
not your change.

To run the app while you work:

```bash
npm run desktop:lattice -- --trial
```

The trial keeps its own vault. `npm run desktop:lattice -- --demo` shows the
same interface with made-up logins and never touches a vault file. It is
quicker for interface work, but anything touching the vault needs the trial.

Working on the previous app also needs WebView2 on Windows, and WebKitGTK 4.1
with its tray libraries on Linux. `npm run desktop:linux:prerequisites` names
what is missing, and `npm run tauri:dev:browser` starts it.

## Never commit secrets

Real vaults, password-manager exports, passwords, PINs, recovery kits, backup
codes, TOTP seeds, account tokens, production data, private signing material,
and screenshots showing any of them stay out of the repository and out of pull
requests. Tests and documentation use invented data.

CI scans the full history. If a secret reaches a branch, rotate it. Amending
the commit does not unpublish it.

## Before you open a pull request

While you work, run the test that covers your change. Before you push, run:

```bash
npm run desktop:check:changed
```

It compares your branch with `origin/main`, then lints and tests only the parts
you changed. Add `-- --list` to see the commands first.

CI runs the rest on the pull request and in the merge queue, so you don't need
the full suite on your own computer. If a CI job fails, run that job's failing
test locally, fix it and push again. `npm run desktop:ci` runs the interface,
contract and `src-tauri` checks in one command if you want them.

| To run | Use |
| --- | --- |
| One interface test | `npm run desktop:test:unit -- <file>` |
| One Rust test | `npm run desktop:test:rust -- -p sesame-core <name>` |
| The native app tests | `npm run desktop:lattice:test` |
| The contract tests | `npm run desktop:contracts` |

A pull request that only changes app code leaves the installer and package jobs
to the merge queue, which always runs every job. `tools/ci-plan.mjs` decides.

Rust tests create vaults with a much cheaper key derivation than a real vault
uses. The `low-cost-test-kdf` feature turns it on, only as a test dependency,
and an optimised build with that feature does not compile. Only a test program
creates such a vault. Every other vault is created and opened at its full cost.

Unit tests cover the Svelte controllers and Rust vault core. Installed-app
lifecycle evidence comes from `npm run desktop:linux:package:gate`,
`npm run installer:evidence:collect`, and
`npm run installer:evidence:compare`; the Windows row runs on the
windows-latest CI job. If you change unlock, migration, import, backup, or the
browser fill flow, exercise it by hand and write in the pull request what you
did and what you saw.

## Filling in the pull request template

The security and data boundary section is not a formality. Tick "not
applicable" only when the change cannot affect unlock, encryption, backup,
import, browser messaging, authentication, or audit behaviour. If you had to
stop and think about whether it applies, it applies, so say what changed and
what still holds.

## Code rules

Lint encodes most of these, so `npm run desktop:lint:js` and `npm run
desktop:lint:rust` are the fastest way to find out whether your change fits.
The reasons behind them:

- No `console` output in the shipped frontend, and no raw error strings, paths,
  domains, or entry identifiers in diagnostics. Diagnostics are made to be
  handed to support, so they carry codes and categories, never contents.
- No `unwrap()` in the Rust vault core. A panic there strands someone in front
  of the one copy of a credential they cannot get any other way.
- The Rust host owns secrets and filesystem access. The interface asks the host
  for them and never opens a vault file itself.
- No credential persistence in extension storage. The reasoning is in
  [DESIGN.md](https://github.com/usesesame/sesame-browser-extension/blob/main/DESIGN.md)
  in the extension repository.

## Writing interface copy

Write like a desktop tool that respects the reader. Buttons start with a verb
(`Import`, `Copy`, `Create backup`). Labels state the state (`Missing`,
`3 codes stored`). Errors say what failed and what to do next.

Security text states the boundary plainly instead of promising a feeling, and
never claims more than the code does. Leave out "seamless", "effortless",
"peace of mind", and "powerful", along with "not X but Y" contrasts and
three-item lists where one accurate sentence does the work. Icons are controls,
not decoration.

No em dashes anywhere: interface copy, code comments, commit messages,
documentation. A comma, a colon, a full stop, or brackets will do the job.

## The browser extension boundary

The extension itself is in
[sesame-browser-extension](https://github.com/usesesame/sesame-browser-extension).
The desktop side of that boundary is here, in
`src-tauri/sesame-platform/src/browser_host/` and
`src-tauri/sesame-platform/src/browser_pipe/`, with the wire format under
`src-tauri/contracts/browser/`.

Changing either side needs a security-boundary review and the clean-profile
verification described in the extension repository's
[README](https://github.com/usesesame/sesame-browser-extension/blob/main/README.md).

`npm run desktop:host:test:linux` runs the real extension in a real Chromium
against the native host and a live test build of the desktop. The test pairs a
new profile, restarts Chromium and checks that the pairing still works. It
fills a fictional login and checks that another origin gets nothing. With the vault
locked, it checks that navigating to another page on the same site cancels
the fill even after unlock. It also closes the popup and checks that the
original page gets the login only after unlock and one desktop approval.
The test bridge answers the prompts. It needs a display, so run it as
`xvfb-run -a dbus-run-session -- npm run desktop:host:test:linux -- --extension-directory <checkout>`
with an extension checkout that has its dependencies installed. Pull requests
run it against the extension release named in
`src-tauri/contracts/browser/extension-pin.json`, and a nightly workflow runs it
against the extension's main branch.

To test a manual update, verify the checksums and attestations of both
Chromium release ZIPs and extract them into separate directories. Append
`--upgrade-from <older-directory> --upgrade-to <newer-directory>` to the
command above. Use an isolated X display. The test sends the fill shortcut
to a fictional login page and checks the desktop approval. It tries the new
package in a fresh profile and again after replacing the old package in a
paired profile. It leaves both source directories alone.

## Reporting a security issue

Do not open a public issue. Follow [.github/SECURITY.md](.github/SECURITY.md).
