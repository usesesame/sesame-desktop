# Sesame native desktop

This is Sesame's desktop app for Windows and Linux. It opens a Lattice window on Sesame's Rust vault services. The commands below start a trial build, which keeps its own profile. Use fictional data and a new folder for it. Keep your everyday vault in the installed app.

## Try the window

From the repository root, run the demo. It opens a temporary vault filled with made-up logins and removes it when you close the window. The unlock screen shows its password.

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

To choose a different folder, give the preview a new folder name in an existing directory. On Linux, Sesame uses logind to lock with your screen. Without a login session it opens with a warning, and it refuses to open when it cannot tell which session is yours. If the desktop started Sesame through the user manager, close any other login sessions first. In this mode, starting or ending a login session on the system can lock the window and require a restart.

```sh
npm run desktop:lattice -- --new-profile ./fictional-profile
```

Choose a master password and follow the recovery instructions. Add a login and try the password generator. You can save additional websites, a browser filling rule, a two-factor secret, recovery details and custom fields. Leave a saved secret blank to keep it. Edit the login name, then open History to preview and restore the previous version. The Backups tab in History saves an encrypted copy under `backups` in that folder.

Close the window before reopening the same folder. Only one process should use a profile at a time.

The preview refuses a folder that is the installed app's profile, sits inside it, contains it or links to it. A folder whose own files link into that profile or its backups is refused too.

```sh
npm run desktop:lattice -- --data-dir ./fictional-profile
```

Settings lets you set or remove a PIN and choose websites where Sesame skips save prompts. The preview can save alias settings in the vault. Creating an alias in the login editor sends a real request to the selected provider. Leave alias settings empty for a local trial.

## Scope

The preview can show codes saved with logins. In the trial, choose Add item to save a login, card, secure note, identity, Wi-Fi network, SSH key, software licence, document or custom record. You can open saved items and confirm your master password to show a hidden value. You can edit all nine item types. Open a saved item and choose the pencil. Leave a hidden value blank to keep it. For a custom record, remove the field to discard its saved value. In a disposable profile, use a document to attach, save or remove files. Codes opens the login editor to add, change or remove a code. History has tabs for versions, activity and backups, and groups versions by item. Moving a selection to Trash applies to every item type. Permanent deletion requires the master password.

During setup, choose Restore a backup to open an encrypted Sesame export in an empty profile. Enter the backup password or recovery kit and choose the file. The first restore needs a filesystem that supports hard links. To save a kit during setup or after a password change, confirm your master password and choose a new text file. Anyone who can read the file can use the kit.

Backups lists local copies and can open a file from another folder. Verify a copy of the current vault before replacing it. Sesame asks for confirmation if the copy is older. Security lets you compare duplicate logins and choose a source for each conflicting field. Merging removes the other logins after saving a revision backup. They do not appear in Trash.

Activity lets you choose how long to keep local records. Shortening that time requires your master password. Security saves the automatic lock and clipboard timeouts on this device. In Data, you can export a filtered diagnostic report or clear the local diagnostics log. Before deleting the local vault, turn off Sync and unlink the device. Deletion includes the backups inside this profile. It leaves external exports alone.

Settings has a Data section for imports and exports. CSV and JSON exports can contain readable passwords. Choose an encrypted backup to keep a protected copy.

## Share a profile with an older version

Only one Sesame app can open a profile at a time. This app and version 0.8.2 take the same lock, so the second one asks you to quit the first. A disk that does not support file locks has no such protection, and there Sesame relies on its check before each save. Versions up to 0.8.1 do not know about the lock. Quit them yourself before you open the same profile here.

Before this app opens a vault that another app saved last, it copies the file to `backups/sesame-before-switch-*.sesame` and compares the copy with the original. If the copy fails, the app stops and leaves the vault alone. It keeps the first copy and the four newest ones.

Both versions keep the theme, timeouts, tray, sort order, shortcut and website icon choices in `desktop-preferences.json`. Version 0.8.2 writes that file from its own settings, so a choice made here does not carry back.

## Native integrations under development

Use a disposable account and fictional vault data. The trial can contact real services. Sync requires the same account and signed update configuration as the desktop app. Settings has controls to link an account, create or join a synced vault, approve a device and compare conflicting copies. Joining replaces the trial items. Save the new recovery kit when Sesame shows it. Automatic Sync runs while the vault list is open and stops at lock.

