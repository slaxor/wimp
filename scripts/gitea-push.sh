#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-only
# shellcheck shell=bash
# Pushes an image to the container registry of the Gitea the workflow
# runs on, with one of the push scripts (image/push.sh for a page,
# relay/push.sh for the relay): as <owner>/<name>:1.2.3 and :latest for
# the tag v1.2.3, as <owner>/<name>:<branch> for a branch, which the
# testing deployment follows. Logs in with REGISTRY_TOKEN (a token that
# may write packages) in a docker config of its own, gone afterwards.
# Uses GITHUB_SERVER_URL, GITHUB_REPOSITORY_OWNER, GITHUB_REPOSITORY,
# GITHUB_REF and GITHUB_REF_NAME.
#
#   gitea-push.sh <name> <push script> [<its arguments before the image>...]
#   gitea-push.sh drawplus-web wimp/image/push.sh target/web
set -euo pipefail

usage() {
  echo "usage: ${0##*/} <name> <push script> [<arguments before the image>...]" >&2
  exit 2
}

log_in() {
  local registry="$1"
  crane auth login "${registry}" --username "${GITHUB_REPOSITORY_OWNER:?}" \
    --password-stdin <<< "${REGISTRY_TOKEN:?a token that may write packages}"
}

is_release() {
  [[ "${GITHUB_REF:?}" == refs/tags/v* ]]
}

main() {
  [[ $# -ge 2 ]] || usage
  local name="$1" push="$2" registry image version source
  shift 2
  registry="${GITHUB_SERVER_URL#https://}"
  image="${registry}/${GITHUB_REPOSITORY_OWNER}/${name}"
  version="${GITHUB_REF_NAME#v}"
  source="${GITHUB_SERVER_URL}/${GITHUB_REPOSITORY}"
  DOCKER_CONFIG="$(mktemp -d)"
  export DOCKER_CONFIG
  trap 'rm -rf "${DOCKER_CONFIG}"' EXIT
  log_in "${registry}"
  bash "${push}" "$@" "${image}" "${version}" "${source}"
  if is_release; then
    crane tag "${image}:${version}" latest
  fi
}

if [[ "${BASH_SOURCE[0]}" == "$0" ]]; then
  main "$@"
fi
