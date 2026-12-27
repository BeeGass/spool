# The console and its guard. They are two packages because a new guard interrupts the printer's Wi-Fi, which a
# new page or a new test must not do. They are compiled here, or come from the archive of a release.
{ lib
, binaryen
, esbuild
, fetchurl
, ffmpeg-headless
, formats
, go2rtc
, hostapd
, makeBinaryWrapper
, makeRustPlatform
, runCommand
, stdenv
, systemd
, util-linux
  # The Rust that compiles them.
, toolchain ? null
  # Or the SHA-256 of the archive that the release of this version has for this machine.
, release ? null
}:
let
  inherit (stdenv.hostPlatform) isLinux;
  rustPlatform = makeRustPlatform { cargo = toolchain; rustc = toolchain; };

  root = ../.;
  manifest = fromTOML (builtins.readFile (root + "/Cargo.toml"));
  inherit (manifest.workspace.package) version;
  crates = lib.attrNames (lib.filterAttrs (_: kind: kind == "directory") (builtins.readDir (root + "/crates")));

  # The workspace with only these of its crates. A change in one of the others then changes nothing here.
  only = names: {
    inherit version;
    src = lib.fileset.toSource {
      inherit root;
      fileset = lib.fileset.unions
        ([ (root + "/Cargo.lock") ] ++ map (name: root + "/crates/${name}") names);
    };
    postPatch = ''
      install -m644 ${(formats.toml { }).generate "Cargo.toml" (lib.recursiveUpdate manifest {
        workspace.members = map (name: "crates/${name}") names;
      })} Cargo.toml
    '';
    cargoLock.lockFile = root + "/Cargo.lock";
    # The encryption library is the one from the lock file, not whichever the package set has.
    dontCargoUseSystemLibs = true;
    # They run together as a check of the flake, see `workspace` below.
    doCheck = false;
  };

  meta = {
    homepage = "https://github.com/BeeGass/spool";
    license = lib.licenses.mit;
  };

  # What the phone loads: the app, compiled for the browser, and everything around it.
  forBrowsers = toolchain.override { targets = [ "wasm32-unknown-unknown" ]; };
  pages = (makeRustPlatform { cargo = forBrowsers; rustc = forBrowsers; }).buildRustPackage
    (only [ "app" "core" "pack" ] // {
      pname = "spool-pages";
      # Nix would write the list of all crates into the program, and the phone would have to load it too.
      auditable = false;
      # The flag makes leptos write shorter code for the parts of a page. `pack` sets it as well.
      buildPhase = ''
        runHook preBuild
        cargo build --offline -j "$NIX_BUILD_CORES" --package pack
        RUSTFLAGS="--cfg erase_components" cargo build --offline -j "$NIX_BUILD_CORES" \
          --package spool-app --profile phone --target wasm32-unknown-unknown
        runHook postBuild
      '';
      installPhase = ''
        runHook preInstall
        target/debug/pack \
          --wasm target/wasm32-unknown-unknown/phone/spool_app.wasm \
          --static crates/app/static \
          --wasm-opt ${lib.getExe' binaryen "wasm-opt"} \
          --esbuild ${lib.getExe esbuild} \
          --out $out
        runHook postInstall
      '';
      meta = meta // { description = "The app of SPOOL, as the phone loads it"; };
    });

  # What the printer's numbered messages mean, in English.
  texts =
    let part = (lib.importJSON (root + "/packaging/parts.json")).texts;
    in runCommand "spool-texts.json" { packed = fetchurl { inherit (part) url sha256; }; }
      "gunzip --stdout $packed > $out";

  program = rustPlatform.buildRustPackage (only [ "cli" "core" "demo" "pretend" "server" ] // {
    pname = "spool-program";
    cargoBuildFlags = [ "--package" "spool" ];
    meta = meta // { description = "The console of SPOOL without its app"; mainProgram = "spool"; };
  });

  guard = rustPlatform.buildRustPackage (only [ "core" "guard" ] // {
    pname = "spool-guard-program";
    cargoBuildFlags = [ "--package" "spool-guard" ];
    meta = meta // { description = "The guard of SPOOL without its units"; mainProgram = "spool-guard"; };
  });

  # What people without Nix unpack.
  archive =
    let name = "spool-${version}-linux-${stdenv.hostPlatform.parsed.cpu.name}";
    in runCommand name
      {
        packed = fetchurl {
          url = "https://github.com/BeeGass/spool/releases/download/v${version}/${name}.tar.gz";
          sha256 = release;
        };
      } "mkdir $out && tar -xzf $packed -C $out --strip-components=1";

  parts =
    if release == null then {
      spool = lib.getExe program;
      guard = lib.getExe guard;
      app = pages;
      inherit texts;
      go2rtc = lib.getExe go2rtc;
    } else {
      spool = "${archive}/bin/spool";
      guard = "${archive}/bin/spool-guard";
      app = "${archive}/share/spool/app";
      texts = "${archive}/share/spool/texts.json";
      go2rtc = "${archive}/lib/spool/go2rtc";
    };

  # The tests of all crates. Those of the console talk to a printer made of software over 127.0.0.1, and show
  # its picture with the real programs.
  workspace = rustPlatform.buildRustPackage (only crates // {
    pname = "spool-tests";
    doCheck = true;
    nativeCheckInputs = [ ffmpeg-headless go2rtc ];
    __darwinAllowLocalNetworking = true;
    checkType = "debug";
    # A run takes a while, so it tells about everything that fails and not only the first.
    cargoTestFlags = [ "--no-fail-fast" "--all-features" ];
    dontCargoBuild = true;
    installPhase = "touch $out";
  });
