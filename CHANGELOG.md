# Changelog

Every released version has a section here. The release workflow reads the
section matching the tag and puts it at the top of the GitHub release, so a
release cannot be published without saying what changed in it.

## 0.10.0

**Sesame can keep your passkeys.**

### Before you update

Update Sesame on every device you sync before you save your first passkey. Sesame
0.9.1 and older can't open a vault with a passkey in it, so those devices stop
getting your changes until you update them.

### What's new

- **Create passkeys and sign in with them in your browser.** Sesame asks you
  each time and saves the passkey with the login you choose. This needs version
  0.7.0 of the browser extension, with **Use Sesame for passkeys** turned on in
  its settings.
- **See your passkeys on the login they belong to.** Backups and Sync carry them
  too.
- **Your browser still handles the rest.** When you choose **Not now** or Sesame
  is closed, your browser takes over, so its own passkeys and your security keys
  keep working.

### Fixed

- **Passphrases are much harder to guess.** In 0.9.0 and 0.9.1 the Generator
  page picked words from a list of 128. It now uses the full list of 7,776.
  Replace any passphrase you made on that page in those versions, starting with
  your master password if you made it there.

### Good to know

- Sesame can't import passkeys from another password manager yet, so keep the
  old one until you have made new passkeys.
- To remove a passkey, you have to delete the login that holds it.
- A CSV export leaves passkeys out.

## 0.9.1

**Your tray is back, copying works on Windows again, and quick access looks
amazing!**

### What's new

- **Quick access floats now!** It's a clean panel over whatever you're doing,
  with no window around it. Press Esc or click beside it and it's gone!
- **Copy and carry on!** Pick a login and the app you were in stays in front.
  If your Linux desktop doesn't allow that, Sesame steps forward for a moment.
- **Ctrl+Alt+S works on current Hyprland!** Sesame sets it up by itself, and
  you can pick other keys in Settings. If your desktop gives apps no keys,
  Settings shows the command to bind.

### Fixed

- **Copying a password works on Windows!** In 0.9.0 it could get lost on the
  way to the clipboard.
- **Sesame's own icon is back in the Windows tray!** It returns by itself when
  the taskbar restarts, too. If you don't see it, look behind the arrow next to
  the clock and drag it out once.
- **The tray menu works in Waybar!** It used to open as an empty box.
- **Closing the window works on Hyprland!** Sesame steps into the tray and keeps
  running. If your desktop has no tray, closing quits it.
- **Set the same shortcut twice?** No more error!

## 0.9.0

**Sesame goes native!**

This is the big one! We rebuilt every screen of Sesame as a real native app for
Windows and Linux. The web browser engine inside is gone, and there's a brand
new look from top to bottom!

And the best part? Your vault and paired browsers come right along! Your
settings do too if you update from 0.8.2.

### What's new

- **A brand new look!** Every page, dialog and menu is fresh, in light and dark.
- **Make Home yours!** Choose **Customise**, then move sections around, resize
  them or hide the ones you don't need.
- **Lock up with Ctrl+L, even with a dialog open!** Only a new recovery kit on
  your screen holds it back, so you can save it first.
- **You'll know it worked!** Save or copy something and Sesame tells you right
  away.

### Linux, this one's for you!

- **The AppImage is over 6 times smaller!** It went from 92 MB to just 15 MB.
- **Hello, Wayland!** Sesame runs on it directly, and the window buttons sit
  where your desktop puts them.
- **Locking happens right away, even without a system wallet!** It used to take
  up to 40 seconds.

### Windows gets some love too!

- **Goodbye, WebView2!** Sesame doesn't need it anymore.
- **Updates leave your other apps alone!** Sesame closes only itself now. If
  another program is holding on to its file, the update stops and the version
  you have stays put.

### Before you jump in

- Sesame saves a copy of your vault in your backups folder before the new app
  opens it for the first time.
- Still on 0.8.1 or older? Most of your settings start fresh, so check your lock
  and clipboard times after you update. To keep them all, install 0.8.2 and open
  it once first.
- Want to go back? 0.8.2 can still open your vault. Most settings you change in
  0.9.0 stay behind.
- The quick access shortcut now needs Ctrl, Alt or the Windows key with a letter,
  a digit or F1 to F12. If yours uses something else, pick a new one in Settings.
  Type function keys out, like Ctrl+Alt+F9.
- On Linux, that shortcut also needs a desktop that offers global shortcuts to
  apps, such as KDE Plasma. On others, open quick access from the tray.

