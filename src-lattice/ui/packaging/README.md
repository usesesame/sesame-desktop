# Linux packages

`npm run desktop:lattice:bundle` uses these files to build the deb, rpm and AppImage. They keep the package name, desktop entry and icon names of the Tauri packages, so the native app replaces an installed desktop app.

The native updater tests read the same files to check that both apps can replace each other.
