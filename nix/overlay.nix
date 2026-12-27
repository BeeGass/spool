# `pkgs.spool` and `pkgs.spool-guard`, compiled with the Rust that rust-toolchain.toml names.
{ rust-overlay }:
final: _:
let
  inherit ((fromTOML (builtins.readFile ../rust-toolchain.toml)).toolchain) channel;
  toolchain = (rust-overlay.lib.mkRustBin { } final).stable.${channel}.minimal;
in
{
  inherit (final.callPackage ./package.nix { inherit toolchain; }) spool spool-guard;
}
