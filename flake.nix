# SPDX-License-Identifier: GPL-3.0-only
{
  description = "wimp";
  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-25.11";
    rust-overlay.url = "github:oxalica/rust-overlay";
  };
  outputs =
    { nixpkgs, rust-overlay, ... }:
    let
      pkgs = import nixpkgs {
        system = "x86_64-linux";
        overlays = [ rust-overlay.overlays.default ];
      };
      # What wimp and its applications are built for besides the host:
      # the browser, the release targets, the relay's static binary.
      rustTargets = [
        "wasm32-unknown-unknown"
        "aarch64-unknown-linux-gnu"
        "x86_64-pc-windows-gnu"
        "x86_64-unknown-linux-musl"
      ];
      # nixos-25.11 has cargo-zigbuild 0.20, which hands rustc's
      # -Wl,--fix-cortex-a53-843419 to zig for aarch64; zig rejects it.
      # 0.25 filters it out.
      cargoZigbuild =
        pkgs:
        pkgs.rustPlatform.buildRustPackage rec {
          pname = "cargo-zigbuild";
          version = "0.25.0";
          src = pkgs.fetchCrate {
            inherit pname version;
            hash = "sha256-n26dPLcUD653Z5gbGYNxCHuQe/5HiFx3uTpJ08iXn1M=";
          };
          cargoLock.lockFile = "${src}/Cargo.lock";
          doCheck = false;
        };
      # What the CI of wimp and of its applications runs besides cargo:
      # scripts/release.sh, gitea-release.sh, github-release.sh, gitea-push.sh,
      # testing-rollout.sh and the push scripts.
      ciPackages = pkgs: [
        (cargoZigbuild pkgs)
        pkgs.zig
        pkgs.nfpm
        pkgs.nsis
        pkgs.zip
        pkgs.curl
        pkgs.jq
        pkgs.crane
        pkgs.kubectl
        pkgs.gh
      ];
      rust = pkgs.rust-bin.stable.latest.default.override {
        extensions = [
          "rust-src"
          "rust-analyzer"
        ];
        targets = rustTargets;
      };
      runtimeLibs = with pkgs; [
        wayland
        libxkbcommon
        xorg.libX11
        xorg.libXcursor
        xorg.libXi
        xorg.libXrandr
      ];
      devShell = pkgs.mkShell {
        packages = [
          rust
          pkgs.just
          pkgs.python3
          pkgs.bubblewrap
        ];
        LD_LIBRARY_PATH = pkgs.lib.makeLibraryPath runtimeLibs;
      };
      # What a Nix build tells the program about itself (see wimp::about):
      # `env = wimp.lib.buildEnv self ./Cargo.lock version;` in the
      # application's package. Its version gets the commit it is built
      # from, or `dirty`; wimp's commit comes from Cargo.lock.
      buildEnv =
        app: lockFile: version:
        let
          lock = builtins.fromTOML (builtins.readFile lockFile);
          wimp = builtins.head (builtins.filter (p: p.name == "wimp") lock.package);
          source = wimp.source or "";
          commit = if source == "" then "" else builtins.substring 0 7 (builtins.elemAt (builtins.split "#" source) 2);
        in
        {
          WIMP_APP_VERSION = "${version}+${app.shortRev or app.dirtyShortRev or "dirty"}";
          WIMP_COMMIT = commit;
        };
    in
    {
      # For the applications' flakes: `wimp.lib.ciPackages pkgs`.
      lib = { inherit rustTargets ciPackages buildEnv; };
      # Its tests need user namespaces, which Nix builds do not have.
      packages.x86_64-linux.wimp-agent = pkgs.rustPlatform.buildRustPackage {
        pname = "wimp-agent";
        version = (builtins.fromTOML (builtins.readFile ./agent/Cargo.toml)).package.version;
        src = ./.;
        cargoLock.lockFile = ./Cargo.lock;
        cargoBuildFlags = [ "--package=wimp-agent" ];
        doCheck = false;
        nativeBuildInputs = [ pkgs.makeWrapper ];
        postInstall = ''
          install -Dm644 packaging/wimp-agent.desktop -t $out/share/applications
          install -Dm644 packaging/icon.svg $out/share/icons/hicolor/scalable/apps/wimp-agent.svg
          wrapProgram $out/bin/wimp-agent \
            --suffix PATH : ${pkgs.lib.makeBinPath [ pkgs.bubblewrap ]} \
            --prefix LD_LIBRARY_PATH : ${pkgs.lib.makeLibraryPath runtimeLibs}
        '';
        meta.mainProgram = "wimp-agent";
      };
      devShells.x86_64-linux = {
        default = devShell;
        ci = pkgs.mkShell {
          inputsFrom = [ devShell ];
          packages = ciPackages pkgs;
        };
      };
    };
}
