# Linux packages

`npm run desktop:lattice:bundle` uses these files to build the deb, rpm and AppImage. They keep the package name, desktop entry and icon names of the Tauri packages, so the native app replaces an installed desktop app.

The native updater tests read the same files to check that both apps can replace each other.

## Switch an rpm install

Both apps carry the same version, and a plain `rpm -U` refuses a package at a version that is already installed. Quit Sesame, then tell rpm to replace the package. Your vault stays in your home folder.

To move from the desktop app to the native app, install the rpm from `src-lattice/target/bundle/release/bundle/rpm`.

```sh
sudo rpm -U --replacepkgs ./native/Sesame-<version>-1.x86_64.rpm
```

To go back, run the same command with the rpm of the desktop app.

```sh
sudo rpm -U --replacepkgs ./desktop/Sesame-<version>-1.x86_64.rpm
```
