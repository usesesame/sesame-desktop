#!/usr/bin/env bash
set -euo pipefail

: "${WEBKIT_VERSION:?}" "${WEBKIT_SHA256:?}" "${WEBKIT_KEY_FINGERPRINT:?}"
tarball="/input/webkitgtk-${WEBKIT_VERSION}.tar.xz"
signature="${tarball}.asc"
recipe="/opt/recipe"
work="/work"
out="/output"

echo "${WEBKIT_SHA256}  ${tarball}" | sha256sum --check --strict

gnupg="$(mktemp -d)"
chmod 700 "$gnupg"
gpg --homedir "$gnupg" --batch --quiet --import "$recipe/webkitgtk-signing-key.asc"
status="$(gpg --homedir "$gnupg" --batch --status-fd 1 --verify "$signature" "$tarball" 2>/dev/null || true)"
if ! grep -q "^\[GNUPG:\] VALIDSIG ${WEBKIT_KEY_FINGERPRINT} " <<<"$status"; then
  echo "The WebKitGTK signature does not verify against ${WEBKIT_KEY_FINGERPRINT}." >&2
  exit 1
fi

source_dir="$work/webkitgtk-${WEBKIT_VERSION}"
build_dir="$work/build"
stamp="$work/source-${WEBKIT_SHA256}"
if [ ! -f "$stamp" ]; then
  rm -rf "$source_dir" "$build_dir"
  mkdir -p "$work"
  tar -xJf "$tarball" -C "$work"
  touch "$stamp"
fi

started="$(date +%s)"
cmake -S "$source_dir" -B "$build_dir" -G Ninja \
  -DPORT=GTK \
  -DCMAKE_BUILD_TYPE=Release \
  -DUSE_GTK4=OFF \
  -DCMAKE_INSTALL_PREFIX=/usr \
  -DCMAKE_INSTALL_LIBDIR=lib/x86_64-linux-gnu \
  -DCMAKE_INSTALL_LIBEXECDIR=lib/x86_64-linux-gnu \
  -DENABLE_DOCUMENTATION=OFF \
  -DENABLE_INTROSPECTION=OFF \
  -DENABLE_MINIBROWSER=OFF \
  -DENABLE_WEBDRIVER=OFF \
  -DENABLE_SPEECH_SYNTHESIS=OFF \
  -DUSE_AVIF=OFF \
  -DUSE_JPEGXL=OFF \
  -DUSE_LIBBACKTRACE=OFF
configured="$(date +%s)"
ninja -C "$build_dir"
built="$(date +%s)"
DESTDIR="$out/stage" ninja -C "$build_dir" install

grep -E '^(ENABLE|USE|PORT|CMAKE_BUILD_TYPE)[A-Z0-9_]*:' "$build_dir/CMakeCache.txt" | sort > "$out/cmake-options.txt"
(cd "$out/stage" && find . -type f -print0 | sort -z | xargs -0 sha256sum) > "$out/stage-sha256.txt"
find "$out/stage" -type f \( -name '*.so*' -o -perm -u+x \) -print0 | sort -z | while IFS= read -r -d '' file; do
  if readelf -h "$file" >/dev/null 2>&1; then
    echo "== ${file#"$out/stage"}"
    readelf -d "$file" | grep -E 'NEEDED|SONAME' || true
    for prefix in GLIBC GLIBCXX CXXABI; do
      objdump -T "$file" | grep -oE "\b${prefix}_[0-9.]+" | sort -uV | tail -n 1 || true
    done
  fi
done > "$out/elf-dependencies.txt"
{
  echo "version=${WEBKIT_VERSION}"
  echo "sha256=${WEBKIT_SHA256}"
  echo "signing_key=${WEBKIT_KEY_FINGERPRINT}"
  echo "compiler=$(c++ --version | head -n 1)"
  echo "configure_seconds=$((configured - started))"
  echo "build_seconds=$((built - configured))"
  echo "stage_bytes=$(du -sb "$out/stage" | cut -f1)"
  echo "build_dir_bytes=$(du -sb "$build_dir" | cut -f1)"
} > "$out/build-record.txt"
