# Sesame native desktop

This preview opens a Lattice window on Sesame's Rust vault services. The installed app still uses Tauri. Use fictional data and a new folder for the preview. Keep your everyday vault in the installed app.

## Try the window

From the repository root, run the demo without creating a vault.

```sh
npm run desktop:lattice -- --demo
```

Add `--theme light` or `--theme dark` to choose a theme. The default follows your system.

## Save a disposable vault

On Linux or Windows, run this command to start a separate trial. Run it again to reopen the same vault after quitting.

```sh
npm run desktop:lattice -- --trial
```

The trial lives in `~/.local/share/sesame-lattice-trial/profile` on Linux and `%LOCALAPPDATA%\sesame-lattice-trial\profile` on Windows. Only one trial window can use it at a time.

To choose a different folder, give the preview a new folder name in an existing directory. On Linux, Sesame needs logind to monitor your session. If the desktop started Sesame through the user manager, close any other login sessions first. In this mode, starting or ending a login session on the system can lock the window and require a restart.

```sh
npm run desktop:lattice -- --new-profile ./fictional-profile
```

Choose a master password and follow the recovery instructions. Add a login and try the password generator. You can save additional websites, a browser filling rule, a two-factor secret, recovery details and custom fields. Leave a saved secret blank to keep it. Edit the login name, then open History to preview and restore the previous version. The Backups page saves an encrypted copy under `backups` in that folder.

Close the window before reopening the same folder. Only one process should use a profile at a time.

```sh
npm run desktop:lattice -- --data-dir ./fictional-profile
```

Settings lets you set or remove a PIN and choose websites where Sesame skips save prompts. The preview can save alias settings in the vault. Creating an alias in the login editor sends a real request to the selected provider. Leave alias settings empty for a local trial.

## Scope

The preview can show codes saved with logins. In the trial, choose Add item to save a login, card, secure note, identity, Wi-Fi network, SSH key, software licence, document or custom record. You can open saved items and confirm your master password to show a hidden value. You can edit logins and rename or update secure notes. Use the installed app to edit the other item types, attach files to documents, verify or restore backups, pair a browser, approve command line requests or use Sync. The native host does not install an extension or register startup commands.

Run `npm run desktop:lattice:test` from the repository root to exercise the host. The Linux profile tests start an isolated session with `dbus-run-session` and `gnome-keyring-daemon`.
