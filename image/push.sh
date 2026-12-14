#!/usr/bin/env bash
# shellcheck shell=bash
# Pushes the browser version of a wimp application as an image: nginx,
# unprivileged on port 8080, serving <site> (what scripts/web.sh built)
# with the headers of nginx.conf.template. CONNECT_SRC, given when the
# container starts, adds the servers the page may talk to.
#
# The same image the Dockerfile describes, for runners without a
# container engine: crane puts one layer on the nginx image and pushes
# the result. Log in first (crane auth login).
#
#   push.sh <site> <image> <version> [<source url>]
#   push.sh target/web git.example.org/me/app-web 1.2.3
set -euo pipefail

base="${WIMP_IMAGE_BASE:-docker.io/nginxinc/nginx-unprivileged:stable-alpine}"
platform=linux/amd64
template="$(dirname "${BASH_SOURCE[0]}")/nginx.conf.template"

usage() {
  echo "usage: ${0##*/} <site> <image> <version> [<source url>]" >&2
  exit 2
}

# The layer: the server's config template and the site. Only new
# directories get entries; the ones nginx already has keep their owners.
layer() {
  local site="$1" tarball="$2" root
  root="$(mktemp -d)"
  mkdir -p "${root}/etc/nginx/templates" "${root}/usr/share/nginx/html"
  cp "${template}" "${root}/etc/nginx/templates/default.conf.template"
  cp -r "${site}/." "${root}/usr/share/nginx/html/"
  (
    cd "${root}"
    {
      echo etc/nginx/templates
      echo etc/nginx/templates/default.conf.template
      find usr/share/nginx/html -mindepth 1 | sort
    } | tar --create --file "${tarball}" --no-recursion --files-from - \
      --owner=0 --group=0 --numeric-owner --mode='u+rwX,go+rX,go-w' --mtime=@0
  )
  rm -r "${root}"
}

main() {
  [[ $# -eq 3 || $# -eq 4 ]] || usage
  local site="$1" image="$2" version="$3" source="${4:-}" tarball labels=()
  [[ -f "${site}/index.html" ]] || { echo "${0##*/}: no index.html in ${site}" >&2; exit 1; }
  [[ -n "${source}" ]] && labels=(--label "org.opencontainers.image.source=${source}")
  tarball="$(mktemp)"
  layer "${site}" "${tarball}"
  crane --platform "${platform}" append --base "${base}" --new_layer "${tarball}" \
    --new_tag "${image}:${version}"
  crane mutate "${image}:${version}" --env CONNECT_SRC= "${labels[@]}" \
    --tag "${image}:${version}"
  crane tag "${image}:${version}" latest
  rm "${tarball}"
}

if [[ "${BASH_SOURCE[0]}" == "$0" ]]; then
  main "$@"
fi
