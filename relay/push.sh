#!/usr/bin/env bash
# shellcheck shell=bash
# Builds the relay as a static binary and pushes it as an image: one
# layer on a distroless base, running as nobody, listening on 8080.
# Needs the x86_64-unknown-linux-musl target, cargo-zigbuild and crane
# (logged in), as in the flake's ci shell.
#
#   relay/push.sh <image> <version> [<source url>]
#   relay/push.sh git.example.org/me/wimp-relay 0.1.0
set -euo pipefail

base="${WIMP_RELAY_BASE:-gcr.io/distroless/static-debian12:nonroot}"
target=x86_64-unknown-linux-musl
platform=linux/amd64

usage() {
  echo "usage: ${0##*/} <image> <version> [<source url>]" >&2
  exit 2
}

# The layer: the binary as /wimp-relay.
layer() {
  local binary="$1" tarball="$2" root
  root="$(mktemp -d)"
  cp "${binary}" "${root}/wimp-relay"
  tar --create --file "${tarball}" --directory "${root}" \
    --owner=0 --group=0 --numeric-owner --mode='u+rwx,go+rx,go-w' --mtime=@0 wimp-relay
  rm -r "${root}"
}

main() {
  [[ $# -eq 2 || $# -eq 3 ]] || usage
  local image="$1" version="$2" source="${3:-}" tarball labels=()
  [[ -n "${source}" ]] && labels=(--label "org.opencontainers.image.source=${source}")
  cargo zigbuild --release --locked --package wimp-relay --target "${target}"
  tarball="$(mktemp)"
  layer "target/${target}/release/wimp-relay" "${tarball}"
  crane --platform "${platform}" append --base "${base}" --new_layer "${tarball}" \
    --new_tag "${image}:${version}"
  crane mutate "${image}:${version}" --entrypoint /wimp-relay --env LISTEN=0.0.0.0:8080 \
    "${labels[@]}" --tag "${image}:${version}"
  crane tag "${image}:${version}" latest
  rm "${tarball}"
}

if [[ "${BASH_SOURCE[0]}" == "$0" ]]; then
  main "$@"
fi