We can't wait to hear what you think! [Tell us what you love and what we should
fix](https://github.com/usesesame/sesame-desktop/issues).

## 0.8.2

### Before you update

If you use Sync, update Sesame on all your devices.

When a device leaves Sync, or if one already has, Sesame may ask you to take a
new vault key on each of the others. They stop syncing until you do. You need
your master password for this. On each device:

- Save the new recovery kit it shows you. Each device gets a different kit.
- Keep the old kit if you have older backups. It still opens those, but no
  longer opens the vault on that device.
- Set up your PIN or Windows Hello again if you use them.

### Sync

- Once your devices are updated, a device that leaves Sync can't read anything
  you save afterwards.
- A device that joins Sync refuses a copy of your vault from before the last
  key change.
- A slow upload no longer undoes a newer Sync change.

### Protecting your vault

- If another program changes your vault while Sesame is open, Sesame won't save
  over it. Lock and unlock Sesame, then make your edit again.
- Sesame clears the extra copies of your vault key it makes while opening or
  saving your vault. The key itself stays in memory until you lock.
- Sesame may ask for your password before it saves your recovery kit to a file.
- When you import logins, the preview no longer shows whether their passwords
  match the ones you already saved.

### Everyday use

- One damaged website icon no longer stops the others from loading.
- If a browser pairing request expires or you decline it, you can choose
  **Pair browser** again right away.
- When you add a login during setup, Sesame waits until you finish before it
  asks about Sync.
- Your theme, auto-lock, clipboard time and other preferences are now saved with
  your Sesame profile, so future versions can keep them.
- Update messages are shorter. Choose **What's new** to see the changes, or
  **Releases** when Sesame can't install the update itself.

### Windows

- Auto-type refuses a username or password that contains a hidden key press,
  such as Enter, and tells you why.
- The installer keeps its helper files where only administrators can change
  them. So does the uninstaller when you start it from Windows Settings, and
  its last file disappears when you restart Windows.

### Linux

- The AppImage includes WebKitGTK 2.54.4, which has security fixes. If you
  installed the deb or rpm, Sesame warns you when your system has an older one.

## 0.8.1

- Choose **Needs attention** in the vault filter to see logins marked for review.
  The warning fades in on hover or keyboard focus without moving the favourite button.
- Press **Ctrl+F** to search within your filters or **Ctrl+K** to search all
  items, even when the search field already has focus.
- The sidebar shows the auto-lock delay beside the lock action. You can find
  the version and update status in Settings under About Sesame.
- Choose Light, System or Dark with the arrow keys in Settings.

### Browser fill

Update the paired browser extension to 0.5.3 to open Sesame from a sign-in
page and continue after unlocking. Check the site in Sesame before approving
the fill. This also works with desktop 0.8.0.

If you run your own Sesame server and are upgrading from before 0.8.0,
update the server to 0.7.5 or later first. Pair each browser profile in Settings
under Browser.

## 0.8.0

### Before you update

- If you run your own Sesame server, update it to 0.7.5 or later first.
  The desktop now asks the server to sign a fresh challenge before sending
  credentials. Older servers cannot answer it.
- Update the Sesame browser extension to 0.5.0 or 0.5.1. Older extensions
  cannot fill or save with this desktop. Pair each browser profile once.

### Pair your browser

1. Unlock Sesame, open Settings, choose Browser and select **Pair browser**.
2. Within two minutes, open the extension options and choose **Pair with desktop**.
3. Compare all three groups of characters in both windows. If they match,
   approve in Sesame and choose **Codes match** in the extension. If they
   differ, cancel.

Sesame and the paired extension now encrypt vault requests and replies.
Use **Disconnect all** in Browser settings to remove all paired profiles.

### Finding your items

- The vault opens on an overview. In a wide window you can switch between
  a grid and a list. Select an item to see its details beside the list.
- The welcome and unlock screens have a new opening animation that respects
  reduced motion. The sidebar, menus and tools have a new layout.
- Account settings now show your username when available.

### Protecting your vault

- Saving and filling use the same website address rules. Opening a saved
  website drops the query and fragment from its address.
- Edits that leave secrets unchanged no longer crowd older passwords out
  of item history. The 30-day history limit still applies.
- More vault actions share the same limit on master password attempts.
  A device you removed no longer counts toward confirming a synced vault.
- Activity groups repeated actions and shows their count. After a successful
  local backup, wait one minute before creating another.

## 0.7.1

### Before you update

- Sync on Windows now needs 0.7.0 or later on every device. A Windows device
  on 0.6.0 stops syncing until you update it. A Linux build does not read
  this minimum.

### Showing and copying

- After you unlock, Sesame shows, copies, auto-types and copies from quick
  access without asking for the master password again. After 15 reads in
  one minute or 40 in 15 minutes it asks before the next one.
- Security settings has Ask for master password before showing or copying,
  which brings back the master password check from the last two minutes for
  those reads. Turning it off asks for the master password.
- Checking the whole vault for breached passwords counts as one read. A Sync
  download, restoring a backup or joining a synced vault stops a running
  check.
- Saving a new password, 2FA secret, backup code or hidden field counts as
  one read. Importing a file that holds secrets asks for the master password
  from the last two minutes.
- Search no longer matches document numbers.

### Deleting for good

- Emptying the trash, deleting a trashed item for good, merging duplicate
  logins and removing a document attachment ask for the master password from
  the last two minutes. So do restoring a Sync recovery copy and keeping one
  side of a Sync conflict.

### Sync

- Every Sync action checks the vault key against the verified device list,
  so a server cannot get a device that still holds an older key to upload,
  approve a device or apply a download.
- When two devices have different histories, Sync stays paused, also after
  a restart, until you choose Check again and enter the master password.
- After the vault key changes, nothing uploads under the new key until you
  have saved the new recovery kit, and closing the kit asks you to confirm.
- Rare checks, recovery copies, changing the vault key and turning Sync off
  are under Troubleshooting and recovery.

### Everyday use

- An imported login that matches a saved one except for custom fields, extra
  website addresses or email is imported instead of skipped as a duplicate.
- Settings, onboarding and Sync use shorter text.
- Sesame matches sites with a newer public suffix list.

## 0.7.0

### Before you update

- Sync stops on every device that synced on 0.6.0 until you set it up again.
  0.7.0 seals the Sync device keys under the vault key, so a program running
  as you cannot read them while Sesame is locked, and it cannot reuse the
  keys 0.6.0 wrote. Let every device finish syncing on 0.6.0 and then update
  all of them. On the device with the newest vault, open Sync and choose Set
  Sync up again, which deletes the old synced copy on the server, and then
  set Sync up on that device. On each other device, choose Turn Sync off
  here and add it again with a code.
- The vault stays at format 11, so 0.6.0 still opens a vault that 0.7.0 has
  used. Sync does not work on a device that goes back to 0.6.0, because
  0.6.0 cannot read the device keys 0.7.0 wrote.
- Waiting for unlock and choosing an email when you create a login from the
  browser need browser extension 0.4.0. Everything else works with
  extension 0.3.1, including the native approval dialog.
- The Windows release no longer carries verify-sesame-release.ps1. The
  steps to check a download and the expected signer are on usesesame.app.

### Approvals

- Browser fill, save, change and create requests and command line requests
  are confirmed in a native system dialog, which adds one click to each
  approval. The dialog names the item and the site, keeps its confirm button
  unavailable for its first 700 ms, has Cancel as the default, and closes
  when the request ends. The window can no longer approve a request by
  itself.
- Closing that dialog leaves the browser or command line request waiting in
  the window, so you can approve it again, and the third closed dialog for
  one request declines it. On Linux the dialog no longer blocks clicks in
  the main window.
- The replace and one-time code prompts for the browser say when the login
  was saved for another address on the same site, as the fill and change
  prompts already did.
- Setting or removing a PIN and turning Windows Hello on or off ask for the
  master password. Removing a PIN also asks for the recovery kit and gives
  the vault a new key, so the old PIN no longer opens later versions of the
  vault. A copy made before then still opens with the old PIN on this
  device. With Sync on, the vault keeps its key and only the PIN is removed.
- Adding a Sync device asks for the master password and a native
  confirmation that names the new device.

### Sync

- Turning Sync on uploads the vault right away. Sync setup is shown as
  steps, and a Sync failure is named from the server's reason.
- A download saves a recovery copy first. The warning about two different
  histories shows only when Sesame has proof that they disagree.
- Resetting Sync, turning it off on a device, and linking or disconnecting
  the desktop from an account or a server ask for the master password.
- Changing the master password keeps the vault key while Sync is on, and
  Sesame offers Change vault key in the same step so every device gets a new
  key. A new recovery kit also keeps the key and points you to Change vault
  key in Sync.
- After you link or pair the desktop, Settings says whether Sync is open on
  that server or service.

### Settings

- Settings is a list of sections. Account shows the linked email and the
  Sync plan, with Update payment when a payment failed. About Sesame shows
  the version and Check now.
- You can review a diagnostics report before you send it.

### Updates

- Sesame checks GitHub for a new version when it starts, once a day, and
  once an hour after a check that could not get through. The check carries
  no account or vault details, and you can turn it off under About Sesame.
- On Windows, Sesame offers and installs an update only after it checks the
  signed daily statement of the newest version. It refuses when the newest
  statement it has is more than 30 days old or more than a day ahead of the
  computer's clock, or when the statement names a newer version than the
  one offered. An update that a newer release replaced more than 30 days
  ago can no longer be offered as if it were current.
- On Windows, Sesame writes the installer itself, holds it with a handle
  that refuses writers while it checks the bytes against the signed receipt,
  and starts it while that handle stays open, so another program cannot swap
  the file first. The Windows release is built from the locked dependencies.

### Linux

- The AppImage carries WebKitGTK 2.54.3, built from the signed upstream
  source, in place of Ubuntu's 2.52.6.
- The deb and rpm use the system's WebKitGTK. When it is older than 2.54.3,
  Sesame warns after unlock and Security settings has a Web engine row that
  says to update the system or use the AppImage.

### Browser

- A browser request that needs an unlocked vault brings Sesame forward and
  waits up to 60 seconds for you to unlock, and the unlock screen names the
  site that is waiting.
- Creating a login from the browser lets you pick a saved email address or
  type a username, and the new login returns to the page with its password.

### Trash

- A deleted item can be deleted for good from Trash, and Empty trash removes
  every item Trash showed you. Both ask first, and the item's saved versions
  leave the vault with it. Copies made before then can still hold it, such
  as your backups, the copies Sesame keeps before an import or merge, the
  Sync recovery copies on each device, older versions on the sync server,
  and the previous copy on your other synced devices.
- Each Trash row shows the item's kind icon.

### Everyday use

- The breach check in Checkup works again. Since 0.3.0 Sesame refused the
  service's answers as too large, so every password showed as could not be
  checked.
- Ctrl E edits the selected item of any kind, and Ctrl C copies the first
  hidden field of a selected item that is not a login.
- The button beside an item shows a pencil, because it opens the editor.
- Quick access says when it could not read the vault and offers Try again,
  instead of saying Sesame is not set up or that the vault is locked.
- When the tray icon cannot be shown, closing the window quits Sesame and
  the window says so, instead of hiding Sesame with no icon to bring it back.
  A quick access shortcut that failed at start is reported where the desktop
  supports global shortcuts, and Sesame tries it again.
- Document files are saved through a native dialog, so their bytes never
  pass through the window.
- The CSV export quotes text that a spreadsheet would run as a formula.
- Windows Hello ignores key names that Sesame did not create.

## 0.6.0

### Before you update

- 0.6.0 moves the vault to format 11, and 0.5.3 cannot open a format 11
  vault. The first time 0.6.0 unlocks an older vault it keeps one untouched
  copy of it in the backups folder beside the vault, which is
  ~/.local/share/app.usesesame.desktop/backups on Linux and
  %LOCALAPPDATA%\app.usesesame.desktop\backups on Windows. Its name starts
  with sesame-before-upgrade.
- To go back to 0.5.3, close Sesame, move vault.sesame out of that folder,
  start 0.5.3 and restore the copy from the welcome screen with the master
  password you had before the upgrade. Anything saved after the upgrade is
  lost. Changing the master password removes the local backups, this copy
  included, so keep it somewhere else first if you might go back.
- Update every synced device to 0.6.0. On Windows a device on 0.5 stops
  syncing with a message to update once it learns the new minimum, which it
  checks at most once an hour. A device on Linux never learns it, so update
  it yourself. Until a device on 0.5 is updated, it refuses a snapshot that
  holds anything 0.5 cannot read, such as a custom field, a filling rule, a
  never-save site or an alias token, and it leaves its own vault as it was.
  It reports this as a connection problem, and changes made on it stay on
  that device until it is updated.

### Logins

- A login can hold its own named fields. A hidden field is only revealed or
  copied after the master password check, and history, Trash, merges and
  both exports carry the fields. Extra fields from imports and from older
  vaults now show as custom fields.
- Each login has a browser filling rule: this address only, the whole site,
  or never fill. A whole-site login matches another host with the same
  scheme, port and registrable domain, so tenants of a shared domain such as
  github.io stay apart, and the approval says when a login matched by site.
  Whole-site filling needs extension 0.3.0 or newer, and an older extension
  keeps filling exact matches only.
- The save prompt has "Never for this site", and Settings lists those sites
  so they can be removed.

### Browser

- A password changed or generated from the browser is made by Sesame after
  you approve, saved to the login and then handed to the browser. The old
  password stays in history, and a notice waits until you keep the new
  password or go back. This needs extension 0.3.0 or newer.
- Going back is offered only for the change the login still holds, and the
  notices survive a master password change and a crash.
- A browser approval waits while you answer another dialog, set up a
  vault or read the Sync notice, instead of opening over it. Before, a
  request that came in during setup or behind a dialog was declined for you.
  An approval ignores clicks until it has been on screen for a moment.
- The browser helper registers for Brave and Vivaldi on Linux.

### Email aliases

- Settings has a new Extras tab with email aliases, which stay off until you
  pick addy.io or SimpleLogin and paste an API token from your account
  there. The login editor then has a Create alias action that asks the
  service for a new forwarding address and offers it for the email field.
- The token is kept in your vault and syncs with it. Turning aliases off
  removes it from the vault, but older backups and synced versions keep it,
  so revoke it at the service to stop it working.
- The service is told which site an alias is for only if you turn that on,
  and then only the site's host name.
- If the connection ends before the service answers, Sesame says an alias
  may have been made, because it cannot tell.

### Command line

- sesame list, sesame get and sesame totp let a terminal ask the running app
  for an item. Nothing leaves until you allow it in the Sesame window, a
  hidden value also asks for your master password, and --copy has Sesame
  copy the value so it never reaches the terminal.
- On Linux you can allow one terminal for five minutes. The allowance ends
  when the vault locks and when almost anything in the vault changes, and
  Settings lists the allowed terminals under Extras. On Windows every
  request asks.
- Anything printed in a terminal can be read by other programs running as
  you. On Linux the tool only checks that the app it reaches runs as you, so
  a fake app run as you could learn what you typed and print made-up values.
- The AppImage does not put sesame on your path, so use an alias to the
  AppImage file.
- The Windows installer puts sesame on the system Path and the uninstaller
  takes it off again, leaving every other entry as it was. If adding the
  folder would make the Path too long for Command Prompt to find commands,
  the installer leaves the Path alone and says so.
- A request from a terminal waits behind a dialog you are already answering
  instead of covering it.
- In a terminal, sesame list prints a heading row that names the columns.
  Output sent to a pipe stays as tab separated rows with no heading.
- Activity records a terminal request that was denied, timed out or stopped
  by a lock, next to the ones that were allowed.

### Settings

- Settings has six tabs: General, Security, Browser, Sync, Extras and Data.
  The browser extension and the sites Sesame never saves are under Browser,
  and the account, Sync and your own server are under Sync.

### Activity

- A new Activity view lists every fill, copy, reveal and export, each item
  shows its recent use, and the fill approval says how often a login was
  filled on that site and whether you denied it recently.
- The list is an encrypted file beside the vault that stays on the device.
  Another program running as the same user can still change or delete it,
  and the view says so.
- How long activity is kept and clearing it are set on the Activity page
  instead of in Settings. Shortening how long activity is kept asks for the
  master password and leaves an entry.
- Copied one-time codes and email alias requests are listed too.
- An entry written by a newer version of Sesame is kept and shown as one
  plain line, so going back a version does not make the list look damaged.

### Sync

- Copying or filling a password no longer uploads the whole vault. Sync
  ignores the last used times when it decides whether the vault changed, so
  two devices that each only used a password no longer raise a conflict.
- A busy server, a rate limit and a vault over the size limit are each
  explained and retried where that helps. They used to read as the server
  being unreachable. Turning Sync on refuses a vault that is too large
  before anything is created on the server.
- A device that unlocked for the first time after updating while a Sync run
  was in flight kept its old Sync state. The run now upgrades it first.
- Sesame now compares its real version with the minimum a server asks for.
  Earlier versions compared a fixed 0.1.0, so a server that raises its
  minimum above 0.1.0 stops every version before 0.6.0 from syncing and
  linking, with a message to update. A minimum that is not a version number
  now refuses Sync instead of being ignored.
- When Sync has stopped on a conflict the title bar says it needs attention.
  It used to say the changes were not synced yet.

### Everyday use

- Fields, chips, badges and notices are filled shapes with larger corners
  where they had thin outlines, and the dark theme sets its background,
  cards and fields further apart.
- The item list sorts once per change instead of on every redraw.
- In a short window the sidebar no longer slides Settings over Lock vault.
  It tightens its rows and scrolls when it still cannot fit.
- Unlocking no longer freezes the window while the master password is
  checked, and locking during that check keeps the vault locked.
- Import and merge backups keep the newest five.
- On Windows, uninstalling or reinstalling straight after an install could
  fail or leave sesame.exe behind, because Windows Explorer still had the
  file open to read its icon. The installer now waits for Explorer, and an
  uninstall that cannot remove a program file keeps its entry in Windows
  so it can be run again.
- A name, address or folder that hides a text direction character can no
  longer show a file name or a host backwards. Sesame shows the hidden
  character as a question mark, and a revealed password is still shown
  exactly, with a line saying when it holds a character you cannot see.

## 0.5.3

### Everyday use

- Deleting a login from its editor asks inside the editor, so choosing Keep
  editing keeps any unsaved changes.
- Every delete notice has an Undo button that brings the item back from
  Trash, and the notices and delete dialogs say that Trash keeps items for
  30 days.
- A password shown in the login editor is hidden again after 30 seconds,
  unless the cursor is still in the password field.
- Error messages appear above open dialogs instead of behind them.
- Buttons that show only an icon have a tooltip with their name.

### Sync

- If a device lost the server's answer while adopting a new vault key, a
  retry now finishes the adoption and shows the new recovery kit. Before, the
  retry was refused and the kit was never shown.
- A checkpoint save that finished after Sync was turned off could bring the
  Sync state back. It now refuses and removes what it wrote.
- Replacing the vault key on a device with no local changes now uploads the
  vault under the new key, so other devices can read it.
- Going back to 0.5.2 in the middle of an interrupted key adoption is not
  supported, because 0.5.2 cannot read the record that 0.5.3 writes for it.

### Unlock

- Unlocking with the recovery kit resets the PIN attempt count, as the PIN
  error message already said it would.
- The approval Sesame records after an unlock is tied to that unlock, so a
  lock at the same moment can no longer carry it over to the next session.
- A recovery kit replacement is refused if the vault was locked while Sesame
  waited for the server.

## 0.5.2

### Security

- Website icons are decoded by Sesame itself, which checks their size and
  dimensions and writes a fresh PNG, so the web engine only ever reads an
  image Sesame made. Icons are accepted as PNG or ICO. JPEG icons are no
  longer shown, and icons cached by an older version are kept only if they
  pass the same checks.
- If the process that draws a Sesame window stops unexpectedly, Sesame locks
  the vault and shows the lock screen again.
- On Linux the web engine no longer offers WebGL, Web Audio, media playback,
  WebRTC or windows opened by a script, and it refuses every permission
  request. Sesame's own pages use none of them.
- Both windows refuse downloads. A document attachment is saved through the
  system save dialog, and the file comes from the vault instead of the page.
- The quick access window keeps its web data apart from the main window. On
  Linux it gets its own network process, and on Windows its own WebView2
  profile.
- Linux release builds no longer write core dumps, including from the web
  engine's own processes, so a crash cannot leave page memory on disk.
- On Windows the webview refuses permission requests, keeps password saving
  off and ignores four more `WEBVIEW2_*` environment variables that could
  point it at another runtime or profile.

### Linux packaging

- The AppImage no longer carries 21 packages that Sesame never used, among
  them the print stack, the TIFF image loader and network and proxy
  libraries.

## 0.5.1

This version also carries everything listed under 0.5.0, which was never published.

### Sync

- A device shows what another device changed as soon as Sync applies it. The
  Vault screen used to stay as it was until the vault was locked and unlocked.
- Two devices no longer write new versions in turns while nobody is editing.
  Sesame now records the vault as it stands after it applies a change from
  another device, so it no longer takes that change for an edit of its own.
  This also stops a false message that two devices changed the vault after a
  device takes the new vault key.
- A device that is waiting for the new vault key now says that it needs the
  key. It used to say that it could not reach Sesame Sync.
- Adding a device shows that a code is being made, instead of saying that
  pairing could not start.
- After the vault key changes, a device still shows the names of other devices
  that it had read before. Sesame keeps those names on the device. A name it
  never read still shows as a device.

### Logins

- The new login form helps with what you already have. Typing a website fills
  the login name when you have not typed one, says if you already have logins
  for that site, offers the folder those logins are in, and lists tags you have
  used. Each offer is one click and nothing is filled in without it, apart from
  the name.
- The user name and email lists put values from the same site first, then the
  ones used on the most logins, then the most recent. The lists still hold at
  most eight values and are read only when you focus the field.

### Quick access

- The quick access window no longer closes the moment focus slips away. It
  waits a little over a second for focus to come back, and up to eight seconds
  while the pointer is still over it, so a window manager that follows the
  pointer or a small mouse movement does not close it. It still closes once
  focus has really gone, so decrypted titles do not stay on screen unattended.
- A pointer that rests over the results no longer takes the selection from the
  keyboard, and the arrow keys scroll the selected result into view.

### Consistency and feedback

- Escape and a click on the backdrop no longer close the Sync set up and
  conflict dialogs while they are working, which matches their disabled buttons.
- Errors in the backup check use the same style as every other form error. They
  had a style name that nothing defined.
- The change master password dialog uses one name for the password in its
  labels and its button, and the field hints use straight quotes.
- Exporting a backup with your master password now refreshes the recovery
  health afterwards, and the backup buttons are off while one is running.
- Cancelling a breach check that could not be cancelled says so, and quick
  access says when it could not copy or open an item.

### Everyday use

- Ctrl+C copies the text you have selected. It copies the password of the open
  login only when no text is selected.
- Saving an edit to a login keeps your search and filters. A new login, or an
  edit that moves a login to another folder, still shows the login in its
  folder.
- Locking the vault clears the search and filters, so the next unlock starts
  from the whole vault.
- Search accepts several words in any order and ignores accents, so "work
  northwind" and "cafe" find "Café Northwind" in the Work folder.
- Escape inside an open list, such as the sort order, closes only the list and
  not the dialog around it. The list button now says its current value, and
  Settings lists the slash key that opens search.
- A notice stays on screen while the pointer or keyboard focus is on it.
- The reason the vault locked now shows on the unlock screen, where it used to
  disappear before anyone could read it.
- Opening a saved site that Sesame refuses to open now shows an error, and the
  login is not counted as used.

### Browser

- Settings says when another Sesame on the same computer already serves the
  browser extension. The first Sesame to start keeps the connection, as it did
  before, and a later one now says why the extension does not reach it.

### Settings

- The Sync part of the Connections tab is arranged as Sesame Sync, Devices and
  Vault key, and the Devices list now includes this device.
- A dialog that replaces another one, such as the login editor handing over to
  the delete confirmation, no longer fades the dimmed background out and back
  in.
- The Sync panel says when Sesame checks the minimum Sync version, instead of
  only saying that it has not.
- A dialog is now moved into place before it is shown, so its entrance plays
  once from where it ends up. A dialog that was created closed and opened later
  was never moved at all.

## 0.5.0

### Notes

- A secure note can be locked with your master password. A locked note keeps its
  text out of the window until the master password check passes, and it is left
  out of search. Unlocking Sesame with your master password counts as that
  check for two minutes. A vault that holds a locked note does not open in an
  older Sesame, so update every device before you lock a note.

### Sync

- Sync needs 0.5.0 or later. Older versions stop syncing and are asked to
  update, because they cannot read a vault that holds a locked note or a
  hybrid key package.
- Moving the vault key to a new device now adds a post-quantum key exchange,
  ML-KEM-768 combined with X25519 as the X-Wing draft describes. A device with
  a hybrid key receives a hybrid package, and a device with an older key still
  gets the older one. Once any current device in a vault has a hybrid key,
  Sesame refuses a new device that offers only the older key unless you allow
  it for that pairing. Nobody independent has reviewed this exchange, and it
  does not make Sesame quantum safe. Update a self-hosted server first, because
  a server from before this version rejects the new key, and Sesame says so
  instead of failing without a reason.
- The Sync panel shows which devices still have the older key. A device can
  replace its older key from the panel, and once every device has the newer key
  you can change the vault key without removing a device. A change protects only
  what is written afterwards. It does not protect a transfer that was recorded
  earlier or the data encrypted under the earlier key.
- Removing a device or changing the vault key shows the new recovery kit first
  and waits until you confirm it is saved. If Sesame stops in the middle, the
  change is finished the next time you open Sync, with the same kit, and Sync
  does not upload or download until it is.
- Setting up Sync no longer replaces a device key file that a newer Sesame
  wrote.
- Sync now reports what happened. A stop clears once you fix its cause, a run
  that gave up or paused because the vault is locked says so instead of showing
  as synced, and failed runs back off and try again when the network returns.
- Sync state survives a crash while it is being saved, and an upload that
  reached the service but lost its answer is picked up on the next run and no
  longer shows as a conflict.
- A Sync version file that exists but cannot be read now refuses Sync until the
  next update check repairs it. The Sync panel shows when Sesame last checked
  the minimum Sync version.

### Vault

- Sesame keeps a record on this device of the highest vault revision it has
  opened and asks you to confirm before it uses an older vault. Restoring a
  backup that is older than your vault stops first, names both revisions and
  asks for a second confirmation.
- New vaults and a changed master password derive their key with Argon2id at
  128 MiB and 3 passes. Existing vaults keep their settings until you change
  the master password.
- The refusal for a weak master password no longer names a length that the
  check does not enforce.
- The Export and deletion screen has a complete export. It writes one JSON file
  with every item in the vault, including documents with their attachments,
  custom records, folders and trash, and it needs your master password. The
  file is not encrypted, and revision history is left out. The format is
  described in `EXPORT-FORMAT.md`.

### Security

- Sesame checks a signed statement that names the newest release. The update
  screen says when a newer release exists that the update information on this
  device does not list, and when Sesame has not confirmed in the last 30 days
  that no update is waiting. The statement is signed with a key whose public
  half is built into the app. During the 30 days after the last confirmation,
  the check cannot show that someone is holding back an update.
- The main and quick access windows are built in code and refuse to open new
  windows.
- Website icons accept only ICO, PNG and JPEG files. WebP and GIF are no longer
  accepted, because their decoders have the longest record of flaws. The web
  engine still decodes the icon a website sends, and the known limits say so.
- The known limits now say that a program running as you can delete the
  revision record, and that any program running as you can start the browser
  helper and ask for a fill, with the approval prompt as the only check.

## 0.4.3

### Browser

- Browser fill works again from installed Linux builds. Release builds hid the
  app and the browser helper from each other, so the helper refused every
  connection. The helper now leaves its own executable readable so the app can
  check it, and it trusts the Sesame process of yours that owns the private
  socket. The app still hides its memory from other programs.
- The AppImage now sets up browser fill. It copies its browser helper to
  `~/.local/share/sesame/browser-host` and registers that copy, and the app
  checks the copy by the contents of its executable.
- Sesame registers its browser helper for Helium as well as Chrome, Chromium
  and Edge on Linux.

### Linux packaging

- The AppImage uses your system's GLib instead of bundling its own, so GLib
  security fixes reach it through normal system updates. It needs GLib 2.80
  or newer.
- The AppImage no longer bundles the GnuTLS and proxy modules from
  glib-networking, which nothing in Sesame used.

### Settings

- The Connections tab shows the server connection once instead of twice.

## 0.4.1

### Sync

- Sync is off until you turn it on. When you do, your vault syncs between your
  devices through a server you run. A new device joins with a one-time code
  from a device that already syncs, edits sync on their own, and the vault bar
  shows the sync status. A join that was interrupted resumes with its saved
  approval.
- A desktop notices when a server offers an older copy than the one it already
  applied, or a second history that does not match its own. The setup screen
  explains the backup you need if every approved device is lost.
- Sync has not had an independent security review, and the hosted Sesame
  service does not offer it yet.

### Your own server

- Settings can pair the desktop with a server you run. Sesame shows the
  server's key fingerprint before it sends any code, and it refuses the server
  later if that key changes.
- Pairing checks the device key store before it redeems a code.


### Lock and release

- Quick access asks for your master password before it copies a login or
  Wi-Fi password, a card number or security code, a licence key, or an SSH
  private key, and the copy runs in native code. When the check is missing it
  points you to Sesame, and one check covers the next two minutes. Usernames,
  expiry dates, public keys and one-time codes still copy without it.
- Card numbers and security codes, Wi-Fi passwords, SSH private keys and
  passphrases, licence keys, document numbers, secret custom fields, secret
  legacy values and login backup codes stay in Sesame's native code when you
  open an item. Showing or copying one asks for your master password. Copying
  a login password, backup codes or any of these runs in native code, so the
  value never passes through the window, and neither does the login breach
  check. The editors open with those fields blank and keep the saved value
  unless you type a new one or choose Remove it, so editing an item no longer
  needs the master password. Login one-time codes, secure note contents and
  notes still show without the check.
- The vault locks on every check that reports a locked screen, not only when
  the screen first locks, so a vault unlocked or started behind a locked
  screen closes. On Linux, Sesame looks for missing screen lock and idle
  sources again every 30 seconds, and locks once the automatic-lock delay has
  passed with every source silent after one had answered. Settings says so
  when the desktop reports no screen lock source.
- On Linux the diagnostics log records `key_page_fallback` when the system
  refuses to lock the vault key into memory and Sesame keeps it in wiped
  ordinary memory instead. A failed key store no longer skips wiping the copy
  Sesame was handed.

### Security

- The merge dialog no longer receives the password, 2FA seed, notes and backup
  codes of every selected login. It learns whether each field is present and
  whether the values differ, shows one password at a time behind the master
  password check, and merges at most 16 logins at once.
- On Windows a copied secret stays out of clipboard history and out of Cloud
  Clipboard sync. Both windows stay out of screenshots, screen sharing and
  Recall, and Settings has a switch that allows capture for support sessions.
  The editors also ask the browser not to autofill card, identity and login
  fields.
- Both windows refuse to leave the app's own address and cannot open new
  windows, and the content security policy is stricter.
- On Linux the web view runs in the WebKit sandbox. Sesame refuses to run it
  when bubblewrap cannot start it, so the deb and rpm packages now depend on
  bubblewrap and xdg-dbus-proxy. The JavaScript JIT is off in the web view on
  both systems, and Linux release builds remove the WebKit automation and
  inspector variables before the window starts.
- A browser approval needs 750 milliseconds of focused time in the Sesame
  window, so a click that lands as the window takes focus cannot approve a
  fill. Auto-type rechecks the focused window before each group of eight
  characters.
- Replacing a recovery kit now rotates the vault key, so the old kit no longer
  opens later versions of the vault, and the dialog offers to delete local
  backups made before the change.
- The vault file is padded before it is encrypted, so its size no longer shows
  how long an edit was.
- An update download is checked against the signed size, a stalled download is
  stopped, and redirects only go to the release hosts. The vault locks after
  the download passes its checks.
- The connection between the browser helper and the desktop reads each message
  under a time limit and keeps its folder private from the first moment. The
  diagnostics log is created private and refuses symbolic links.
- Two unused dependencies are gone, the updater plugin's zip support and the
  clipboard plugin, which removes three advisories in the zip crate.

### Browser integration

- The desktop trusts the Chrome Web Store version of the extension as well as
  the side-loaded one. Update the desktop app before you install the store
  version, or it cannot connect.

### Linux packaging

- The AppImage bundles Ubuntu 24.04 libraries, and OSV lists open advisories for
  twenty-eight of them, mostly in libsoup3, webkit2gtk and cups, with no fixed
  version for 24.04. The release gate records each one with its reason. The deb
  and rpm packages use your distribution's own libraries, so they get its
  fixes. Prefer them if your distribution has one.

### Import

- The import preview counts every code or item in the file and says why each
  one that was left out was not added, such as HOTP codes, Steam Guard codes,
  unknown hash algorithms and rows with no name, username or password. It
  tells you to keep your old authenticator or password manager until you have
  moved those across.
- Bitwarden CSV files keep every website address in a cell that lists several.
  The import chooser now recommends Bitwarden JSON, which also keeps custom
  fields, secure notes, cards, identities and SSH keys.

### Speed and setup

- Searching a large vault is faster. A search that matches every record takes
  about a fifth of the time at 10,000 records.
- The last setup screen offers to import your passwords, add a login and make
  a backup with a restore check.

## 0.3.0

### Unlock

- A PIN can have 6 to 12 digits and shows as one field with a dot per digit.
  Repeated digits and runs in order are refused. Existing 6-digit PINs still
  unlock.
- A new master password needs 12 characters and must pass the strength
  checks. Passwords are compared in Unicode normalized form, and existing
  vaults open unchanged.
- Changing the master password needs the current password and then the
  recovery kit. A forgotten password can be reset with the recovery kit.
- If you know the master password but lost the recovery kit, you can request
  a new kit. It is ready after 72 hours, measured with the time from
  usesesame.app and github.com, and a warning shows on every unlock until then.
- The vault locks on wake when the computer slept longer than the auto-lock
  delay.
- On Linux the device key is created only when you set a PIN, link an
  account, or enroll a device.

### Security checkup

- The checkup finds breached passwords and expiring cards, and lists sites
  that offer two-factor or passkey sign-in. Breach checks send only the first
  five characters of a password hash.
- Each finding opens its login, and Change on site opens the saved website.

### Account

- Account linking works on Linux when a Secret Service wallet is available.
- A tagged release fails before the build when the account capability public
  key is missing or malformed.

### Browser integration

- Every fill of a matched login asks for approval. The 15-minute remembered
  approval is gone.
- The extension explains why a login matches and can fill one-time codes after
  a fresh approval. A fill on a lookalike website is refused.
- Old extension protocol versions are refused, and the extension no longer
  learns whether the vault is locked before you approve. Update the extension
  together with the desktop app.
- The browser connection works on Linux from the deb and rpm packages, and the
  release gate tests it against the live desktop.

### Linux packaging

- The AppImage no longer bundles the Wayland client and cursor libraries, so
  its window no longer stays blank on newer Wayland hosts.
- The AppImage file name no longer stops the Windows publish step.

### Vault and backups

- Restoring a backup over an existing vault needs it unlocked and your master
  password, and a backup from a different vault is refused.
- Changing the master password tries to remove the local backups and says
  when any remain.
- Readable exports keep values exactly as saved, warn about values a
  spreadsheet could run as formulas, and are written as private files.
  Partial exports name what was left out.
- Imports are bounded while they are read. SSH-only Bitwarden exports are
  accepted.
- On Linux Sesame flushes the vault folder after each save.
- Backup compatibility is shown before a restore starts.

### Security

- Revealed passwords are not cached in the window. The clipboard timer runs in
  native code, and locking clears a secret Sesame copied.
- Saved items and decrypted buffers are wiped from memory when dropped.
- Files are chosen through the system dialog, so the window cannot name a
  file path.
- Vaults with key derivation settings below the minimum are refused.
- Website icons are fetched only after you turn them on. The breach check
  follows the system proxy.
- Update manifests must be signed, the window cannot use the updater plugin
  directly, and release builds no longer hold the signing keys.

### Interface

- One type scale, measurable contrast for fields and quiet text, and one
  control style.
- Vault search ranks results, tolerates small typos, and has keyboard
  shortcuts and bulk actions.
- The vault list can copy a password without showing it.
- Status screens, empty states and the browser approval prompt are easier to
  read. Selection checkboxes sit centered on their rows.
- Fixes for modal teardown, duplicate tags, fields and URLs, async results
  landing on the wrong item, and needless repaints.

### Diagnostics and release pipeline

- Dependency installs are locked and checked against the lockfiles, and
  release evidence records dependency hashes.
- The vendored GLib patch and every Linux package format are checked in CI.
- Card-fill and quick-access diagnostic codes are recorded instead of dropped.
- The build uses the TypeScript 7 native compiler.

## 0.2.5

### Security

- On Linux the unlocked vault key is now held in memory the kernel has locked
  against swap, and Sesame wipes and releases that page when it locks,
  restores, or exits. If the kernel refuses the memory advice that keeps the
  key out of crash dumps and forked children, Sesame wipes the key and falls
  back to wiped-after-use memory instead of keeping it unlocked, and the copy
  made for that fallback is wiped the moment it is created.
- Vault files are safer to open and save. Opening never truncates a file that
  is already there, saving writes a staged file that is validated and swapped
  in by rename, and a link planted into the vault file's path is removed
  rather than written through.
- A save that would push the vault above its 64 MiB storage limit is refused
  with a message that says the saved vault has not changed.
- Replies to the browser extension must fit the message frame the host
  writes, and request buffers are wiped after use, so an oversized reply is
  refused and request bytes do not linger in memory.
- The parsers that read untrusted bytes, the native browser protocol and the
  sync envelope, run under seeded mutation tests: flipped bits, truncated
  payloads, spliced injections, and type-swapped fields must fail validation
  instead of panicking.
- Every Rust dependency is admitted by name:
  src-tauri/dependency-admission.json records each crate in the build and why
  it is needed, and the gate fails the build when an unlisted crate appears.
- rustls is updated to 0.23.45 for RUSTSEC-2026-0285, and the locked build and
  development dependencies are refreshed.

### Interface

- Sesame self-hosts the display, interface, and code fonts, Fraunces,
  Schibsted Grotesk, and Spline Sans Mono, and applies the refreshed tokens
  across the shell, menus, and views. The entry context menu handles every
  item kind, modals open at the app root so a view container cannot trap
  their backdrop, and the copy is shorter while stating the same facts.

### Update and release pipeline

- The update chain binds the updater receipt to the exact installer. The
  manifest carries the download URL at the top level, and publishing refuses
  to continue when the manifest's URL, SHA-256, or byte count differs from
  the verified candidate.
- Publishing a release is resumable. If a publish is interrupted, the next
  run reconciles what is already public against the verified release set and
  uploads only what is missing, and a leftover asset is tolerated only when
  it matches this release's version.
- A release cannot publish until the packaged app opens every supported
  historical backup, restores it, restarts, and backs up again on both
  Windows and Linux. That restore evidence is produced by the release
  workflow and attached to the release.
- Linux packages ship from the same public release pipeline as the Windows
  installer: deb, rpm, and AppImage builds, each installed, launched, and
  uninstalled in the release gate before publication, and both platform
  lanes publish one shared release instead of two.

## 0.2.4

- Updating from 0.1.1 through 0.2.2 to 0.2.3 failed with a receipt mismatch:
  the 0.2.3 update receipt used a format those versions cannot verify. The
  update manifest again carries the receipt format every released client
  verifies, and the updater accepts both formats from this release on. Update
  to 0.2.4 from any earlier release; an install already on 0.2.3 updates
  manually once.

## 0.2.3

- Restoring a backup from an older Sesame release now upgrades it to the current
  format instead of installing it as it was written. Backups written by 0.1.0
  through 0.2.2 are covered, and the selected backup file is never modified.
- Restore makes a safety copy of your current vault and only replaces it at the
  last step. If any step fails, your vault and the backup are left as they were.
- Restore errors now say what went wrong: a wrong master password, a damaged
  file, or a vault that needs a newer Sesame.

## 0.2.2

- The release chain carries Linux end to end. The desktop app reports its real
  operating system when it registers with the account service, Linux clients
  run update discovery and verify update receipts against the running
  platform, and the release pipeline accepts Linux candidates. Linux packages
  carry no updater manifest target and record that automatic updates are
  unavailable. The server serves update checks for the asking platform and
  answers per-platform latest-release lookups, and the admin release controls
  and the website's builds page show both channels.

## 0.2.1

- Revealing a saved password now asks for the master password in a proper
  dialog instead of an unstyled inline row. The login editor can also show the
  saved password it edits, verified the same way as the vault detail view, and
  saving an untouched password field still keeps the stored one.
- Copy and reveal prompts no longer stack notifications: opening the master
  password dialog does not also raise a "Nothing to copy" notice, and a wrong
  master password reports its error once, inside the dialog that asked for it.

## 0.2.0

- Sesame now runs on Linux. The same vault, record types, unlock methods,
  auto-lock, quick access, backups, and browser integration work on Linux, and
  the build produces deb, rpm, and AppImage packages. The README platform
  table records current Linux validation status. Device protection keeps
  its key in the Secret Service, auto-lock follows logind and the desktop
  screensaver, and the browser integration answers over a Unix socket that
  checks the connecting process before serving it. Vault files on Unix carry
  owner-only permissions, and the interface hides what a host cannot do
  instead of failing at the moment someone depends on it.
- Writing a copy of your vault now asks for your master password again.
  Exporting, saving a backup, and producing a recovery kit are checked inside
  the Rust host: Sesame verifies the master password there before it writes
  anything, the approval lasts two minutes, and it disappears when you lock,
  restore, or unlock again. Wrong attempts earn growing waits, from five
  seconds up to five minutes. In earlier builds an unlocked session could be
  driven to write a readable copy of the vault to disk without Sesame asking
  again.
- Secrets no longer travel to the interface in bulk. A login card now says
  whether a password or 2FA seed exists and reveals a password only through
  the same master password check as exports, so showing, copying, and
  breach-checking all ask first. The 2FA seed never arrives with the card at
  all: the editor starts empty, saving with an empty field keeps the stored
  seed, and clearing the field removes it. An unlocked session also no longer
  holds every secret at once: each record is sealed into its own authenticated
  blob behind a redacted index, and Sesame opens one record at a time for
  search, previews, suggestions, and browser fill.
- While Sesame is unlocked, the vault key is kept harder to reach. On Windows
  its memory is locked against the page file and re-encrypted whenever the key
  is not in use, vault code can only touch it through a single guarded call,
  and an operation that crashes cannot leave it exposed. On other systems the
  key is wiped after use. The running process refuses attached debuggers and
  keeps crash reports from carrying heap contents.
- A stolen or damaged vault file now meets an attack suite instead of a happy
  path: relabelled formats, forged setup flags, transplanted key wraps, flipped
  and truncated ciphertext, reused nonces, near-miss passwords, oversized
  backups, and key-derivation settings outside the safe limits must all fail to
  open. The suite adds 43 tests across vault files, the PIN lockout, and
  browser fill, and it caught one real bug: browser fill could offer one
  candidate more than its stated limit.
- Browser fill now handles payment cards alongside logins, under the same
  origin checks and desktop approval. Filling a username also works on far
  more sites: it reads the placeholder, the accessible label, and the field's
  own label, instead of only its name, and it no longer offers a credential to
  a search box or a one-time-code field. Sign-up forms that hide a decoy field
  to catch bots are left alone.
- The interface adopts the shared Sesame design language on both platforms:
  selects, menus, and scrollbars are drawn the same way everywhere.
- Shipped builds contain less that can go wrong: the disabled Sync code now
  compiles only into preview builds, and the desktop build no longer links
  twenty-two unused crates or a second HTTP stack.
- Linux builds keep system-wallet retries deterministic and inside their
  deadline.
- The vault is one list. Logins, cards, notes, identities, Wi-Fi networks, SSH
  keys, licences, documents, and custom records now share a single screen with
  one search, category filters, collections, tags, favourites, and recently
  used items. The separate Items screen and its tab strip are gone; Trash and
  History moved to the sidebar.
- Search covers every kind of saved item, not only logins. Press / or Ctrl+K
  anywhere in Sesame to open it.
- Quick access finds every kind of item and offers only the actions that suit
  it: a password, username, or 2FA code for a login; the number, expiry, or
  security code for a card; the password for a Wi-Fi network; a licence key; a
  chosen identity field; and an SSH public key, with the private key needing a
  second, deliberate confirmation. A note, document, or custom record opens in
  Sesame rather than showing its contents in the search window.
- Favourites, collections, and recently used now work for every kind of item,
  not just logins.
- Importing no longer changes your passwords. Every CSV import trimmed spaces
  off each field, so a password saved with a leading or trailing space arrived
  in your vault without it and no longer opened the account. If you imported
  before this release, check any sign-in that stopped working.
- The site shown beside an entry is now the site. An address saved with a
  user:password@ prefix used to print that password into the list, a query
  string showed whatever token it carried, and an address saved in capitals
  appeared as a separate site from the same one saved in lower case.
- Checking for updates says so when you are already up to date, instead of
  looking like a button that does nothing.
- A new unlock PIN cannot be one repeated digit or six digits in a row. A PIN
  you already use keeps working, so nothing you have set will stop unlocking.
- A backup file is now checked more completely before Sesame acts on it. PIN
  unlock material inside it is validated like every other wrapped key, so a
  damaged backup is refused when you open it rather than failing later with a
  message about Windows.
- Restore shows what went wrong instead of failing silently: errors surface on
  the welcome and restore screens, and you can inspect a backup before any
  vault exists.

## 0.1.1

- Sesame can now check for and install its own updates. The 0.1.0 installer
  was built without an update endpoint compiled into it, so it could never
  find a newer version. If you are on 0.1.0, install 0.1.1 by hand once and
  updates will work from then on.
- The sidebar, the unlock screen, and the first-run notice no longer describe
  a private beta. The channel is now read from the version the build carries.

## 0.1.0

- First public Windows build. Local encrypted vault, 9 record types, 15
  import formats, TOTP codes, Windows Hello and PIN unlock, backup, restore,
  and export.
