#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-only
# shellcheck shell=bash
# Restarts deployments of the testing environment, so that their pods
# pull the image of the branch again (they do with imagePullPolicy
# Always). TESTING_KUBECONFIG holds a kubeconfig, base64 on one line so
# that no prompt or log masking can split it, whose context names the
# namespace and whose account may only restart deployments there.
#
#   testing-rollout.sh <deployment>...
set -euo pipefail

usage() {
  echo "usage: ${0##*/} <deployment>..." >&2
  exit 2
}

restart_deployments() {
  local kubeconfig="$1" deployment
  shift
  for deployment in "$@"; do
    kubectl --kubeconfig "${kubeconfig}" rollout restart "deployment/${deployment}"
  done
}

main() {
  [[ $# -gt 0 ]] || usage
  if [[ -z "${TESTING_KUBECONFIG:-}" ]]; then
    echo "${0##*/}: no TESTING_KUBECONFIG, testing not restarted" >&2
    return
  fi
  kubeconfig="$(mktemp)"
  # shellcheck disable=SC2154
  trap 'rm -f "${kubeconfig}"' EXIT
  if ! base64 --decode <<< "${TESTING_KUBECONFIG}" > "${kubeconfig}"; then
    echo "${0##*/}: TESTING_KUBECONFIG is no base64; make it with testing-kubeconfig.sh" >&2
    return 1
  fi
  restart_deployments "${kubeconfig}" "$@"
}

if [[ "${BASH_SOURCE[0]}" == "$0" ]]; then
  main "$@"
fi
