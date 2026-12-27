#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-only
# shellcheck shell=bash
# Sends the last commit to crates.io, where the name wimp belongs to
# another project. Only the package has another name there: applications
# say `use wimp::` as usual, and nothing changes for those that take wimp
# from git.
#
#   publish.sh [--dry-run ...]  with options for cargo publish
set -euo pipefail

readonly name_there=riscwimp

copy_last_commit() {
  git archive HEAD | tar --extract --directory "$1"
}

rename_package() {
  local manifest="$1/Cargo.toml" renamed
  renamed="$(awk -v name="${name_there}" '
    /^\[/ { section = $0 }
    section == "[package]" && /^name = / { $0 = "name = \"" name "\"" }
    section == "[workspace]" && /^members = / { next }
    { print }
  ' "${manifest}")"
  printf '%s\n' "${renamed}" >"${manifest}"
}

main() {
  local copy
  copy="$(mktemp --directory)"
  # shellcheck disable=SC2064 # copy is gone when the trap runs
  trap "rm -rf '${copy}'" EXIT
  copy_last_commit "${copy}"
  rename_package "${copy}"
  cargo publish --manifest-path "${copy}/Cargo.toml" "$@"
}

if [[ "${BASH_SOURCE[0]}" == "$0" ]]; then
  main "$@"
fi
