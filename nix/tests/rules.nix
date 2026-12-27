# Whether nft takes the rules as they are filled in. It wants a kernel to ask, and gets one that runs as a
# library, the same way as in the nftables module of NixOS.
{ pkgs }:
let
  inherit (pkgs) lib;
  settings = pkgs.writeText "guard.conf" ''
    country = US
    service = 450
  '';
in
pkgs.runCommand "spool-rules" { nativeBuildInputs = [ pkgs.nftables pkgs.spool-guard ]; } ''
  spool-guard rules --config ${settings} > $out
  LD_PRELOAD="${pkgs.libredirect}/lib/libredirect.so ${pkgs.lklWithFirewall.lib}/lib/liblkl-hijack.so" \
    ${lib.getExe pkgs.nftables} --check --file $out
''
