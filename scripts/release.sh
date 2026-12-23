#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-only
# shellcheck shell=bash
# Builds a release of a wimp application into dist/, run in the
# application's checkout (from its CI, in the ci shell of its flake):
#   - archives for Linux (x86_64, aarch64) and Windows (x86_64)
#   - .deb, .rpm and Arch packages for both Linux architectures
#   - a Windows installer (NSIS)
#   - the web version as a static page, left in target/web for its image
#   - SHA256SUMS
# Other architectures are cross-built with cargo-zigbuild, against glibc
# 2.39. CRASH_REPORTS_* in the environment go into every build.
#
# The version is the newest v* tag's, as `git describe` has it: 1.2.3 on
# the tag, 1.2.3-4-gabc1234 four commits after it (a semver prerelease,
# which every package format takes). The checkout needs its history and
# tags for that.
#
# The application describes itself in packaging/release.env (bash):
#
#   app=drawplus                    the binary and the packages
#   package=drawplus-gui            the Cargo package building it
#   description="..."               one line
#   section=graphics                Debian section
#   homepage=https://...
#   docs=(README.md LICENSE)        shipped along
#   depends=(fontconfig)            further runtime packages, optional
#   recommends=(lilypond)           optional
#   platforms=(linux)               optional; all of linux windows web
#   autostart=yes                   optional; the packages start
#                                   packaging/<app>.autostart.desktop
#                                   when the user logs in
#
# and provides packaging/<app>.desktop, optionally packaging/<app>.xml
# (shared-mime-info) for its file types and packaging/icon.svg (the
# .desktop file's Icon=<app>). The packages' license is the
# Cargo package's. An AppArmor profile, packaging/<app>.apparmor, goes to
# /usr/share/<app>/apparmor; packaging/<app>.postinst and .prerm are the
# .deb's scripts.
#
#   release.sh
set -euo pipefail
# shellcheck source-path=SCRIPTDIR source=build-env.sh
source "$(dirname "${BASH_SOURCE[0]}")/build-env.sh"

scripts="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
readonly scripts
readonly maintainer="slaxor <slaxor@users.noreply.github.com>"
readonly glibc=2.39
readonly linux_targets=(x86_64-unknown-linux-gnu:amd64 aarch64-unknown-linux-gnu:arm64)
readonly windows_target=x86_64-pc-windows-gnu
readonly out=dist

usage() {
  echo "usage: ${0##*/}" >&2
  exit 2
}

# 1.2.3 on the tag v1.2.3, 1.2.3-4-gabc1234 four commits later.
version_from_git() {
  local described
  described="$(git describe --tags --match 'v[0-9]*')"
  echo "${described#v}"
}

# Reads packaging/release.env; what it may leave out is empty.
read_description() {
  depends=()
  recommends=()
  platforms=(linux windows web)
  autostart=no
  # shellcheck source=/dev/null
  source packaging/release.env
  : "${app:?packaging/release.env names no app}" "${package:?}" "${description:?}"
  : "${section:?}" "${homepage:?}" "${docs[0]:?}"
}

# The license field of the Cargo package, e.g. GPL-3.0-only.
cargo_license() {
  cargo metadata --no-deps --format-version 1 --locked \
    | jq -r --arg package "${package}" '.packages[] | select(.name == $package) | .license'
}

builds_for() {
  [[ " ${platforms[*]} " == *" $1 "* ]]
}

build() {
  cargo zigbuild --release --locked --target "$1" --package "${package}"
}

binary() {
  local target="$1" exe="${app}"
  [[ "${target}" == *windows* ]] && exe="${app}.exe"
  echo "target/${target}/release/${exe}"
}

archive() {
  local version="$1" target="$2" name
  name="${app}-v${version}-${target}"
  rm -rf "${out:?}/${name}"
  mkdir -p "${out}/${name}"
  cp "$(binary "${target}")" "${docs[@]}" "${out}/${name}/"
  if [[ "${target}" == *windows* ]]; then
    (cd "${out}" && zip -qr "${name}.zip" "${name}")
  else
    tar czf "${out}/${name}.tar.gz" -C "${out}" "${name}"
  fi
  rm -r "${out:?}/${name}"
}

