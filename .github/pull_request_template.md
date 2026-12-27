## What changes, and why

<!-- What was wrong or missing, and what is different now. Closes #... -->

## How it was checked

<!-- The commands you ran and what they said. Say so if you tried it with a real printer: which model? -->

## Before you ask for a review

- [ ] The title is a [conventional commit](https://www.conventionalcommits.org), such as `fix(guard): count tries over IPv6`. It becomes the one commit on `main`
- [ ] `cargo fmt --all`, `cargo clippy` and `cargo test --workspace` are clean
- [ ] What it does differently has a test that fails without it
- [ ] For a page: `cargo look pages` and `cargo look touch` are clean, and pictures of before and after are here
- [ ] For the guard: the rules still hold in `nix build .#checks.x86_64-linux.guard`, and `models/` still says what the program does
- [ ] `docs/` and `CHANGELOG.md` say the same as the program
- [ ] There is no access code, serial number, address or host name of yours in it
