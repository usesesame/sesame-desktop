# Sesame

Sesame is a password manager that keeps your vault on your own computer. You
can use it without an account, and optional Sync keeps an encrypted copy on a
server you choose. That server never sees your master password, your recovery
kit or anything inside the vault.

Sesame is early software and nobody independent has reviewed it yet, so don't
keep your only copy of important passwords in it for now.

This repository holds the desktop app for Windows and Linux and the browser
helper that the extension talks to. The
[browser extension](https://github.com/usesesame/sesame-browser-extension),
the [server](https://github.com/usesesame/sesame-server) and the
[website](https://github.com/usesesame/sesame-website) live in their own
repositories.

## Run it

You need Node.js 24.20 and Rust 1.98.0 with `rustfmt` and `clippy`, which
`rustup component add rustfmt clippy` adds. Linux also needs a few system
libraries.

On Debian and Ubuntu:

```sh
sudo apt-get install --no-install-recommends \
  libdbus-1-dev libfontconfig1-dev libsecret-tools \
  build-essential curl file pkg-config xdg-utils
```

On Arch Linux:

```sh
sudo pacman -Syu
sudo pacman -S --needed \
  base-devel curl file dbus fontconfig libsecret xdg-utils
```

Then start the app with a separate trial vault, so your own vault stays
untouched. On Windows, write `npm.cmd` instead of `npm`.

```sh
npm ci
npm run desktop:lattice -- --trial
```

`npm run desktop:check:changed` lints and tests the parts you changed. CI runs
the rest on the pull request and in the merge queue.
[CONTRIBUTING.md](CONTRIBUTING.md) explains the workflow and the security
rules for vault, browser and sign-in code. To build the installers for your
system, run `npm run desktop:lattice:bundle`. The guide to the
[native app](src-lattice/README.md) has the details.

## What works where

| Capability | Windows | Linux |
| --- | --- | --- |
| Local vault: create, unlock, search, import, back up, export | Yes | Yes |
| Tray, quick access, start at sign-in | Yes | Yes |
| Global quick access shortcut | Yes | If your desktop offers it |
| Browser extension connection | Yes | DEB and RPM builds, validation pending |
| Automatic lock on screen lock | Yes | Built, validation pending |
| Automatic lock on inactivity | Yes | Yes |
| Unlock with PIN | Yes | Secret Service wallet, validation pending |
| Unlock with Windows Hello | Yes | No |
| Auto-type | Yes | No |
| Account linking | Yes | Secret Service wallet, validation pending |
| Signed desktop updates | Yes | AppImage, DEB and RPM |
| New version notice | Yes | Yes |
| `sesame` command line tool | Yes, every request asks | Yes, DEB and RPM put it on the path |

Sesame asks GitHub for the newest version when it starts, once a day, and once
an hour after a check that could not reach it, so GitHub sees your IP address
at those times. Settings, About Sesame turns this off.

A few things on Linux need your attention:

- The quick access shortcut needs a desktop that offers global shortcuts to
  apps, such as KDE Plasma or a current Hyprland. On others, Settings shows a
  command you can bind to keys yourself.
- Sesame follows your screen lock through systemd. Without it, Sesame opens
  with a warning and only locks when you lock it or stop using it.
- Work in other apps keeps Sesame unlocked on GNOME, on X11, on KDE Plasma 6.4
  or later, and on other current Wayland desktops such as Sway 1.11. On older
  Wayland desktops only activity in Sesame counts.
- PIN unlock and account linking need a Secret Service wallet. Sesame starts
  `gnome-keyring-daemon` or `ksecretd` when one is installed, so on Arch
  install `gnome-keyring` or `kwallet` if you have neither.
- The AppImage updates itself when it sits in a folder you can change. DEB and
  RPM installs ask for your system password through `pkexec`. Quit and reopen
  Sesame afterwards to use the new version. On systems that can't do either,
  such as Fedora Silverblue, Sesame tells you about a new version and you
  install it yourself.
- If you replace the AppImage yourself, start it once so it refreshes the
  browser helper it copies to `~/.local/share/sesame/browser-host`.

The rest of the limits, including what the PIN does and doesn't protect, are
in [SECURITY.md](.github/SECURITY.md#known-limits).

## Licence and security

Sesame is licensed under the
[GNU Affero General Public License v3.0 or later](LICENSE). A modified build or
hosted service can't present itself as official Sesame, and the
[trademark policy](TRADEMARKS.md) says what it must rename.

Report security problems through [SECURITY.md](.github/SECURITY.md), not a
public issue, and use made-up data in examples, screenshots and bug reports.
