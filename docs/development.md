# Development

What is where, how to see, test and measure a change, and how a release is made. [Contributing](../CONTRIBUTING.md) says how a change gets in, and [Architecture](explanation/architecture.md) why things are the way they are.

## The tools

`nix develop` has every program in the right version. There are four such shells, one for each kind of work:

| Shell | For | What is in it |
| --- | --- | --- |
| `nix develop` | The program and the app | Rust, go2rtc, ffmpeg, binaryen, esbuild |
| `nix develop .#checks` | Everything that is not Rust | actionlint, cargo-deny, lychee, markdownlint, nixpkgs-fmt, shellcheck, zizmor |
| `nix develop .#models` | The models and proofs | TLA+ and Lean |
| `nix develop .#release` | Packages | cargo-about, nfpm and what archives need |

Without Nix, [rustup](https://rustup.rs) reads `rust-toolchain.toml` by itself. ffmpeg and go2rtc have to be on the `PATH` for the picture and for the tests of the service, `wasm-opt` and `esbuild` for `cargo pack`. `cargo look` uses the Chrome that is installed, or the one that `CHROME` names.

## What is where

| Folder | What it has |
| --- | --- |
| `crates/` | The program, nine crates in one workspace. [Architecture](explanation/architecture.md#the-parts) has a line about each |
| `models/` | The design in TLA+ and Lean, see [its page](../models/README.md) |
| `nix/` | The package, the NixOS module, and the tests in virtual machines |
| `packaging/` | Archives, Linux packages, the Homebrew formula, installers for Windows, the container |
| `tools/` | The checks for documents, scripts, workflows and licenses |
| `docs/` | These pages. Their pictures, plots and numbers are in `docs/assets` |

Where to begin when you want to change something:

| What | Where |
| --- | --- |
| A sentence that depends on the printer | `crates/core/src/texts.rs` |
| When a key is locked | `crates/core/src/locks.rs` |
| What a press sends, and when it counts as done | `crates/core/src/command.rs` and `confirm.rs` |
| What is read from the printer's reports | `crates/core/src/facts.rs` |
| Which page is shown, and what is on it | `crates/core/src/console/page.rs` and `view.rs` |
| When an alert goes out | `crates/core/src/console/alerts.rs` |
| A page of the app | `crates/app/src/pages/` |
| Colours, sizes and movements | `crates/app/static/styles.css` |
| An address of the service | `crates/server/src/web/` |
| An option | `crates/cli/src/given.rs`, and its row in [Configuration](reference/configuration.md) |
| What the printer may reach | `models/Walls.lean` first, then `crates/guard/files/rules.nft` |
| How the printer made of software behaves | `crates/pretend/src/machine/` |

`core` has no network and no clock. Whoever calls it says what time it is. So nearly every rule has a test without a printer, a browser or a pause.

## See a change

```sh
cargo pack               # the app, into target/app
cargo spool try --open   # the console with a printer made of software
```

- **Run `cargo pack` again after a change in `app` or `core`.** Service and app talk to each other in a form that only fits when both come from the same sources, and an app from another build asks for itself anew.
- `--scene` begins at another moment: `cargo spool try --scene ran-out`. [Getting started](getting-started.md#5-look-at-another-moment) has more about it.
- `cargo spool pretend` runs only the printer, with the ports and the habits of a real one, for a service or for programs of your own. The last line it prints is the address of a page that lists everything it can be told: pull the USB stick, jam a spool, forget a command.

## Test a change

| After a change in | Run |
| --- | --- |
| Rust | `cargo test --workspace --all-features` and `cargo clippy --workspace --exclude spool-app --all-targets --all-features -- -D warnings` |
| `crates/app` | `cargo clippy --package spool-app --target wasm32-unknown-unknown -- -D warnings`, with `RUSTFLAGS="--cfg erase_components"` |
| A page, a style or a text | `cargo pack`, then `cargo look pages` and `cargo look touch` |
| `crates/guard`, `nix/` | `nix build .#checks.x86_64-linux.{rules,guard,wifi}`, and `nix/tests/release.nix` as its first lines say. They need Linux with KVM, or let CI do it |
| `models/` | `nix develop .#models --command models/check.sh` |
| Documents, scripts, workflows, dependencies | `nix develop .#checks --command tools/check.sh` |

**`cargo look pages`** opens every state of every page on six screens, in both looks, and checks what all pages have to keep: nothing is cut off or lies on the crease of an open phone, contrast is at least 4.5 : 1, nothing that can be pressed is smaller than 44 pixels, and every key has a name. The pictures go to `target/look`. `--only print-paused`, `--screen open` and `--in dark` pick some of them, `--letters 200` makes the text as large as Android can, and `--locale en-US` writes the time the American way.

**`cargo look touch`** uses the app with fingers: it presses, drags, flicks and pinches, and compares what the page does with where the finger is.

**Break it once.** A test that has never failed says little. Take out the rule that you have added and see whether the test notices. `models/check.sh` does that by itself with each rule of each model.

## Pictures and numbers

Everything in `docs/assets` is made by the program and not by hand, so it can be made again after a change:

```sh
packaging/fetch.sh texts target/texts.json    # the printer's own texts, once
cargo look speed --rounds 5 --save            # how fast the app is
cargo look memory --save                      # how much memory the service needs. It wants `cargo build --release --package spool`
cargo look draw --texts target/texts.json --photo docs/assets/chamber.jpg
```

`speed` and `memory` write into `docs/assets/numbers.json`. `draw` opens the pages for the pictures and makes the plots and the table in [Speed and feel](explanation/speed-and-feel.md) from those numbers. `--only hero` or `--only weight` draws a single one. Measure when the computer has nothing else to do, because the browser runs at a quarter of its speed and notices everything.

## Dependencies

- **Rust, TLA+ and Lean** are named by number in `rust-toolchain.toml`, `flake.lock` and `models/lean-toolchain`, and moved on by hand.
- **Libraries** come through Dependabot once a week, not before they are seven days old. `deny.toml` says which licenses are allowed. `wasm-bindgen` and `wasm-bindgen-cli-support` always have the same number.
- **go2rtc and the printer's texts** are in `packaging/parts.json`, each with its hash. `packaging/fetch.sh` lets nothing else through.
- **The size of the app** is the one that `cargo pack` prints. A library for the browser that costs more than it brings does not get in.

## Packages

CI makes and tries all of them for every pull request. For your own system it is quicker by hand:

```sh
cargo build --release --package spool
mkdir -p parts/linux-x86_64 && cp target/release/spool parts/linux-x86_64/
cargo pack --out parts/app
nix develop .#release --command sh -c 'packaging/notices.sh parts/notices.txt && packaging/build.sh parts dist'
```

Systems that have no folder in `parts` are left out. The programs of a release are linked statically (`--target x86_64-unknown-linux-musl`), so they run on every Linux. `packaging/linux/try-package.sh` installs a package, starts it, and removes it again. Run it in a container and not on your own computer.

## Make a release

1. In a branch: set `version` in `Cargo.toml` and run `cargo check`, so that `Cargo.lock` follows. Change it in the names of the files in `docs/install/` too, and `tools/check.sh` finds the ones that are left. In `CHANGELOG.md`, put the heading `## 0.2.0 -- 2027-01-31` below "Unreleased". `tools/changes.sh 0.2.0` prints what the page of the release will say, above the table from `packaging/release-page.md`.
2. Merge it like every other change.
3. Set the tag on `main`:

   ```sh
   git switch main && git pull
   git tag --sign v0.2.0 --message "SPOOL 0.2.0"
   git push origin v0.2.0
   ```

4. The workflow "Release" does the rest: it makes all packages and tries them, signs where they come from, pushes the container, and publishes the page. If the tag is not the version in `Cargo.toml`, or the changelog has nothing about it, it stops before that.
5. Give Homebrew the new formula, again through a pull request:

   ```sh
   gh release download v0.2.0 --pattern spool.rb --output Formula/spool.rb --clobber
   ```

A published release cannot be changed, and neither can its tag. If something is wrong with it, the next number mends it.
