#!/usr/bin/env bash
set -euo pipefail

VERSION="${1:?usage: build-packages.sh <version> <bin-dir> <out-dir>}"
RAW_BIN_DIR="${2:?usage: build-packages.sh <version> <bin-dir> <out-dir>}"
RAW_OUT_DIR="${3:?usage: build-packages.sh <version> <bin-dir> <out-dir>}"
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
APP_ID="app.usesesame.desktop"
ARCH="$(uname -m)"

case "$ARCH" in
  x86_64) DEB_ARCH="amd64"; RPM_ARCH="x86_64" ;;
  aarch64|arm64) DEB_ARCH="arm64"; RPM_ARCH="aarch64" ;;
  *) echo "Unsupported architecture: $ARCH" >&2; exit 1 ;;
esac

BIN_DIR="$(cd "$RAW_BIN_DIR" && pwd)"
mkdir -p "$RAW_OUT_DIR"
OUT_DIR="$(cd "$RAW_OUT_DIR" && pwd)"

if [ ! -x "$BIN_DIR/sesame" ] || [ ! -x "$BIN_DIR/sesame-browser-host" ]; then
  echo "Expected executable sesame and sesame-browser-host in $BIN_DIR" >&2
  exit 1
fi

ICON_FILE=""
if [ -f "$BIN_DIR/${APP_ID}.png" ]; then
  ICON_FILE="$BIN_DIR/${APP_ID}.png"
elif [ -f "$BIN_DIR/icon.png" ]; then
  ICON_FILE="$BIN_DIR/icon.png"
fi

STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT

umask 022
DEB_ROOT="$STAGE/deb"
mkdir -p "$DEB_ROOT/DEBIAN" \
  "$DEB_ROOT/usr/bin" \
  "$DEB_ROOT/usr/share/applications"

install -m 0755 "$BIN_DIR/sesame" "$DEB_ROOT/usr/bin/sesame"
install -m 0755 "$BIN_DIR/sesame-browser-host" "$DEB_ROOT/usr/bin/sesame-browser-host"
install -m 0644 "$SCRIPT_DIR/sesame.desktop" "$DEB_ROOT/usr/share/applications/${APP_ID}.desktop"
install -m 0755 "$SCRIPT_DIR/pre-remove.sh" "$DEB_ROOT/DEBIAN/prerm"
if [ -n "$ICON_FILE" ]; then
  mkdir -p "$DEB_ROOT/usr/share/icons/hicolor/128x128/apps"
  install -m 0644 "$ICON_FILE" "$DEB_ROOT/usr/share/icons/hicolor/128x128/apps/${APP_ID}.png"
fi

cat > "$DEB_ROOT/DEBIAN/control" <<EOF
Package: sesame
Version: ${VERSION}
Section: utils
Priority: optional
Architecture: ${DEB_ARCH}
Depends: libc6, libwayland-client0, libxkbcommon0, libfontconfig1
Maintainer: Sesame <security@usesesame.com>
Description: Local-first encrypted password and recovery vault
 Native Sesame desktop client built on Lattice without an embedded web engine.
EOF

if command -v dpkg-deb >/dev/null 2>&1; then
  dpkg-deb --build --root-owner-group "$DEB_ROOT" "$OUT_DIR/sesame_${VERSION}_${DEB_ARCH}.deb"
fi

if command -v rpmbuild >/dev/null 2>&1; then
  RPM_TOP="$STAGE/rpm"
  mkdir -p "$RPM_TOP/BUILD" "$RPM_TOP/RPMS" "$RPM_TOP/SOURCES" "$RPM_TOP/SPECS" "$RPM_TOP/SRPMS"
  ICON_INSTALL=""
  ICON_FILES=""
  if [ -n "$ICON_FILE" ]; then
    ICON_INSTALL="mkdir -p %{buildroot}/usr/share/icons/hicolor/128x128/apps
install -m 0644 \"${ICON_FILE}\" \"%{buildroot}/usr/share/icons/hicolor/128x128/apps/${APP_ID}.png\""
    ICON_FILES="/usr/share/icons/hicolor/128x128/apps/${APP_ID}.png"
  fi
  cat > "$RPM_TOP/SPECS/sesame.spec" <<EOF
Name: sesame
Version: ${VERSION}
Release: 1
Summary: Local-first encrypted password and recovery vault
License: MIT
BuildArch: ${RPM_ARCH}

%description
Native Sesame desktop client built on Lattice without an embedded web engine.

%install
mkdir -p %{buildroot}/usr/bin %{buildroot}/usr/share/applications
install -m 0755 "${BIN_DIR}/sesame" "%{buildroot}/usr/bin/sesame"
install -m 0755 "${BIN_DIR}/sesame-browser-host" "%{buildroot}/usr/bin/sesame-browser-host"
install -m 0644 "${SCRIPT_DIR}/sesame.desktop" "%{buildroot}/usr/share/applications/${APP_ID}.desktop"
${ICON_INSTALL}

%preun
if [ "\$1" = "0" ] && [ -x /usr/bin/sesame-browser-host ]; then
  /usr/bin/sesame-browser-host unregister >/dev/null 2>&1 || true
fi

%files
/usr/bin/sesame
/usr/bin/sesame-browser-host
/usr/share/applications/${APP_ID}.desktop
${ICON_FILES}
EOF
  rpmbuild --define "_topdir $RPM_TOP" -bb "$RPM_TOP/SPECS/sesame.spec"
  cp "$RPM_TOP/RPMS/${RPM_ARCH}"/*.rpm "$OUT_DIR/"
fi

if command -v appimagetool >/dev/null 2>&1; then
  APPDIR="$STAGE/Sesame.AppDir"
  mkdir -p "$APPDIR/usr/bin" "$APPDIR/usr/share/applications"
  install -m 0755 "$BIN_DIR/sesame" "$APPDIR/usr/bin/sesame"
  install -m 0755 "$BIN_DIR/sesame-browser-host" "$APPDIR/usr/bin/sesame-browser-host"
  install -m 0644 "$SCRIPT_DIR/sesame.desktop" "$APPDIR/${APP_ID}.desktop"
  install -m 0644 "$SCRIPT_DIR/sesame.desktop" "$APPDIR/usr/share/applications/${APP_ID}.desktop"
  if [ -n "$ICON_FILE" ]; then
    install -m 0644 "$ICON_FILE" "$APPDIR/${APP_ID}.png"
    mkdir -p "$APPDIR/usr/share/icons/hicolor/128x128/apps"
    install -m 0644 "$ICON_FILE" "$APPDIR/usr/share/icons/hicolor/128x128/apps/${APP_ID}.png"
  fi
  cat > "$APPDIR/AppRun" <<'EOF'
#!/bin/sh
HERE="$(dirname "$(readlink -f "$0")")"
exec "$HERE/usr/bin/sesame" "$@"
EOF
  chmod 0755 "$APPDIR/AppRun"
  APPIMAGETOOL_ARGS=()
  if [ -n "${APPIMAGE_RUNTIME_FILE:-}" ]; then
    APPIMAGETOOL_ARGS+=(--runtime-file "$APPIMAGE_RUNTIME_FILE")
  fi
  ARCH="$ARCH" appimagetool "${APPIMAGETOOL_ARGS[@]}" "$APPDIR" "$OUT_DIR/Sesame_${VERSION}_${ARCH}.AppImage"
fi
