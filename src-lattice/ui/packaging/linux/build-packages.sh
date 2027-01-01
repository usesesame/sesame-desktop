#!/usr/bin/env bash
set -euo pipefail

VERSION="${1:?usage: build-packages.sh <version> <bin-dir> <out-dir>}"
RAW_BIN_DIR="${2:?usage: build-packages.sh <version> <bin-dir> <out-dir>}"
RAW_OUT_DIR="${3:?usage: build-packages.sh <version> <bin-dir> <out-dir>}"
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
SUMMARY="A calm, local-first password and recovery vault"
ARCH="$(uname -m)"

case "$ARCH" in
  x86_64) DEB_ARCH="amd64"; RPM_ARCH="x86_64"; APPIMAGE_ARCH="amd64" ;;
  aarch64|arm64) DEB_ARCH="arm64"; RPM_ARCH="aarch64"; APPIMAGE_ARCH="aarch64" ;;
  *) echo "Unsupported architecture: $ARCH" >&2; exit 1 ;;
esac

BIN_DIR="$(cd "$RAW_BIN_DIR" && pwd)"
mkdir -p "$RAW_OUT_DIR"
OUT_DIR="$(cd "$RAW_OUT_DIR" && pwd)"

if [ ! -x "$BIN_DIR/sesame" ] || [ ! -x "$BIN_DIR/sesame-browser-host" ]; then
  echo "Expected executable sesame and sesame-browser-host in $BIN_DIR" >&2
  exit 1
fi
if [ ! -f "$BIN_DIR/icons/128x128.png" ]; then
  echo "Expected icons/128x128.png in $BIN_DIR" >&2
  exit 1
fi
if [ ! -f "$BIN_DIR/licenses/LICENSE" ]; then
  echo "Expected licenses/LICENSE in $BIN_DIR" >&2
  exit 1
fi

available() {
  if command -v "$1" >/dev/null 2>&1; then return 0; fi
  if [ -n "${SESAME_REQUIRE_ALL_PACKAGES:-}" ]; then
    echo "$1 is required to build every package." >&2
    exit 1
  fi
  return 1
}

STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT
umask 022

install_files() {
  local destination="$1" icon licence size
  mkdir -p "$destination/usr/bin" "$destination/usr/share/applications"
  install -m 0755 "$BIN_DIR/sesame" "$destination/usr/bin/sesame"
  install -m 0755 "$BIN_DIR/sesame-browser-host" "$destination/usr/bin/sesame-browser-host"
  install -m 0644 "$SCRIPT_DIR/sesame.desktop" "$destination/usr/share/applications/Sesame.desktop"
  for icon in "$BIN_DIR"/icons/*.png; do
    size="$(basename "$icon" .png)"
    install -D -m 0644 "$icon" "$destination/usr/share/icons/hicolor/$size/apps/sesame.png"
  done
  for licence in "$BIN_DIR"/licenses/*; do
    install -D -m 0644 "$licence" "$destination/usr/share/licenses/sesame/$(basename "$licence")"
  done
}

install_system_files() {
  install_files "$1"
  install -D -m 0644 "$SCRIPT_DIR/app.usesesame.desktop.policy" "$1/usr/share/polkit-1/actions/app.usesesame.desktop.policy"
}

if available dpkg-deb; then
  DEB_ROOT="$STAGE/deb"
  install_system_files "$DEB_ROOT"
  mkdir -p "$DEB_ROOT/DEBIAN" "$OUT_DIR/deb"
  install -m 0755 "$SCRIPT_DIR/pre-remove.sh" "$DEB_ROOT/DEBIAN/prerm"
  cat > "$DEB_ROOT/DEBIAN/control" <<EOF
Package: sesame
Version: ${VERSION}
Section: utils
Priority: optional
Architecture: ${DEB_ARCH}
Installed-Size: $(du -sk "$DEB_ROOT/usr" | cut -f1)
Depends: libc6, libgcc-s1, libfontconfig1, libwayland-client0, libxkbcommon0
Recommends: libx11-6, libvulkan1
Maintainer: Sesame
Homepage: https://usesesame.app
Description: ${SUMMARY}
EOF
  dpkg-deb --build --root-owner-group "$DEB_ROOT" "$OUT_DIR/deb/Sesame_${VERSION}_${DEB_ARCH}.deb"
fi

if available rpmbuild; then
  RPM_TOP="$STAGE/rpm"
  RPM_FILES="$STAGE/rpm-files"
  mkdir -p "$RPM_TOP/SPECS" "$OUT_DIR/rpm"
  install_system_files "$RPM_FILES"
  cat > "$RPM_TOP/SPECS/sesame.spec" <<EOF
%global debug_package %{nil}
%global __os_install_post %{nil}
%define _build_id_links none
Name: sesame
Version: ${VERSION}
Release: 1
Summary: ${SUMMARY}
License: AGPL-3.0-or-later
URL: https://usesesame.app
BuildArch: ${RPM_ARCH}
Requires: libwayland-client.so.0()(64bit)
Requires: libxkbcommon.so.0()(64bit)
Recommends: libX11.so.6()(64bit)
Recommends: libvulkan.so.1()(64bit)

%description
${SUMMARY}.

%install
cp -a "${RPM_FILES}/." "%{buildroot}/"

%preun
if [ "\$1" = "0" ] && [ -x /usr/bin/sesame-browser-host ]; then
  /usr/bin/sesame-browser-host unregister >/dev/null 2>&1 || true
fi

%files
%dir /usr/share/licenses/sesame
$(cd "$RPM_FILES" && find usr -type f -printf '/%p\n' | LC_ALL=C sort)
EOF
  rpmbuild --quiet --define "_topdir $RPM_TOP" -bb "$RPM_TOP/SPECS/sesame.spec"
  cp "$RPM_TOP/RPMS/${RPM_ARCH}/sesame-${VERSION}-1.${RPM_ARCH}.rpm" "$OUT_DIR/rpm/Sesame-${VERSION}-1.${RPM_ARCH}.rpm"
fi

if available appimagetool; then
  APPDIR="$STAGE/Sesame.AppDir"
  mkdir -p "$OUT_DIR/appimage"
  install_files "$APPDIR"
  install -m 0644 "$SCRIPT_DIR/sesame.desktop" "$APPDIR/Sesame.desktop"
  install -m 0644 "$BIN_DIR/icons/128x128.png" "$APPDIR/sesame.png"
  cat > "$APPDIR/AppRun" <<'EOF'
#!/bin/sh
HERE="$(dirname "$(readlink -f "$0")")"
exec "$HERE/usr/bin/sesame" "$@"
EOF
  chmod 0755 "$APPDIR/AppRun"
  APPIMAGETOOL_ARGS=(--no-appstream)
  if [ -n "${APPIMAGE_RUNTIME_FILE:-}" ]; then
    APPIMAGETOOL_ARGS+=(--runtime-file "$APPIMAGE_RUNTIME_FILE")
  fi
  ARCH="$ARCH" appimagetool "${APPIMAGETOOL_ARGS[@]}" "$APPDIR" "$OUT_DIR/appimage/Sesame_${VERSION}_${APPIMAGE_ARCH}.AppImage"
fi
