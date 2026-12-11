{ config, lib, pkgs, ... }:
let
  cfg = config.services.olo.applications;
  packages = import ./craft-packages.nix { inherit pkgs; };
  portal = pkgs.runCommand "xdg-desktop-portal-olo" {
    passthru.providedPortals = [ "olo" ];
  } ''
    install -Dm644 ${../../data/session/olo.portal} \
      "$out/share/xdg-desktop-portal/portals/olo.portal"
  '';
  application = name: {
    enable = lib.mkOption {
      type = lib.types.bool;
      default = config.services.olo.enable or false;
      defaultText = lib.literalExpression "services.olo.enable or false";
      description = "Install ${name} with its desktop entry, icons and file types.";
    };
    package = lib.mkPackageOption packages name { };
  };
in
{
  options.services.olo.applications = {
    wordcraft = application "wordcraft";
    deckcraft = application "deckcraft";
  };

  config = lib.mkMerge [
    {
      environment.systemPackages =
        lib.optional cfg.wordcraft.enable cfg.wordcraft.package
        ++ lib.optional cfg.deckcraft.enable cfg.deckcraft.package;
    }
    (lib.mkIf ((config.services.olo.enable or false) && (cfg.wordcraft.enable || cfg.deckcraft.enable)) {
      xdg.portal = {
        enable = true;
        extraPortals = [ portal ];
        config.Olo.default = [ "olo" ];
      };
    })
  ];
}
