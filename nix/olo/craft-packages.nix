{ pkgs ? import <nixpkgs> { } }:
let
  inherit (pkgs) lib;
  releases = {
    wordcraft = {
      version = "0.21.0";
      description = "WordCraft word processor";
      hashes = {
        x86_64-linux = "sha256-wlKKkqGO7Te9GUOTI8+G+2fQUIi1ye+SWlEFwum13ec=";
        aarch64-linux = "sha256-zMX+ewtwXBPderE28WpiaJ9Yp6u9hfP5jalzVIizsL4=";
        riscv64-linux = "sha256-fAf4uiPgX28xO/fh80W1M8/HaP0futPeAkG+xBztbF0=";
      };
    };
    deckcraft = {
      version = "0.20.0";
      description = "DeckCraft presentation editor";
      hashes = {
        x86_64-linux = "sha256-O6J2y5lLWYqiDfw9MqqjmgJd7qxZrquixVwSCwfZIMg=";
        aarch64-linux = "sha256-8KZslkkEhNmc3NHCB57jeFUeRRcfEuHlS+s7g4e4/qQ=";
        riscv64-linux = "sha256-Sqy3sML7A/Uahh3Gepp3DApGNGeRNsLooHtGH1jN4og=";
      };
    };
  };
  package =
    app: release:
    pkgs.stdenvNoCC.mkDerivation {
      pname = "${app}-bin";
      inherit (release) version;
      src = pkgs.fetchurl {
        url = "https://github.com/storytold/${app}/releases/download/v${release.version}/${app}-${release.version}-linux-${pkgs.stdenv.hostPlatform.parsed.cpu.name}.tar.gz";
        hash = release.hashes.${pkgs.stdenv.hostPlatform.system};
      };

      nativeBuildInputs = with pkgs; [
        autoPatchelfHook
        makeWrapper
      ];
      buildInputs = with pkgs; [
        stdenv.cc.cc.lib
        alsa-lib
      ];
      # winit, wgpu and the system services open these libraries at runtime.
      runtimeDependencies = map lib.getLib (
        with pkgs;
        [
          wayland
          libxkbcommon
          vulkan-loader
          libglvnd
          fontconfig
          dbus
          cups
        ]
      );
      dontConfigure = true;
      dontBuild = true;

      installPhase = ''
        runHook preInstall
        mkdir -p "$out"
        cp -r bin share "$out/"
        substituteInPlace "$out/share/applications/ai.storyteller.${app}.desktop" \
          --replace-fail "Exec=${app} %F" "Exec=$out/bin/${app} %F"
        wrapProgram "$out/bin/${app}" \
          --set ${lib.toUpper app}_WAYLAND 1 \
          --prefix LD_LIBRARY_PATH : /run/opengl-driver/lib
        runHook postInstall
      '';

      meta = {
        inherit (release) description;
        homepage = "https://github.com/storytold/${app}";
        license = with lib.licenses; [
          mit
          asl20
        ];
        sourceProvenance = [ lib.sourceTypes.binaryNativeCode ];
        platforms = builtins.attrNames release.hashes;
        mainProgram = app;
      };
    };
in
lib.mapAttrs package releases
