#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-only
# shellcheck shell=bash
# Puts files on the GitHub release of a tag, for Gitea Actions: pushes
# the tag to the mirror there and makes the release if there is none
# yet; files of the same name are replaced. Uses MIRROR, the repository
# on GitHub (owner/name), and MIRROR_TOKEN, a token that may write its
# contents. The checkout needs its history.
#
#   github-release.sh <tag> <file>...
set -euo pipefail

usage() {
  echo "usage: ${0##*/} <tag> <file>..." >&2
  exit 2
}

# With gh for the password, for this push only.
push_tag() {
  local repository="$1" tag="$2"
  git -c credential.helper= -c credential.helper='!gh auth git-credential' \
    push "${repository}" "refs/tags/${tag}"
}

has_release() {
  local repository="$1" tag="$2"
  gh release view "${tag}" --repo "${repository}" > /dev/null
}

main() {
  [[ $# -ge 2 ]] || usage
  local tag="$1" repository="https://github.com/${MIRROR:?the repository on GitHub}"
  shift
  export GH_TOKEN="${MIRROR_TOKEN:?a token that may write to ${MIRROR}}"
  push_tag "${repository}" "${tag}"
  if has_release "${repository}" "${tag}"; then
    gh release upload "${tag}" "$@" --repo "${repository}" --clobber
  else
    gh release create "${tag}" "$@" --repo "${repository}" --verify-tag \
      --title "${tag}" --notes ""
  fi
}

if [[ "${BASH_SOURCE[0]}" == "$0" ]]; then
  main "$@"
fi
