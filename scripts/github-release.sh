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

# git with gh for the password.
github_git() {
  git -c credential.helper= -c credential.helper='!gh auth git-credential' "$@"
}

# The commit of the tag on GitHub, nothing if it is not there.
published_commit() {
  local repository="$1" tag="$2"
  github_git ls-remote "${repository}" "refs/tags/${tag}" "refs/tags/${tag}^{}" \
    | tail -n 1 | cut -f 1
}

# Unless a push mirror was faster. Compares commits, because
# actions/checkout turns an annotated tag into a lightweight one.
push_tag() {
  local repository="$1" tag="$2" published
  published="$(published_commit "${repository}" "${tag}")"
  if [[ "${published}" != "$(git rev-parse "${tag}^{commit}")" ]]; then
    github_git push "${repository}" "refs/tags/${tag}"
  fi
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
