# Security policy

Sesame is an early password manager. It has not had an independent
security audit, and neither has Sesame Sync, the optional feature that copies
an encrypted vault between your devices. If you find a way to read, alter, or leak vault data, we want
to hear about it before anyone else does.

## Reporting a vulnerability

**Do not open a public issue, discussion, or pull request for a security
problem.** A public report reaches attackers before it reaches users who
hold real credentials in a vault.

Use GitHub private vulnerability reporting: open the repository's **Security**
tab and choose **Report a vulnerability**. That path creates a private advisory
that only the maintainers can see.

If you cannot use GitHub, open a request on the [support
page](https://usesesame.app/support) asking for a security contact. Do not put
vulnerability details in that first message. The support intake deliberately
refuses secret-shaped content, and a wider group reads it than reads an
advisory.

### What to include

- What an attacker gains, in one sentence.
- The version, and how you installed it.
- The steps to reproduce it, in order.
- Whether it needs local access, a running desktop app, an unlocked vault, a
  linked website account, or an installed extension.

### What not to include

Never send a real vault, a password-manager export, a real password, a PIN, a
recovery kit, backup codes, TOTP seeds, or an account token. Use fictional data
in every reproduction. If a report can only be demonstrated with real data, say
so and we will work out a safe way to reproduce it.

### What happens next

- We acknowledge within 5 working days.
- We give an assessment and a rough timeline within 10 working days.
- We tell you when a fix ships and credit you in the advisory unless you prefer
  otherwise.

If you have not heard back in that time, send a follow-up.

## Supported versions

Only the current release receives fixes. Update rather than patch an older
build.

## Scope

In scope:

- The desktop vault core (`src-tauri/`): unlock, key derivation, encryption,
  PIN handling, throttling, backups, restore, import, secure deletion,
  inactivity locking, clipboard handling.
- The desktop interface (`src/`) where it can expose or mishandle vault data.
- The native desktop app (`src-lattice/`), which has not replaced the current
  app yet.
- The native-messaging host, local transport, and fill approval path under
  `src-tauri/src/bin/`, `src-tauri/src/adapters/platform/`, and
  `src-tauri/src/browser_fill*.rs`.
- The `sesame` command line tool and its approval path: `src-tauri/src/terminal*.rs`,
  `src-tauri/src/bin/sesame-cli.rs` and the terminal approval in the window.
- The Windows installer's system Path edit: `src-tauri/sesame-platform/src/machine_path.rs`,
  `src-tauri/sesame-platform/src/system_path.rs` and
  `src-tauri/nsis/native-host-uninstall.nsh`.
- Sesame Sync in the desktop app: the signed device list, snapshot headers,
  pairing, key packages, request signatures, and the minimum version check.
  Report server findings in [sesame-server](https://github.com/usesesame/sesame-server).
- The desktop release pipeline: artifact substitution, updater signature
  bypass, installer lifecycle, and rollback behaviour.

Out of scope:

- The browser extension itself, account service, administration portal, and
  public website. Report those in their own repositories. If a finding crosses
  a boundary, report it once and identify both sides.
- Anything documented as not protected against. An attacker who already has
  code execution as the logged-in desktop user, or a compromised operating
  system, is outside the model.
- Optional website icons revealing saved domains to those sites. This is
  documented behaviour of a setting that is off by default.
- Missing hardening with no demonstrated impact: header audits, version
  disclosure, rate limits without a working amplification, and scanner output
  with no exploit path.
- Social engineering of maintainers or beta testers, physical attacks, and
  denial of service through traffic volume.

## Safe harbour

We will not pursue or support legal action against research that:

- stays within the scope above,
- uses only your own accounts and your own test vaults,
- avoids accessing, altering, or retaining anyone else's data,
- avoids degrading the service for other users, and
- gives us reasonable time to ship a fix before public disclosure.

If you are unsure whether something is in bounds, report it and ask. A
good-faith report that turns out to be out of scope is not held against you.

## Known limits

- Sesame keeps a record on this device of the highest revision of your vault
  that it has opened, and it asks you to confirm before it uses an older one,
  including a backup that is older than your vault. A program running as you can
  delete that record, so the warning does not stop someone who can already
  change your files. Restoring a backup onto a device with no vault needs only
  that backup's own master password or recovery kit.
- PIN unlock is a convenience for this device, not a second factor. A program
  running as you can open the device key, and with the vault file it can test
  PINs offline. Each extra PIN digit makes that search ten times longer.
- A lost recovery kit cannot be recovered. Settings issues a new one with the
  master password after a 72-hour wait. These make a new kit at once instead:
  - changing the master password
  - Change vault key, removing a device, joining a synced vault and taking a
    new vault key from another device in Sync, which ask for the master
    password
  - recovery setup while a new vault has not finished it, which the next line
    describes
- While a new vault has not finished recovery setup and holds no items, anyone
  at the unlocked window can have Sesame make a new recovery kit and show it
  without a master password check. The new kit replaces the earlier one, which
  stops working. Setup shows the kit at that point anyway, and Sesame refuses
  once the vault holds anything or setup has finished.
- Sesame asks GitHub for the signed freshness statement when it starts, once
  a day, and once an hour after a check that could not reach it, and Windows
  also asks for the update manifest. GitHub sees the
  IP address and the time of each check. The switch "Check for updates
  automatically" in Settings, About Sesame stops these checks.
- A desktop linked to a Sesame account asks the hosted service for the
  account username, the account email and the Sync plan when it starts and
  each time Settings opens.
  The request carries the desktop link token and nothing from the vault. A
  desktop linked to your own server does not make it.
- Sync is off until a person turns it on in Settings. The screen says that no
  independent review has happened. A service that refuses to answer, and a
  vault with a single device, are outside what Sync claims to prevent.
- Sesame Sync accepts a vault of up to 10 MiB once it is encrypted. A larger
  vault stops syncing and the Sync panel says why. While the vault is
  unlocked, Sync tries again when it changes, when you unlock it and about
  every 30 minutes. Deleted items and earlier versions of items count toward
  the size until they leave the trash or the history. Entries older than 30
  days leave only the next time Sesame changes the trash or keeps an earlier
  version, so they can keep counting until then. A Sync server can also refuse
  a vault when its storage is full.
- A vault that 0.6.0 has opened is format 11 and does not open in 0.5.3 or
  earlier. Sync on Windows stops a device that is below the minimum version
  it reads from the newest release. A Linux build has no update manifest, so
  it never reads that minimum and keeps syncing until the server refuses its
  version.
- Sync device key transfer adds a post-quantum key exchange, ML-KEM-768
  combined with X25519, when the receiving device has a hybrid key. Nobody
  independent has reviewed it, and Sesame is not quantum safe. A vault key
  that was sent to a device before it had a hybrid key stays exposed to anyone
  who recorded that transfer, and so does everything encrypted under that key.
  Changing the vault key protects only what is written afterwards. A device
  that joined before this version keeps its older key until you upgrade it in
  the Sync panel, and the vault key can be changed without removing a device
  once every device has the newer key. Device signatures stay Ed25519, the
  pairing code exchange is unchanged, and the connection to the Sesame service
  uses ordinary TLS. You can allow the older key exchange for one pairing, and
  that pairing then has only the older protection.
- A removed or rotated vault key is kept on the device under the operating
  system's device protection until the change finishes, so an interrupted
  change can be completed. Any program running as you can read it in that
  time, and the same program can already read the vault while it is unlocked.
- Sesame cannot protect an unlocked vault from software that controls your
  computer. Malware running as you, or as an administrator, can read the
  app's memory, drive its window, record your keystrokes, or capture the
  screen while a secret is shown.
- By default, after you unlock, Sesame shows, copies and auto-types a saved
  secret without asking again. It counts those reads, and after 15 in one
  minute or 40 in 15 minutes it asks for your master password before the next
  one. Entering it starts the count again, and so does the next unlock.
  Checking the whole vault for breached passwords counts as one read. Saving a
  password, a 2FA secret or another covered secret counts as one read too. The
  count limits how fast secrets can be read, not how many. Someone at an
  unlocked window who reads more slowly than that is never asked before the
  vault locks. They can also approve browser fills, which neither the count
  nor the setting covers. The setting "Ask for master password before showing
  or copying" makes those reads need a master password check from the last two
  minutes instead, and turning it off needs the master password.
- A master password check covers the next two minutes, and almost any change
  to the vault ends it early, such as saving or deleting an item or the
  last-used time Sesame saves when you copy from an item. Unlocking with your
  master password counts as a check, so someone who takes over the window in
  those two minutes gets what the check protects. Unlocking with a PIN,
  Windows Hello or the recovery kit does not count. These actions need the
  check whether or not the setting is on:
  - exporting a backup, CSV or JSON file, and saving the recovery kit
  - restoring a backup over an open vault
  - requesting a new recovery kit, and getting it after the wait
  - reading a locked note or a secret custom field of any note, and removing
    a note's lock
  - shortening or clearing the Activity list
  - turning on website icons
  - emptying the trash, and deleting a trashed item for good
  - merging duplicate logins, and removing a document attachment
  - restoring a Sync recovery copy, and keeping one version in a Sync conflict
  - importing a file that holds passwords, 2FA secrets or other secrets
  - a hidden value the `sesame` command asks for
- Some actions ask you to type the master password each time, whatever the
  setting and any check before them:
  - deleting the vault from this device
  - turning PIN unlock or Windows Hello on or off
  - getting a new recovery kit after the wait
  - turning off the setting above
  - linking or disconnecting a Sesame account or your own server
  - the Sync actions that add a device, join, reset, leave or forget a vault,
    change or take the vault key, remove a device or clear a fork warning

  Changing the master password asks each time for the recovery kit instead,
  and Settings cannot save the change without one. For a vault with no kit,
  Sesame's native code takes the current master password, which Settings does
  not offer. Removing the PIN asks for the recovery kit as well as the master
  password.
- The secrets the setting covers in the Sesame window and quick access are
  login passwords, backup codes, card numbers and security codes, Wi-Fi
  passwords, SSH keys and passphrases, licence keys, document numbers and
  secret custom fields. Auto-type types only a login's username and password,
  and the setting covers that password. They stay in Sesame's native code
  until you ask, and copying happens there too. Login one-time codes, login
  notes and the text of secure notes you have not locked show without the
  check because the window has to display them. A one-time code also expires
  within a minute or so. Document attachments are not covered either, and
  saving one to a file needs no check. Locked notes are left out of search,
  and a vault that holds a locked note does not open in a Sesame version that
  predates the lock.
- Each save of an existing item adds its previous version to history. Repeated
  saves can push a version out of the 20 most recent without a master password
  check. Sesame keeps an older version if a secret in it has changed or is
  missing from the same field on the current item. The 30-day age limit still
  applies when Sesame prunes history.
- The import preview counts the logins in a file whose website and username
  are already saved. It does not say whether their passwords match, so someone
  with a file of guessed passwords learns nothing from it. Sesame says how
  many exact copies it skipped only after the import, and importing a file
  that holds passwords needs a master password check.
- Saving a login shows whether its password matches another saved login,
  because the window marks reused passwords. Someone at an unlocked window can
  save a login with a guessed password and see whether another login turns
  reused. Each such save counts as one read, so this is limited by the same
  count as showing a password.
- Merging duplicate logins compares any two logins and shows whether their
  passwords, 2FA secrets, backup codes or custom fields differ. Someone at an
  unlocked window can save a login with a guessed value and compare it with
  another login to learn whether the guess is right. Each such save counts as
  one read, so this is limited by the same count as showing a password.
- The browser helper checks the extension ID. Linux requires a recognized
  system browser as its parent. Windows checks the pipe server against
  browser installations in Program Files. Other install locations may
  prevent filling. Setup can check whether Sesame is running and locked
  or open Sesame. Unlock the vault and choose
  Pair browser in Browser settings. Choose Pair with desktop in the
  extension options. Compare all three groups in both windows before you
  approve. An older extension cannot use the vault.
- A paired browser can ask for a fill. Check the site in the Sesame window
  before approving. Anyone who controls your browser profile or can operate
  your desktop can misuse these approvals. Disconnect all in Browser
  settings removes the local list of paired browsers. Restoring an older
  copy of that encrypted file can restore those pairings.
- Any program running as you can run the `sesame` command and ask for an
  item. The approval in the
  Sesame window is the check, and a hidden value also needs the master
  password check described above. When a terminal asks for a hidden value
  while the vault is locked, the window asks for the master password again
  after you unlock, because the unlock alone does not count for that request. When you allow a terminal for five minutes,
  every program started from the shell session you approved in that terminal
  gets what it asks for without a prompt until the five minutes end, and
  hidden values still need the master password check. The allowance skips
  only the routine approval, so the window still asks when several items
  match the name or when a hidden value needs the master password. A new shell
  session in the same terminal is asked again. The allowance also ends when the vault locks and when almost
  anything in the vault changes, such as saving, deleting or starring an item,
  so a terminal you allowed may be asked again before five minutes pass.
- After a terminal request is denied or not answered, Sesame turns terminal
  requests away for 15 seconds without raising the window, and the wait
  doubles with each further one up to 5 minutes. Allowing a request ends it.
  A request for an item or field the vault does not have counts as well once
  you dismiss its notice, except the first one since your last Allow, so a
  typo costs nothing but a run of made-up names stops raising the window. A
  lock while a request waits does not count. The tool exits with 0 when the
  request was answered, 1 for any other failure, 2 for a mistyped command, 3
  when Sesame is not running or closed before it answered, 4 when nobody
  answered in time, 5 when the request was denied, 6 when Sesame locked or the
  vault changed first, 7 when nothing has that name, 8 when Sesame is busy or
  making terminals wait and 9 when Sesame needs an update. `sesame --help`
  lists the same codes.
- The Activity list records every terminal request and how it ended,
  including the ones Sesame turned down without showing them. Repeats within a
  minute share one entry, and a request for a name the vault does not have is
  recorded without the name, because a program chose that text.
- Windows offers no terminal allowance, because Sesame cannot tell one
  terminal from another there, so every request from the `sesame` command
  asks in the window.
- On Windows the installer runs `cli\sesame.exe --add-to-machine-path` after
  copying it and `cli\sesame.exe --remove-from-machine-path` before deleting
  it, to put the cli folder on the system Path and take it off again. Neither
  argument appears in `sesame --help`. In this mode the program changes only
  the `Path` value in the machine environment and never opens the connection
  to the desktop app, so it has no way to reach the vault. It refuses unless
  it runs elevated as the copy installed at Program Files\Sesame\cli, it
  takes no folder from its arguments and refuses any extra argument, and it
  only removes the entry when it finds exactly one copy in the form it adds.
  A person or program without administrator rights that runs it gets a
  refusal and no change. Anyone with administrator rights can already change
  the system Path.
- On Linux the command and browser helper check the desktop executable
  before sending a request. Release builds hide the running desktop from
  inspection, so Sesame starts a child before it opens any vault. The child
  keeps the same executable and closes its file descriptors. Both clients
  check the child's parent and executable against the process answering on
  the socket. If Linux hides this information the connection fails.
- Anything the `sesame` command prints in a terminal can be read by other
  programs running as you, through the terminal's scrollback or a pipe. Use
  `--copy` to keep a value off the screen, and the clipboard is cleared after
  the time set in Settings.
- Email aliases send the API token you paste to app.addy.io or
  app.simplelogin.io, whichever you chose, over HTTPS with no redirects, each
  time you create an alias. The token is kept in the vault, so it syncs to
  your other devices and is inside every backup made while aliases were on.
  Turning aliases off removes it from the vault but not from those copies, so
  revoke the token at the service to stop it working. The service learns the
  site's host name only when you turn that on.
- The Activity list is an encrypted file beside the vault. A program running
  as you can change or delete it, so the list shows what Sesame recorded and
  is not proof that nothing else happened.
- A local program can block or relay browser messages. The extension and
  Sesame authenticate and encrypt vault requests and replies. The helper
  can see the public profile identifier, message sizes and timing.
- Before sending a pairing code or opening a saved connection to a custom
  server, Sesame checks a fresh challenge signed by the server key. Update
  the server first. A recorded reply cannot answer a new challenge. A proxy
  that terminates TLS and forwards live requests can still read the token.
- Changing the master password or getting a new recovery kit cannot reach
  copies made before the change: exported backups, readable exports,
  operating system backups, cloud-synced folders, and data left on an SSD. A
  copy made before a new kit still opens with the old kit.
- Turning off PIN unlock, changing the master password and getting a new
  recovery kit each give the vault a new key, except while Sync is on. Every
  device in a synced vault shares one key, so with Sync on they keep it, and a
  copy of the vault file made before the change still opens later versions
  with the old password or kit, or with the old PIN and this device's key.
  Use Change vault key in Sync to give every device a new key.
- Anyone who can write to the vault folder can put back an older vault file.
  Sesame warns about it only where the revision record described above exists.
- The vault id and revision are inside the vault's encrypted and authenticated
  payload, so nobody can change them without the vault key. The data the
  encryption authenticates outside the payload names only the file format and
  whether setup finished. An older copy of the same vault still opens, as the
  line above says. Only the revision record on this device can tell that the
  copy is older.
- A master password or recovery kit that someone else learns opens any copy
  of your vault file. Keep the recovery kit offline.
- The 72-hour wait for a new recovery kit uses HTTPS time from usesesame.app
  and github.com, so it needs an internet connection. Someone who knows the
  password and keeps access for 72 hours can complete it, and software that
  can add trusted certificates could forge the time. The warning on every
  unlock is the check against both.
- The AppImage sets `GDK_BACKEND=x11`, so on a Wayland desktop its window runs
  through XWayland. Other X11 programs can then observe that window's keyboard
  input and clipboard, which Wayland otherwise isolates. The deb and rpm
  packages do not set this. The setting is kept because the WebKitGTK Wayland
  backend crashed in earlier testing, and it has not been retested on a Wayland
  session.
- The process hardening in Sesame makes the main process non-dumpable and
  refuses to run it with a tracer attached. Linux resets that setting on exec,
  so the WebKit web process that renders decrypted records runs without it.
  Where the system permits a same-user process to attach to that web process,
  that process can read displayed secrets. This waits on the renderer
  isolation work.
- You type the master password and PIN into the Sesame window, which the web
  engine draws. A program that can read that web process can read them as you
  type, as it can read a secret the window shows. Entering them in a native
  prompt would keep them out of the web process. The secrets the window shows
  would still be readable there, and Sesame has no such prompt.
- The native desktop app in `src-lattice/` has not replaced the current app. It
  draws its window in the same process that holds the vault key, so graphics
  drivers and Vulkan layers installed on the computer run inside that process.
  A harmful driver or layer could read the open vault. The current app keeps
  drawing in the separate web process described above.
- The native app wipes the heap memory its own code uses before it gives it
  back, and it drops the text it drew when a secret is hidden, a form or page
  closes, or the vault locks. It cannot wipe memory that belongs to graphics
  drivers and other system libraries. Without a usable graphics card, the pixels
  it shares with Windows or a Wayland desktop to show the window are not wiped
  either, and a minimized window can keep its last picture until it draws again.
- Sesame keeps the vault key and the keys that unwrap it in memory it wipes, and
  it overwrites the stack those keys passed through after each use. It cannot
  wipe copies in processor registers or copies the operating system makes. While
  the vault is open the key is in memory, so a program that can read Sesame's
  memory at that moment can still take it. Passwords you type and the records
  you open can leave copies on the stack.
- On Linux, Sesame asks the kernel to keep the vault key out of swap and crash
  dumps. When the kernel refuses, for example under a low memory lock limit,
  the key stays in ordinary memory that Sesame wipes on lock, and the
  diagnostics log records `key_page_fallback`.
- On Linux the screen lock signal comes from systemd logind or the screen saver
  service. When neither answers, Settings says the vault will not follow the
  screen lock. Sesame looks for the missing sources every 30 seconds. If one of
  them answered earlier and now neither they nor the desktop's idle time
  answer, Sesame locks the vault once the automatic lock delay passes. While
  the desktop still reports idle time, the idle lock covers it instead.
- On Linux the native app follows the screen lock through systemd logind only.
  With no login session to follow, it opens and warns that it will not lock when
  the screen locks or the computer sleeps, and when it cannot tell whether there
  is one, it does not open the vault.
- The AppImage copies its browser helper to
  `~/.local/share/sesame/browser-host` because the mounted image has no stable
  path. Unlike the deb and rpm, that copy sits in a folder your own programs can
  write to, and the app checks the copy by the contents of its executable.
- On a Linux desktop that reports no idle time, the automatic lock counts
  activity in the Sesame window, which the interface reports to the app. Code
  running inside the window can report activity and keep the lock from firing,
  but that code can already read everything the window shows. Where GNOME or
  KDE reports idle time, that time is used and the window reports nothing.
- Website icons are off until you turn them on. Sesame fetches an icon only from
  a public address, accepts only ICO and PNG files of at most 128 KiB, and
  decodes each one in Rust with dimension and memory limits. It re-encodes the
  icon as a fresh PNG and caches only that output, so the web engine never
  parses an image a website chose.
- Windows installers and updates carry no Authenticode signature, so Windows
  SmartScreen can warn before the first run. The proof that a download came
  from this repository's release workflow is its Sigstore signature, and the
  releases page at usesesame.app/releases explains how to check it. The
  updater also checks each update's own signature before it installs it.
- Sesame has one maintainer, who is the single code owner of every path in
  this repository. No second person approves a change before it merges.
