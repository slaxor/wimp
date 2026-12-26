#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-only
# shellcheck shell=bash
# Version, Nix hashes and release tags of this Cargo workspace.
#
#   version.sh bump 1.2.3     version into Cargo.toml and Cargo.lock, then hashes
#   version.sh bump patch     the same with the last tag's next patch (or minor, major)
#   version.sh hashes         outputHashes.json for Cargo's git dependencies
#   version.sh release 1.2.3  bump, commit, tag v1.2.3, push branch and tag
#   version.sh release patch  the same with the last tag's next patch (or minor, major)
set -euo pipefail

readonly semver='^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$'
readonly hashes_file=outputHashes.json

usage() {
  sed -n 's/^#   //p' "${BASH_SOURCE[0]}" >&2
  exit 2
}

die() {
  echo "${0##*/}: $*" >&2
  exit 1
}

check_version() {
  [[ "$1" =~ ${semver} ]] || die "not a version: $1"
}

next_version() {
  local latest major minor patch
  latest=$(git tag | grep -E '^v[0-9]+\.[0-9]+\.[0-9]+$' | sort -V | tail -n1)
  [[ -n "${latest}" ]] || {
    echo "No version tags found" >&2
    return 1
  }
  IFS=. read -r major minor patch <<<"${latest#v}"
  case "$1" in
  major)
    ((major += ${2:-1}))
    minor=0
    patch=0
    ;;
  minor)
    ((minor += ${2:-1}))
    patch=0
    ;;
  patch) ((patch += ${2:-1})) ;;
  *)
    echo "Invalid version component: $1" >&2; return 1
    ;;
  esac
  printf '%d.%d.%d\n' "${major}" "${minor}" "${patch}"
}

# Rewrites the version of [package] or [workspace.package] in Cargo.toml, and
# of the members in [workspace.dependencies], which cargo publish asks for.
set_manifest_version() {
  local version="$1" updated
  updated="$(awk -v version="${version}" '
    /^\[/ { section = $0 }
    (section == "[package]" || section == "[workspace.package]") && /^version = "/ {
      $0 = "version = \"" version "\""
      found = 1
    }
    section == "[workspace.dependencies]" && /path = "/ {
      sub(/version = "[^"]*"/, "version = \"" version "\"")
    }
    { print }
    END { exit !found }
  ' Cargo.toml)" || die "no package version in Cargo.toml"
  printf '%s\n' "${updated}" >Cargo.toml
}

# Prints "name-version source" for every git dependency in Cargo.lock.
git_sources() {
  awk -F'"' '
    /^name = /         { name = $2 }
    /^version = /      { version = $2 }
    /^source = "git\+/ { print name "-" version, $2 }
  ' Cargo.lock
}

# Prints the Nix hash of a Cargo git source like git+https://host/repo?branch=x#rev.
nar_hash() {
  local source="$1" url rev
  url="${source#git+}"
  rev="${url##*#}"
  url="${url%%#*}"
  url="${url%%\?*}"
  nix --extra-experimental-features 'nix-command flakes' \
    flake prefetch --json "git+${url}?rev=${rev}" | jq --raw-output .hash
}

hashes() {
  local key source hash json='{}'
  while read -r key source; do
    hash="$(nar_hash "${source}")"
    json="$(jq --arg key "${key}" --arg hash "${hash}" '. + {($key): $hash}' <<<"${json}")"
  done < <(git_sources)
  if [[ "${json}" == '{}' ]]; then
    rm -f "${hashes_file}"
    return
  fi
  jq --sort-keys . <<<"${json}" >"${hashes_file}"
  echo "${hashes_file}: $(jq --compact-output . "${hashes_file}")"
}

bump() {
  local version="$1"
  case "${version}" in
  major | minor | patch)
    version=$(next_version "${version}")
    ;;
  esac
  check_version "${version}"
  set_manifest_version "${version}"
  cargo update --workspace
  hashes
}

newest_tag() {
  git fetch --quiet --tags origin
  git tag --list 'v*' --sort=-version:refname | head -n 1
}

newer() {
  [[ "$1" != "$2" && "$(printf '%s\n' "$1" "$2" | sort -V | tail -n 1)" == "$1" ]]
}

check_releasable() {
  local tag="$1" newest
  [[ -z "$(git status --porcelain)" ]] || die "uncommitted changes"
  newest="$(newest_tag)"
  if [[ -n "${newest}" ]] && ! newer "${tag}" "${newest}"; then
    die "${tag} is not newer than ${newest}"
  fi
}

release() {
  local version="$1" tag
  case "${version}" in
  major | minor | patch)
    version=$(next_version "${version}")
    ;;
  esac
  tag="v${version}"
  check_version "${version}"
  check_releasable "${tag}"
  bump "${version}"
  git add Cargo.toml Cargo.lock
  if [[ -f "${hashes_file}" ]]; then
    git add "${hashes_file}"
  fi
  if ! git diff --cached --quiet; then
    git commit --quiet --message "Release ${tag}"
  fi
  git tag --annotate "${tag}" --message "${tag}"
  git push --atomic origin HEAD "refs/tags/${tag}"
}

main() {
  case "${1:-}:$#" in
  bump:2) bump "$2" ;;
  hashes:1) hashes ;;
  release:2) release "$2" ;;
  *) usage ;;
  esac
}

if [[ "${BASH_SOURCE[0]}" == "$0" ]]; then
  main "$@"
fi
