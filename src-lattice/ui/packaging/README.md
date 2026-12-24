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

## Build a beta for testers

Run the "Native beta packages" workflow on main. It needs a published release with the same version, because a tester has to be able to go back to it, and that release has to carry the shared vault lock and the settings export. The workflow swaps the native packages with the published ones in both directions, signs them, and leaves them in the run as `sesame-native-beta`. It publishes nothing, and a beta does not update itself.

A tester can check a file before installing it.

```sh
cosign verify-blob native-beta-Sesame_<version>_amd64.deb \
  --bundle native-beta-Sesame_<version>_amd64.deb.sigstore.json \
  --certificate-identity https://github.com/usesesame/sesame-desktop/.github/workflows/native-beta.yml@refs/heads/main \
  --certificate-oidc-issuer https://token.actions.githubusercontent.com
```
