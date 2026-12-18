# Keep this module in its checkout (with craft-apps.nix and its assets).
# /etc/nixos/olo/index.nix can be a symlink to this file. In configuration.nix:
#
#   imports = [ ./olo/index.nix ];
#   services.olo.enable = true;
#   # Optional: build a local checkout instead of the pinned GitHub source.
#   # services.olo.source = /home/rkeene/devel/olo;
#   # services.olo.defaultSession = true;
#
#   # Example display manager, with a Wayland greeter:
#   services.displayManager.sddm.enable = true;
#   services.displayManager.sddm.wayland.enable = true;
#
# When switching to SDDM, remove or comment out any other enabled display
# manager in your configuration and its imports, for example:
#
#   # services.displayManager.gdm.enable = true;
#   # services.xserver.displayManager.lightdm.enable = true;
#
# Olo uses Wayland and does not need the X server. If no other desktop or
# program needs it, you can also remove or comment out:
#
#   # services.xserver.enable = true;
#
# Keep an existing display manager instead of the SDDM example if it supports
# Wayland sessions. If setting services.olo.defaultSession, remove any other
# explicit services.displayManager.defaultSession setting.
#
# The default source is rkeene/olo's rkeene-merge-target branch, pinned below.
# Update both rev and hash to use a newer commit. Git LFS files are fetched
# automatically. For a local checkout, run git lfs pull first. Enable a display
# manager separately if one is not already enabled. Olo upgrades are installed
# with nixos-rebuild, not the desktop's release updater.
{ config, lib, pkgs, ... }:
let
  cfg = config.services.olo;
  githubSource = pkgs.fetchgit {
    url = "https://github.com/rkeene/olo.git";
    # rkeene-merge-target
    rev = "65b31f272a7310d913c46e4ea0f316e51cd847fb";
    hash = "sha256-s5Us5uchV/VaBMScRFIAHnOsy2WUUz9+vm4mV+p3zxI=";
    fetchLFS = true;
  };

  mkOloPackage =
    source:
    let
      rustOverlay = import (builtins.fetchTarball {
        url = "https://github.com/oxalica/rust-overlay/archive/0e754f122e4ba67a11066ca5e6c469e421a083cc.tar.gz";
        sha256 = "1zdljl7s8gi4x1yx8qyp6dbj0mfijad6y8nzg847l1srrr4qjdk0";
      });
      rustPkgs = pkgs.extend rustOverlay;
      toolchain = rustPkgs.rust-bin.fromRustupToolchainFile (source + /rust-toolchain.toml);
      rustPlatform = pkgs.makeRustPlatform {
        cargo = toolchain;
        rustc = toolchain;
      };
      filteredSource = builtins.path {
        path = source;
        name = "olo-source";
        filter = path: _type:
          let
            relative = lib.removePrefix "${toString source}/" (toString path);
          in
          !(builtins.elem relative [ ".git" "target" ".direnv" "result" "nix/olo" ]);
      };
    in
    rustPlatform.buildRustPackage {
      pname = "olo";
      version = "local";
      src = filteredSource;
      cargoLock.lockFile = source + /Cargo.lock;

      cargoBuildFlags = [ "--workspace" ];
      doCheck = false;
      # cargo-auditable misreads Smithay's dependency features in this workspace.
      auditable = false;
      dontUseZigConfigure = true;
      dontUseZigBuild = true;
      dontUseZigCheck = true;
      dontUseZigInstall = true;

      nativeBuildInputs = with pkgs; [
        clang
        makeWrapper
        mold
        nasm
        patchelf
        perl
        pkg-config
        python3
        zig
      ];

      buildInputs = with pkgs; [
        alsa-lib
        bzip2
        dbus
        elfutils
        fontconfig
        freetype
        harfbuzz
        kmod.lib
        libGL
        libdisplay-info
        libdrm
        libgbm
        libinput
        libva
        libxkbcommon
        mesa
        openssl
        pam
        pipewire
        pixman
        pulseaudio
        seatd
        systemd
        vulkan-loader
        wayland
        xz
        zlib
      ];

      LIBCLANG_PATH = "${pkgs.libclang.lib}/lib";

      preBuild = ''
        # HOME is not writable in Nix builds. Olo's helper build scripts use
        # XDG_CACHE_HOME for their separate Zig caches.
        export XDG_CACHE_HOME="$TMPDIR/xdg-cache"
        export ZIG_GLOBAL_CACHE_DIR="$TMPDIR/zig-cache"
        mkdir -p "$XDG_CACHE_HOME" "$ZIG_GLOBAL_CACHE_DIR"
        if grep -rl --include='*' '^version https://git-lfs.github.com/spec/v1$' data vendor; then
          echo "Olo requires Git LFS files; run git lfs pull in the checkout and rebuild." >&2
          exit 1
        fi
      '';

      postBuild = ''
        buildDir="target/${pkgs.stdenv.hostPlatform.rust.rustcTarget}/release/build"
        for program in olo-pool-host olo-armadad olo-rex-link olo-diskbackup-host; do
          for arch in x86_64 aarch64; do
            if [ -z "$(find "$buildDir" -type f -path "*/out/$program-$arch" -size +0c -print -quit)" ]; then
              echo "Missing embedded $program for $arch; see the build warnings above." >&2
              exit 1
            fi
          done
        done
        if ! grep -rq --include=stdout --include=output '^cargo:rustc-env=OLO_REX_LINK_SYNC=1$' "$buildDir"; then
          echo "The embedded Rex helpers lack file sync support; see the build warnings above." >&2
          exit 1
        fi
      '';

      installPhase = ''
        runHook preInstall

        mkdir -p "$out/bin" "$out/share/olo" "$out/share/wayland-sessions" "$out/lib/udev/rules.d"

        releaseDir="target/${pkgs.stdenv.hostPlatform.rust.rustcTarget}/release"
        for b in "$releaseDir"/olo-* "$releaseDir"/oa; do
          [ -x "$b" ] || continue
          name="$(basename "$b")"
          case "$name" in
            *.* | olo-installer | olo-rex-link | olo-scx-lavd) continue ;;
          esac
          mv "$b" "$out/bin/$name"
          chmod 755 "$out/bin/$name"
        done

        test -x "$out/bin/olo-session"
        test -x "$out/bin/olo-app-server"
        test -x "$out/bin/olo-deskbar"
        test -x "$out/bin/olo-tracker"
        for name in pbcopy pbpaste; do
          if [ -x "$out/bin/olo-$name" ]; then
            ln -s "olo-$name" "$out/bin/$name"
          fi
        done

        for libpam in "$releaseDir"/libpam_olo_keyring.so "$releaseDir"/libpam_olo_face.so; do
          [ -f "$libpam" ] || continue
          install -m755 "$libpam" "$out/bin/$(basename "$libpam")"
        done

        cp -r data/brand data/face data/fonts data/ocr data/words "$out/share/olo/"
        mkdir -p "$out/share/olo/icons"
        cp -r data/icons/svg "$out/share/olo/icons/"
        for theme in data/themes/*/; do
          theme="''${theme%/}"
          [ -d "$theme/icons" ] || continue
          mkdir -p "$out/share/olo/themes/''${theme##*/}"
          cp -r "$theme/icons" "$out/share/olo/themes/''${theme##*/}/"
        done
        cp -r data/wallpapers "$out/share/olo/"

        makeWrapper "$out/bin/olo-session" "$out/bin/olo-nixos-session" \
          --set OLO_UPGRADE_RELEASES 0 \
          --run 'if [ -z "''${XDG_RUNTIME_DIR:-}" ] || [ ! -d "$XDG_RUNTIME_DIR" ]; then echo "Olo cannot start: XDG_RUNTIME_DIR is missing. Check the display manager and systemd-logind session logs." >&2; exit 1; fi'
        sed -e "s|^Exec=.*|Exec=$out/bin/olo-nixos-session|" \
          -e "s|^TryExec=.*|TryExec=$out/bin/olo-nixos-session|" \
          data/session/olo.desktop > "$out/share/wayland-sessions/olo.desktop"
        cp data/udev/70-olo-displays.rules data/udev/95-olo-input.rules "$out/lib/udev/rules.d/"
        # Set uaccess before systemd's 71-seat.rules assigns seat tags.
        cp data/udev/73-olo-presence.rules "$out/lib/udev/rules.d/70-olo-presence.rules"

        runHook postInstall
      '';

      # These libraries are loaded by name at runtime, so the normal Nix
      # fixup removes them from the linker's search path.
      postFixup = ''
        for binary in "$out"/bin/olo-* "$out"/bin/oa "$out"/bin/*.so; do
          [ -f "$binary" ] || continue
          if patchelf --print-rpath "$binary" >/dev/null 2>&1; then
            patchelf --add-rpath "${lib.makeLibraryPath (with pkgs; [
              wayland libGL vulkan-loader libxkbcommon pam libva
            ])}:/run/opengl-driver/lib" "$binary"
          fi
        done
      '';

      passthru.providedSessions = [ "olo" ];
    };
in
{
  imports = [ ./craft-apps.nix ];

  options.services.olo = {
    enable = lib.mkEnableOption "Olo desktop session";

    source = lib.mkOption {
      type = lib.types.nullOr lib.types.path;
      default = null;
      example = lib.literalExpression "/home/rkeene/devel/olo";
      description = ''
        Local path to the Olo checkout to build from, with Git LFS files
        downloaded. Null uses the pinned rkeene/olo rkeene-merge-target source.
      '';
    };

    package = lib.mkOption {
      type = lib.types.nullOr lib.types.package;
      default = mkOloPackage (if cfg.source == null then githubSource else cfg.source);
      defaultText = lib.literalExpression "package built from the pinned GitHub source or services.olo.source";
      description = ''
        Olo package to install and expose as a display-manager session.
        Set this to override the default build from GitHub or `services.olo.source`.
      '';
    };

    registerSession = lib.mkOption {
      type = lib.types.bool;
      default = true;
      description = ''
        Register Olo in the display manager session list.
      '';
    };

    defaultSession = lib.mkOption {
      type = lib.types.bool;
      default = false;
      description = ''
        Set Olo as the default display-manager session.
      '';
    };
  };

  config = lib.mkIf cfg.enable (
    lib.mkMerge [
      {
        assertions = [
          {
            assertion = cfg.package != null;
            message = "services.olo.enable requires either services.olo.source or services.olo.package.";
          }
          {
            assertion = !cfg.defaultSession || cfg.registerSession;
            message = "services.olo.defaultSession requires services.olo.registerSession.";
          }
        ];
      }

      (lib.mkIf (cfg.package != null) {
        environment.systemPackages = [ cfg.package ];
        services.udev.packages = [ cfg.package ];
        services.displayManager.sessionPackages = lib.optionals cfg.registerSession [ cfg.package ];
        services.displayManager.defaultSession = lib.mkIf cfg.defaultSession "olo";
      })
    ]
  );
}
