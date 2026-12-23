#!/bin/sh
set -eu

if [ "${1:-}" = "remove" ] || [ "${1:-}" = "0" ]; then
  if [ -x /usr/bin/sesame-browser-host ]; then
    /usr/bin/sesame-browser-host unregister >/dev/null 2>&1 || true
  fi
fi
