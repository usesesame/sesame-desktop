# Linux packages

`npm run desktop:lattice:bundle` uses these files to build the deb, rpm and AppImage. They keep the package name, desktop entry and icon names of the releases before 0.9.0, so an update replaces an installed Sesame of any version.

## Replace an rpm at the same version

A plain `rpm -U` refuses a package at a version that is already installed. Quit Sesame, then tell rpm to replace the package. Your vault stays in your home folder.

```sh
sudo rpm -U --replacepkgs ./Sesame-<version>-1.x86_64.rpm
```
