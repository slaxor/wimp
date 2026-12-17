#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-only
# shellcheck shell=bash
# Puts files on the Gitea release of a tag, making the release first if
# there is none yet. For Gitea Actions: uses GITHUB_SERVER_URL,
# GITHUB_REPOSITORY and RELEASE_TOKEN, a token that may write releases.
#
#   gitea-release.sh <tag> <file>...
set -euo pipefail

usage() {
  echo "usage: ${0##*/} <tag> <file>..." >&2
  exit 2
}

request() {
  local method="$1" path="$2"
  shift 2
  curl --silent --show-error --request "${method}" \
    --header "Authorization: token ${RELEASE_TOKEN}" \
    "${GITHUB_SERVER_URL}/api/v1/repos/${GITHUB_REPOSITORY}${path}" "$@"
}

json_id() {
  if command -v jq > /dev/null; then
    jq -r .id
  else
    plutil -extract id raw -o - -
  fi
}

release_id() {
  local tag="$1" answer status
  answer="$(mktemp)"
  status="$(request GET "/releases/tags/${tag}" --output "${answer}" --write-out '%{http_code}')"
  if [[ "${status}" == 404 ]]; then
    status="$(request POST /releases --output "${answer}" --write-out '%{http_code}' \
      --header 'Content-Type: application/json' \
      --data "{\"tag_name\": \"${tag}\", \"name\": \"${tag}\"}")"
  fi
  if [[ "${status}" != 200 && "${status}" != 201 ]]; then
    echo "${0##*/}: release ${tag}: HTTP ${status}" >&2
    cat "${answer}" >&2
    exit 1
  fi
  json_id < "${answer}"
}

upload() {
  local id="$1" file="$2"
  request POST "/releases/${id}/assets?name=${file##*/}" --fail-with-body \
    --form "attachment=@${file}" > /dev/null
  echo "${file##*/}"
}

main() {
  [[ $# -ge 2 ]] || usage
  local tag="$1" id file
  shift
  id="$(release_id "${tag}")"
  for file in "$@"; do
    upload "${id}" "${file}"
  done
}

if [[ "${BASH_SOURCE[0]}" == "$0" ]]; then
  main "$@"
fi
