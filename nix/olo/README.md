# WordCraft and DeckCraft for Olo on NixOS

These packages install the ArtCraft desktop applications, not web apps:
[WordCraft](https://github.com/storytold/wordcraft) for documents and
[DeckCraft](https://github.com/storytold/deckcraft) for presentations.
The upstream Linux releases are pinned by version and SHA-256 for
x86_64, aarch64 and riscv64. No download happens when opening an app.

Import `craft-apps.nix` beside Olo's session module if that module does
not already import it:

```nix
imports = [
  ./olo/index.nix
  ./olo/craft-apps.nix
];
services.olo.enable = true;
```

Import the modules from this checkout, or symlink them in `/etc/nixos/olo`.
The app module also reads `data/session/olo.portal` from the checkout;
copying only these Nix files elsewhere loses that relative path.

Both apps default to enabled with Olo. Either can be disabled or replaced:

```nix
services.olo.applications.wordcraft.enable = false;
# services.olo.applications.deckcraft.package = myDeckCraftPackage;
```

The module can also be imported alone, enabling each app explicitly without
enabling the Olo session:

```nix
imports = [ ./olo/craft-apps.nix ];
services.olo.applications.wordcraft.enable = true;
services.olo.applications.deckcraft.enable = true;
```

Olo discovers their desktop entries through `XDG_DATA_DIRS`: they appear in
Deskbar and the command palette with their upstream icons, and Tracker's
Open With offers them for their supported files, including `.docx` and
`.pptx`. Existing file-opening choices are unchanged. Both GUI launchers
select native Wayland and include the libraries loaded at runtime, without
adding Xwayland. The upstream `wordcraft-cli` and `deckcraft-cli` commands
are included for document operations and agent use; see their `--help`
and the upstream repositories' control-protocol documentation.

With Olo enabled, the module also registers Olo's portal backend with
NixOS and enables `xdg-desktop-portal`. This makes Open/Save use Olo's file
panels, and exposes Olo's appearance preference to these applications.
The installed descriptor and the session's runtime descriptor share
`data/session/olo.portal`.
WordCraft follows the system appearance. DeckCraft keeps its own
light/dark choice; use the palette button at the top of its window.

Versions change through `craft-packages.nix` and a NixOS rebuild. Do not use
the applications' self-update installers to replace Nix-managed files.
The applications retain their upstream UI and settings; this is packaging,
not a port to Olo's kit.

Build the packages and run the module, command-line, desktop-entry and
MIME-registration checks without changing the running system:

```sh
nix-build nix/olo/craft-packages.nix -A wordcraft --no-out-link
nix-build nix/olo/craft-packages.nix -A deckcraft --no-out-link
nix-build nix/olo/tests/craft-apps.nix --no-out-link
```