From the repository root, this command builds the desktop, browser helper and terminal client, then starts the trial with local listeners enabled.

```sh
npm run desktop:lattice:trial
```

With the trial open, use `src-lattice/target/release/sesame-lattice-cli list` in another terminal. Choose an item or allow the list in Sesame, then confirm the request. Settings under Extras shows terminal activity and lets you forget permissions.

The trial stages native messaging manifests in the `browser` folder next to its `profile` folder. On Linux, use the `chromium` folder there as a separate Chromium user data directory. Load the approved Sesame extension in that profile, open Settings and choose Browser in Sesame, then start pairing in the extension. An unpacked extension with a different ID cannot pair. To use a browser profile, open Settings and choose Browser, then choose Register helper for that browser. Registration lets a browser reach the trial helper. Pairing still requires confirmation. Remove the registration here before moving or deleting the trial. If another installation owns the registration, leave it in place and use the separate Chromium profile.

On Linux, Sesame looks for existing Firefox, Chromium, Chrome, Edge, Brave, Helium and Vivaldi profile directories under your home folder. On Windows, the trial offers per-user registration for Chrome, Edge and Firefox.

Sesame registers the tray icon and the quick access shortcut each time it starts, unless you turn off the tray in General. Start at sign-in uses a separate trial startup entry and opens the trial without browser or terminal listeners. Turn it off before moving or deleting the trial executable.

Run `npm run desktop:lattice:test` from the repository root to exercise the host. The Linux profile tests start an isolated session with `dbus-run-session` and `gnome-keyring-daemon`.

## Native controls

Open Quick access from the tray or the global shortcut. On a desktop that gives apps no keys, Settings in the installed app shows the command to bind. The separate picker searches the unlocked vault. Use the arrow keys to select a result and press Enter for its first action. Click the title to open the item. Choose More to see additional actions. An item that needs your password or PIN asks for it in the main window. The picker receives display labels and search results. The main window handles vault secrets and the clipboard.

In General, Website icons lets Sesame contact up to 500 distinct saved sites each time you unlock. Sesame remembers the switch. Clear cache removes the trial icon cache and turns off requests. In Security, you can start or stop a password breach check. That check uses the Have I Been Pwned range service.

On Windows, Security also offers Windows Hello on supported devices. For Auto-type, open a login, choose Auto-type login and enter your master password. Start the countdown only when you can switch to the intended field within four seconds. Sesame types the username, a Tab and the password when both fields are present. Cancel the countdown or press Escape in Sesame to stop.

In Sync, refresh the device list before removing a device or changing keys. Save the new recovery kit when prompted. Use the saved conflict copies to inspect the available restore points before replacing the local vault.

## Package the desktop app

The default build is the preview. A build without the `trial` feature is the app that Sesame releases. It uses the real profile, name, browser helper and startup entry, so never run it next to a vault you care about while testing.

```sh
npm run desktop:lattice:bundle
```

The packages land in `src-lattice/target/bundle`. Linux gets a deb, an rpm and an AppImage. Windows gets an installer that replaces an installed Sesame. Local packages are unsigned.

## Package the trial

From the repository root, run the following command on Linux or Windows with Cargo, Node and tar available.

```sh
npm run desktop:lattice:package
```

Look in `src-lattice/target/packages` for the archive. Extract the entire folder and run `./Sesame-Trial` on Linux or `Sesame-Trial.cmd` on Windows. The launcher starts the trial with the browser and terminal listeners enabled. Local archives are unsigned.

On Windows, with NSIS on the build path, run `npm run desktop:lattice:installer` to prepare a per-user installer for Sesame Native Trial. The installer uses the same isolated trial profile. Remove browser registrations and disable startup before uninstalling. Removing the app leaves the trial vault on disk.

About can check signed version information when `SESAME_NATIVE_UPDATE_FRESHNESS_URL` and the existing freshness key settings are supplied at build time. Windows installation also requires `SESAME_NATIVE_UPDATE_MANIFEST_URL`, the existing updater and release keys, a signed receipt and a matching signed installer. Linux installation requires the same address pointed at `latest-linux.json` and the release candidate key settings. The packaging command does not sign files, publish a feed or enable updates.
