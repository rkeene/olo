{ pkgs ? import <nixpkgs> { } }:
let
  inherit (pkgs) lib;
  packages = import ../craft-packages.nix { inherit pkgs; };
  evaluate =
    settings:
    (import "${pkgs.path}/nixos/lib/eval-config.nix" {
      system = pkgs.stdenv.hostPlatform.system;
      modules = [
        ../craft-apps.nix
        { options.services.olo.enable = lib.mkEnableOption "Olo"; }
        settings
      ];
    }).config;
  disabled = evaluate { };
  enabled = evaluate { services.olo.enable = true; };
  selective = evaluate {
    services.olo.enable = true;
    services.olo.applications.deckcraft.enable = false;
  };
  standalone = evaluate { services.olo.applications.deckcraft.enable = true; };
  portal = lib.findFirst (p: builtins.elem "olo" (p.providedPortals or [ ])) null enabled.xdg.portal.extraPortals;
in
assert !(builtins.elem packages.wordcraft disabled.environment.systemPackages);
assert !(builtins.elem packages.deckcraft disabled.environment.systemPackages);
assert builtins.elem packages.wordcraft enabled.environment.systemPackages;
assert builtins.elem packages.deckcraft enabled.environment.systemPackages;
assert builtins.elem packages.wordcraft selective.environment.systemPackages;
assert !(builtins.elem packages.deckcraft selective.environment.systemPackages);
assert !(builtins.elem packages.wordcraft standalone.environment.systemPackages);
assert builtins.elem packages.deckcraft standalone.environment.systemPackages;
assert portal != null;
pkgs.runCommand "olo-craft-apps-check" {
  nativeBuildInputs = with pkgs; [
    desktop-file-utils
    shared-mime-info
  ];
} ''
  export HOME="$TMPDIR/home"
  mkdir -p "$HOME" "$TMPDIR/mime/packages"
  ${packages.wordcraft}/bin/wordcraft --version
  ${packages.wordcraft}/bin/wordcraft-cli --help > /dev/null
  ${packages.deckcraft}/bin/deckcraft --version
  ${packages.deckcraft}/bin/deckcraft-cli --help > /dev/null
  ${packages.wordcraft}/bin/wordcraft-cli run \
    --cmd 'text.insert={"text":"Olo packaged document"}' --save "$TMPDIR/report.docx"
  ${packages.wordcraft}/bin/wordcraft-cli text "$TMPDIR/report.docx" \
    | grep -Fx 'Olo packaged document'
  ${packages.deckcraft}/bin/deckcraft-cli run \
    --cmd 'slide.new={"title":"Olo packaged presentation"}' --save "$TMPDIR/slides.pptx"
  ${packages.deckcraft}/bin/deckcraft-cli info "$TMPDIR/slides.pptx" \
    | grep -F '"title": "Olo packaged presentation"'
  for package in ${packages.wordcraft} ${packages.deckcraft}; do
    desktop-file-validate "$package"/share/applications/*.desktop
    test -s "$package"/share/icons/hicolor/scalable/apps/*.svg
    cp "$package"/share/mime/packages/*.xml "$TMPDIR/mime/packages/"
  done
  XDG_DATA_HOME="$TMPDIR" update-mime-database "$TMPDIR/mime"
  grep -q 'application/x-deckcraft:.*\.deckcraft' "$TMPDIR/mime/globs2"
  test -s ${portal}/share/xdg-desktop-portal/portals/olo.portal
  touch "$out"
''