in
{
  # The program looks for the app, the texts and go2rtc in the folder that it is in.
  spool = runCommand "spool-${version}"
    {
      pname = "spool";
      inherit version;
      nativeBuildInputs = [ makeBinaryWrapper ];
      passthru = { inherit pages program texts; tests = { inherit workspace; }; };
      meta = meta // {
        description = "A private console for a Bambu Lab printer: no account, no cloud, on your own hardware";
        mainProgram = "spool";
      };
    } ''
    mkdir -p $out/bin $out/lib/spool $out/share/licenses
    cp ${parts.spool} $out/lib/spool/spool
    ln -s ${parts.app} $out/lib/spool/app
    ln -s ${parts.texts} $out/lib/spool/texts.json
    ln -s ${parts.go2rtc} $out/lib/spool/go2rtc
    makeWrapper $out/lib/spool/spool $out/bin/spool --suffix PATH : ${lib.makeBinPath [ ffmpeg-headless ]}
    install -Dm644 ${../LICENSE} $out/share/licenses/spool/LICENSE
    ${lib.optionalString isLinux ''
      unit=$out/lib/systemd/system/spool.service
      install -Dm644 ${../packaging/linux/systemd/spool.service} $unit
      substituteInPlace $unit --replace-fail /usr/bin/spool $out/bin/spool
    ''}
  '';

  spool-guard = runCommand "spool-guard-${version}"
    {
      pname = "spool-guard";
      inherit version;
      meta = meta // {
        description = "Keeps the 3D printer in a network of its own, and watches what it tries to reach";
        mainProgram = "spool-guard";
        platforms = lib.platforms.linux;
      };
    } ''
    units=$out/lib/systemd/system
    mkdir -p $out/bin $units
    cp ${parts.guard} $out/bin/spool-guard
    cp ${../packaging/linux/systemd}/spool-guard* ${../packaging/linux/systemd}/spool-wifi.service $units
    substituteInPlace $units/* \
      --replace-quiet /usr/bin/spool-guard $out/bin/spool-guard \
      --replace-quiet /usr/bin/systemctl ${lib.getExe' systemd "systemctl"} \
      --replace-quiet /usr/sbin/hostapd ${lib.getExe' hostapd "hostapd"} \
      --replace-quiet /usr/sbin/rfkill ${lib.getExe' util-linux "rfkill"}
  '';
}
