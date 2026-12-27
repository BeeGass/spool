## Which file

| Your system | File |
| --- | --- |
| Debian, Ubuntu, Raspberry Pi OS | `spool_@VERSION@-1_amd64.deb`, or `_arm64.deb` for a Raspberry Pi |
| Fedora, Rocky Linux, openSUSE | `spool-@VERSION@-1.x86_64.rpm`, or `.aarch64.rpm` |
| Arch Linux | `spool-@VERSION@-1-x86_64.pkg.tar.zst`, or `-aarch64` for Arch Linux ARM |
| Alpine | `spool_@VERSION@-r1_x86_64.apk`, or `_aarch64.apk` |
| Any other Linux | `spool-@VERSION@-linux-x86_64.tar.gz`, or `-aarch64` |
| Windows | `spool-@VERSION@-windows-x86_64.msi`, or `-aarch64`. The `.zip` has the same without an installer |
| macOS | `brew tap beegass/spool https://github.com/BeeGass/spool && brew install beegass/spool/spool`, or `spool-@VERSION@-macos-aarch64.tar.gz` for an Apple processor and `-x86_64` for an Intel one |
| NixOS | [The module](https://github.com/BeeGass/spool/blob/v@VERSION@/docs/install/nixos.md) of the flake `github:BeeGass/spool/v@VERSION@` |
| Docker or Podman | `ghcr.io/beegass/spool:@VERSION@` |

[How to install each of them](https://github.com/BeeGass/spool/blob/v@VERSION@/docs/README.md#begin), and `spool try --open` shows the app without a printer. `gh attestation verify <file> --repo BeeGass/spool` tells whether a file was really made here.
