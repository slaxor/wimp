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

# The wimp commit in Cargo.lock; in wimp's own checkout, its HEAD.
wimp_commit() {
  local commit
  commit="$(awk -F'#' '
    /^name = "wimp"$/ { wimp = 1; next }
    wimp && /^source = "git/ { sub(/"$/, "", $2); print substr($2, 1, 7); exit }
    /^$/ { wimp = 0 }
  ' Cargo.lock)"
  if [[ -z "${commit}" ]]; then
    commit="$(git rev-parse --short=7 HEAD)"
  fi
  echo "${commit}"
}

export_build_env() {
  WIMP_APP_VERSION="$(app_version)"
  WIMP_COMMIT="$(wimp_commit)"
  export WIMP_APP_VERSION WIMP_COMMIT
}