yaml_list() {
  local indent="$1" key="$2" item
  shift 2
  (($# > 0)) || return 0
  echo "${indent}${key}:"
  for item in "$@"; do
    echo "${indent}  - ${item}"
  done
}

deb_scripts() {
  [[ -f "packaging/${app}.postinst" ]] || return 0
  echo "  deb:"
  echo "    scripts:"
  echo "      postinstall: packaging/${app}.postinst"
  echo "      preremove: packaging/${app}.prerm"
}

nfpm_config() {
  local doc
  echo "name: ${app}"
  echo "arch: \${ARCH}"
  echo "platform: linux"
  echo "version: \${VERSION}"
  echo "section: ${section}"
  echo "priority: optional"
  echo "maintainer: ${maintainer}"
  echo "description: ${description}"
  echo "homepage: ${homepage}"
  echo "license: $(cargo_license)"
  yaml_list "" depends libwayland-client0 libxkbcommon0 libx11-6 libxcursor1 libxi6 libxrandr2 "${depends[@]}"
  yaml_list "" recommends "${recommends[@]}"
  echo "archlinux:"
  echo "  packager: ${maintainer}"
  echo "overrides:"
  deb_scripts
  echo "  rpm:"
  yaml_list "    " depends libwayland-client libxkbcommon libX11 libXcursor libXi libXrandr "${depends[@]}"
  echo "  archlinux:"
  yaml_list "    " depends wayland libxkbcommon libx11 libxcursor libxi libxrandr "${depends[@]}"
  echo "contents:"
  echo "  - src: staged/${app}"
  echo "    dst: /usr/bin/${app}"
  echo "    file_info: { mode: 0755 }"
  echo "  - src: packaging/${app}.desktop"
  echo "    dst: /usr/share/applications/${app}.desktop"
  if [[ -f packaging/icon.svg ]]; then
    echo "  - src: packaging/icon.svg"
    echo "    dst: /usr/share/icons/hicolor/scalable/apps/${app}.svg"
  fi
  if [[ -f "packaging/${app}.xml" ]]; then
    echo "  - src: packaging/${app}.xml"
    echo "    dst: /usr/share/mime/packages/${app}.xml"
  fi
  if [[ -f "packaging/${app}.apparmor" ]]; then
    echo "  - src: packaging/${app}.apparmor"
    echo "    dst: /usr/share/${app}/apparmor"
    echo "    packager: deb"
  fi
  if [[ "${autostart}" == yes ]]; then
    echo "  - src: packaging/${app}.autostart.desktop"
    echo "    dst: /etc/xdg/autostart/${app}.desktop"
  fi
  for doc in "${docs[@]}"; do
    echo "  - src: ${doc}"
    echo "    dst: /usr/share/doc/${app}/${doc##*/}"
  done
}

linux_packages() {
  local version="$1" pair format
  nfpm_config >target/nfpm.yaml
  mkdir -p staged
  for pair in "${linux_targets[@]}"; do
    cp "$(binary "${pair%%:*}")" "staged/${app}"
    for format in deb rpm archlinux; do
      VERSION="${version}" ARCH="${pair##*:}" \
        nfpm package --config target/nfpm.yaml --packager "${format}" --target "${out}/"
    done
  done
  rm -r staged
}

windows_installer() {
  local version="$1" stage=target/nsis
  rm -rf "${stage}"
  mkdir -p "${stage}"
  cp "$(binary "${windows_target}")" "${docs[@]}" "${stage}/"
  cat >target/installer.nsi <<'NSI'
Unicode true
Name "${APP} ${VERSION}"
OutFile "${OUT}/${APP}-${VERSION}-windows-x64-setup.exe"
InstallDir "$PROGRAMFILES64\${APP}"
RequestExecutionLevel admin
!define UNINSTALL "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APP}"
Page directory
Page instfiles
UninstPage uninstConfirm
UninstPage instfiles
Section
  SetShellVarContext all
  SetOutPath "$INSTDIR"
  File "${STAGE}/*.*"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  CreateShortcut "$SMPROGRAMS\${APP}.lnk" "$INSTDIR\${APP}.exe"
  WriteRegStr HKLM "${UNINSTALL}" "DisplayName" "${APP}"
  WriteRegStr HKLM "${UNINSTALL}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKLM "${UNINSTALL}" "UninstallString" '"$INSTDIR\uninstall.exe"'
SectionEnd
Section "Uninstall"
  SetShellVarContext all
  Delete "$SMPROGRAMS\${APP}.lnk"
  RMDir /r "$INSTDIR"
  DeleteRegKey HKLM "${UNINSTALL}"
SectionEnd
NSI
  makensis -V2 "-DAPP=${app}" "-DVERSION=${version}" "-DOUT=${PWD}/${out}" \
    "-DSTAGE=${PWD}/${stage}" target/installer.nsi
}

web_page() {
  local version="$1"
  bash "${scripts}/web.sh" "${package}" "${app}"
  tar czf "${out}/${app}-v${version}-web.tar.gz" -C target/web .
}

release_linux() {
  local version="$1" pair
  for pair in "${linux_targets[@]}"; do
    build "${pair%%:*}.${glibc}"
    archive "${version}" "${pair%%:*}"
  done
  linux_packages "${version}"
}

release_windows() {
  local version="$1"
  build "${windows_target}"
  archive "${version}" "${windows_target}"
  windows_installer "${version}"
}

main() {
  [[ $# -eq 0 ]] || usage
  local version
  version="$(version_from_git)"
  export_build_env
  read_description
  rm -rf "${out}"
  mkdir -p "${out}"
  if builds_for linux; then
    release_linux "${version}"
  fi
  if builds_for windows; then
    release_windows "${version}"
  fi
  if builds_for web; then
    web_page "${version}"
  fi
  (cd "${out}" && sha256sum -- * >SHA256SUMS)
  ls -l "${out}"
}

if [[ "${BASH_SOURCE[0]}" == "$0" ]]; then
  main "$@"
fi
