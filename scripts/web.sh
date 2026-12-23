#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-only
# shellcheck shell=bash
# Builds the browser version of a wimp application into target/web: the
# wasm-bindgen output and the page that starts it. Installs the
# wasm-bindgen that matches Cargo.lock into target/tools when it is
# missing.
#
#   web.sh <package> <binary>
#   web.sh --example <example>
set -euo pipefail
# shellcheck source-path=SCRIPTDIR source=build-env.sh
source "$(dirname "${BASH_SOURCE[0]}")/build-env.sh"

readonly out=target/web
readonly tools=target/tools
readonly bindgen="${tools}/bin/wasm-bindgen"

usage() {
  sed -n 's/^#   //p' "${BASH_SOURCE[0]}" >&2
  exit 2
}

bindgen_version() {
  awk -F'"' '/^name = "wasm-bindgen"$/ { getline; print $2; exit }' Cargo.lock
}

ensure_bindgen() {
  local version="$1"
  if [[ -x "${bindgen}" && "$("${bindgen}" --version)" == "wasm-bindgen ${version}" ]]; then
    return
  fi
  cargo install --quiet --locked --root "${tools}" --version "${version}" wasm-bindgen-cli
}

# Writes the page that starts <binary>.js into <dir>: no inline script
# or style, so a server can forbid both (Content-Security-Policy).
# start.js waits for the start, so that a desktop page importing it
# knows the application listens for its events. packaging/icon.svg, if
# the application has one, comes along: the desktop page shows it.
page() {
  local binary="$1" dir="$2" favicon=""
  if [[ -f packaging/icon.svg ]]; then
    cp packaging/icon.svg "${dir}/icon.svg"
    favicon='<link rel="icon" href="icon.svg">'
  fi
  cat > "${dir}/index.html" <<EOF
<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>${binary}</title>
  ${favicon}
  <link rel="stylesheet" href="style.css">
  <script type="module" src="start.js"></script>
</head>
<body></body>
</html>
EOF
  cat > "${dir}/start.js" <<EOF
import init from "./${binary}.js";
await init();
EOF
  cat > "${dir}/style.css" <<EOF
body { margin: 0; padding: 8px; background: #777; font: 14px sans-serif; }
#wimp-uploads { margin-bottom: 8px; color: #fff; }
#wimp-uploads span { margin-left: 1em; }
#wimp-programs[open] { position: relative; z-index: 2147483647; width: fit-content; padding: 8px; background: #555; }
#wimp-programs p { max-width: 44em; margin: 6px 0; }
#wimp-programs a { margin-right: 1em; color: #fff; }
canvas { display: block; margin-bottom: 8px; outline: none; }
canvas { touch-action: none; user-select: none; -webkit-user-select: none; -webkit-touch-callout: none; }
#wimp-crashed { margin: 0 0 8px; padding: 8px; background: #d00; color: #fff; }
.wimp-crash { margin: 8px 0; padding: 4px 8px; background: #ddd; color: #000; }
.wimp-crash pre { max-height: 20em; overflow: auto; padding: 4px; background: #fff; }
.wimp-crash input { width: 40em; margin-right: 8px; }
EOF
}

main() {
  [[ $# -eq 2 ]] || usage
  local binary="$2" version wasm=target/wasm32-unknown-unknown/release
  local build=(--package "$1")
  if [[ "$1" == "--example" ]]; then
    build=(--example "${binary}" --all-features)
    wasm="${wasm}/examples"
  fi
  version="$(bindgen_version)"
  [[ -n "${version}" ]] || { echo "${0##*/}: no wasm-bindgen in Cargo.lock" >&2; exit 1; }
  ensure_bindgen "${version}"
  export_build_env
  CARGO_PROFILE_RELEASE_STRIP=false cargo build --release --locked \
    --target wasm32-unknown-unknown "${build[@]}"
  rm -rf "${out}"
  "${bindgen}" --target web --no-typescript --out-dir "${out}" "${wasm}/${binary}.wasm"
  page "${binary}" "${out}"
  echo "${out}: try it with python3 -m http.server --directory ${out}"
}

if [[ "${BASH_SOURCE[0]}" == "$0" ]]; then
  main "$@"
fi
