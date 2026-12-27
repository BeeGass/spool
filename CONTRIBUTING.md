# Contributing

Thank you for wanting to help. What helps most right now is **a report from a real printer**: the tests only know one made of software. [Tell what worked and what did not](https://github.com/BeeGass/spool/issues/new?template=printer.yml), also if everything did.

For a mistake or an idea, open an issue first if the change is larger than a few lines. Something that the printer or a stranger could abuse goes [through the private form](SECURITY.md) and not into an issue.

## Set it up

```sh
git clone https://github.com/BeeGass/spool && cd spool
nix develop            # Rust, go2rtc, ffmpeg, binaryen and esbuild, in the right versions
cargo pack             # builds the app for the browser into target/app
cargo spool try --open # the console with a printer made of software
```

Without Nix, [rustup](https://rustup.rs) reads `rust-toolchain.toml` by itself, and the other four programs have to be on the `PATH`. [Development](docs/development.md) says what is where, and how to test each part.

## Before you open a pull request

```sh
cargo fmt --all
cargo clippy --workspace --exclude spool-app --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
nix develop .#checks --command tools/check.sh   # documents, scripts, workflows, licenses
```

If a page has changed, `cargo look pages` and `cargo look touch` as well. They open every page in Chrome on six screens and use the app with fingers.

## How a change gets in

`main` is protected, and that holds for the maintainer too: every change comes through a pull request.

1. **Branch or fork from `main`.** One change to a pull request.
2. **The title is a [conventional commit](https://www.conventionalcommits.org)**, such as `fix(guard): count tries over IPv6`. The types are `feat`, `fix`, `perf`, `refactor`, `test`, `docs`, `build`, `ci`, `chore` and `revert`, the scope is the folder under `crates/`, or `nix`, `packaging` or `models`.
3. **The check named `CI` has to be green.** It stands for all others: tests on Linux, macOS and Windows, every page in Chrome, the models and proofs, the guard in virtual machines, and each package installed once on its own system.
4. **A code owner approves it.** Another push takes the approval back, every conversation has to be resolved, and the branch has to be up to date with `main`.
5. **It becomes one commit.** The title and the description of the pull request are its message, and GitHub signs it. So the commits in your branch need neither a signature nor a tidy history.

Tags that begin with `v` can only be made by the maintainer, and a published release cannot be changed afterwards.

## What has to stay true

These are the promises to the people who use it. A pull request that breaks one of them needs a very good reason.

- **The printer talks to the console and to nothing else.** Whoever changes the rules of the guard changes [`models/`](models/README.md) first, and says in the pull request what the model checker found.
- **The app shows what the printer has confirmed.** A press is a request. "Paused" stands on the page when the printer says so.
- **Nothing starts by itself.** No upload, restart or lost connection begins a print, and somebody looks at the bed every time.
- **The service decides, not the page.** A lock that only the app knows is no lock.
- **The app loads nothing from elsewhere,** and its program, scripts and styles stay under 300,000 bytes. `cargo pack` stops above that.
- **Every sentence on a page is one that somebody would say.** Those that depend on the printer are in `crates/core/src/texts.rs`, so an alert and a page say the same.
- **Documents change together with the program**, and `CHANGELOG.md` gets a line under "Unreleased".

Never put an access code, a serial number, or an address or name from your own network into a test, a picture or an issue. The tests use `12345678`, `20P9AA000000001` and the addresses that are reserved for examples.

By contributing you agree that your work is published under the [MIT license](LICENSE). Everybody here follows the [code of conduct](CODE_OF_CONDUCT.md).
