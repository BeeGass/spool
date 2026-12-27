# For programs that write code

SPOOL is a private console for one Bambu Lab X2D: a service in Rust, an app that is compiled for the browser, and a guard for Linux that keeps the printer off every network. [Development](docs/development.md) says what is where and how each part is tested, [Contributing](CONTRIBUTING.md) how a change gets in. This page has the short form, and what is easy to get wrong.

## Commands

```sh
nix develop              # every program in the right version. Prefix single commands with `nix develop --command`
cargo pack               # the app, into target/app. Needed before the next three
cargo spool try --open   # the console with a printer made of software. Nothing of it is real
cargo look pages         # every page in Chrome, pictures in target/look
cargo look touch         # the app, used with fingers

cargo fmt --all
cargo clippy --workspace --exclude spool-app --all-targets --all-features -- -D warnings
RUSTFLAGS="--cfg erase_components" cargo clippy --package spool-app --target wasm32-unknown-unknown -- -D warnings
cargo test --workspace --all-features

nix develop .#checks --command tools/check.sh       # documents, scripts, workflows, licenses
nix develop .#models --command models/check.sh 4    # the models and proofs, about a minute
```

## What must stay true

1. The printer talks to the console and to nothing else. A change of `crates/guard/files/rules.nft` begins in `models/`.
2. The page shows what the printer has reported, never what somebody has pressed.
3. Nothing starts a print but the key Start print, after somebody has ticked "The bed is clear".
4. The service enforces every lock. The app only draws them.
5. A command reaches the printer within ten seconds or never.
6. The app loads nothing from elsewhere and stays under the limit that `cargo pack` checks.

[Safety](docs/explanation/safety.md) has the reasons and all the others.

## What is easy to get wrong

- **Service and app only understand each other if both come from the same `core`.** After a change in `crates/core` or `crates/app`, run `cargo pack` before you look at a page.
- **`core` has no clock and no network.** Pass the time in, and test without waiting.
- **The tests of `spool-core` need `--all-features`**, and those of `spool-server` need ffmpeg and go2rtc on the `PATH`.
- **`crates/guard/saved/table.json` is what `nft` has printed.** Do not edit it by hand, and do not read all of it. `rg` through the repository without it.
- **`spool-guard setup` changes the network of the computer that it runs on.** Do not run it, and do not install a package from here outside of a container or a virtual machine. `nix build .#checks.x86_64-linux.guard` tests all of it in virtual machines.
- **No test talks to a real printer.** `crates/pretend` is one made of software, and it can be told to do nearly everything wrong. If a real one behaves differently, teach it that first.
- **Each byte of the app counts.** Before you add a library to `crates/app`, look at what `cargo pack` prints with and without it. `crates/app/src/borrowed.rs` has what the browser does for free.

## How things are written

- Rust: errors are types with `thiserror`, a `match` names every case, no `unwrap` outside of tests, and no `#[allow]` in place of a mended warning. A comment says why and not what.
- A mended mistake comes with a test that fails without the mend.
- Words on a page and in the documents are plain, short sentences, without emojis. The **server** is the computer that SPOOL runs on, the **console** is the service with its app, the **guard** is the part that runs as root, with a **watcher** and a **helper**.
- In Markdown, a paragraph is one line.
- `docs/` and `CHANGELOG.md` change together with the program.
- The title of a pull request is a [conventional commit](https://www.conventionalcommits.org), such as `fix(guard): count tries over IPv6`.
- Access codes, serial numbers and addresses are always the made-up ones: `12345678`, `20P9AA000000001`, and what is reserved for examples.
