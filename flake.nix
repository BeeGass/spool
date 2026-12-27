{
  description = "SPOOL: Secure Printer Operations, Off-Line. A private console for a Bambu Lab printer";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

    # Has every release of Rust, for the one that rust-toolchain.toml names.
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs = { self, nixpkgs, rust-overlay }:
    let
      inherit (nixpkgs) lib;
      # nixpkgs no longer has Intel Macs. There the program comes with Homebrew or from the releases.
      systems = [ "aarch64-darwin" "aarch64-linux" "x86_64-linux" ];
      forAll = make: lib.genAttrs systems (system: make (import nixpkgs {
        inherit system;
        overlays = [ self.overlays.default ];
      }));
    in
    {
      overlays.default = import ./nix/overlay.nix { inherit rust-overlay; };

      # The console as a service, and the printer's own Wi-Fi. See docs/install/nixos.md
      nixosModules = rec {
        spool = { lib, pkgs, ... }: {
          imports = [ ./nix/module.nix ];
          services.spool = {
            package = lib.mkDefault self.packages.${pkgs.stdenv.hostPlatform.system}.spool;
            wifi.package = lib.mkDefault self.packages.${pkgs.stdenv.hostPlatform.system}.spool-guard;
          };
        };
        default = spool;
      };

      packages = forAll (pkgs: {
        inherit (pkgs) spool;
        default = pkgs.spool;
      } // lib.optionalAttrs pkgs.stdenv.hostPlatform.isLinux {
        inherit (pkgs) spool-guard;
      });

      # `nix run github:BeeGass/spool` shows the app with a printer made of software.
      apps = forAll (pkgs: rec {
        try = {
          type = "app";
          program = lib.getExe (pkgs.writeShellScriptBin "spool-try" ''
            exec ${lib.getExe pkgs.spool} try --open "$@"
          '');
          meta.description = "Shows the app with a printer made of software";
        };
        default = try;
      });

      checks = forAll (pkgs: {
        inherit (pkgs) spool;
        inherit (pkgs.spool.tests) workspace;
      } // lib.optionalAttrs pkgs.stdenv.hostPlatform.isLinux (
        { rules = import ./nix/tests/rules.nix { inherit pkgs; }; }
          // import ./nix/tests/guard.nix { inherit pkgs; module = self.nixosModules.default; }
      ));

      # Every program that the work on a part of this needs. docs/development.md says what each is for.
      devShells = forAll (pkgs:
        let
          rust = (rust-overlay.lib.mkRustBin { } pkgs).fromRustupToolchainFile ./rust-toolchain.toml;
          shell = packages: pkgs.mkShell { inherit packages; };
        in
        {
          default = shell (with pkgs; [ binaryen esbuild ffmpeg-headless go2rtc rust ]);
          # `elan` loads the Lean that models/lean-toolchain names.
          models = shell (with pkgs; [ elan tlaplus ]);
          release = shell (with pkgs; [ cargo-about curl gnutar gzip jq nfpm perl rust unzip zip ]);
          checks = shell (with pkgs; [
            actionlint
            cargo-deny
            git
            lychee
            markdownlint-cli2
            nixpkgs-fmt
            rust
            shellcheck
            zizmor
          ]);
        });

      formatter = forAll (pkgs: pkgs.nixpkgs-fmt);
    };
}
