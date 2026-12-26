#!/usr/bin/env bash
set -euo pipefail

forwarded=()
while IFS= read -r name; do
  case "$name" in
    CARGO_*|SESAME_*|VITE_*|GITHUB_SHA|GITHUB_RUN_ID|GITHUB_WORKFLOW_REF|PATH|HOME|LANG) forwarded+=("--setenv=$name=${!name}") ;;
  esac
done < <(compgen -e)

exec sudo -n systemd-run --quiet --wait --pipe --collect \
  --uid="$(id -u)" --gid="$(id -g)" --working-directory="$PWD" \
  --property=PAMName=login \
  --setenv=XDG_SESSION_TYPE=x11 --setenv=XDG_SESSION_CLASS=user \
  "${forwarded[@]}" -- "$@"
