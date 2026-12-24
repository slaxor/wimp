#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-only
# shellcheck shell=bash
# Builds the packages of wimp-agent and puts them where its page on the
# desktop links to them, under names without a version:
# wimp-agent-<architecture>.<format>, and the bare program for
# wimp-agent --install as wimp-agent-<architecture>.
#
#   agent-packages.sh <directory>
#   agent-packages.sh desktop/wimp-agent
set -euo pipefail

scripts="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
readonly scripts

usage() {
  sed -n 's/^#   //p' "${BASH_SOURCE[0]}" >&2
  exit 2
}

# amd64 for the names .deb, .rpm and Arch packages have for it.
architecture() {
  case "$1" in
  *amd64* | *x86_64*) echo amd64 ;;
  *arm64* | *aarch64*) echo arm64 ;;
  *) echo "${0##*/}: $1 is for no known architecture" >&2; return 1 ;;
  esac
}

main() {
  [[ $# -eq 1 ]] || usage
  local site="$1" format file
  bash "${scripts}/release.sh"
  for format in deb rpm pkg.tar.zst; do
    for file in dist/*."${format}"; do
      cp "${file}" "${site}/wimp-agent-$(architecture "${file}").${format}"
    done
  done
  for file in dist/wimp-agent-v*-linux-*.tar.gz; do
    bare "${file}" "${site}/wimp-agent-$(architecture "${file}")"
  done
}

# The program out of a release archive.
bare() {
  local archive="$1" to="$2" inside
  inside="$(basename "${archive}" .tar.gz)/wimp-agent"
  tar -xzOf "${archive}" "${inside}" > "${to}"
  chmod 755 "${to}"
}

if [[ "${BASH_SOURCE[0]}" == "$0" ]]; then
  main "$@"
fi
