# shellcheck shell=bash
# SPDX-License-Identifier: GPL-3.0-only
# What a build tells the program about itself, for its Info box and
# crash reports (see wimp::about). Sourced by web.sh and release.sh, in
# the application's checkout:
#
#   WIMP_APP_VERSION  the version from git: 1.2.3 on a release tag,
#                     1.2.3-4-gabc1234 later, -dirty with changes
#   WIMP_COMMIT       the commit of wimp the build uses, from Cargo.lock

# The application's version from git; a bare commit before the first tag.
app_version() {
  local described
  described="$(git describe --tags --match 'v[0-9]*' --always --dirty)"
  echo "${described#v}"
}

# The wimp commit in Cargo.lock; in wimp's own checkout, its HEAD, and
# nothing for riscwimp from crates.io.
wimp_commit() {
  local origin
  origin="$(awk -F'"' '
    /^name = "(risc)?wimp"$/ { wimp = 1; next }
    wimp && /^source = / { print $2; exit }
    /^$/ { wimp = 0 }
  ' Cargo.lock)"
  case "${origin}" in
  git+*)
    origin="${origin##*#}"
    echo "${origin:0:7}"
    ;;
  "") git rev-parse --short=7 HEAD ;;
  esac
}

export_build_env() {
  WIMP_APP_VERSION="$(app_version)"
  WIMP_COMMIT="$(wimp_commit)"
  export WIMP_APP_VERSION WIMP_COMMIT
}
