# Development

## Build from source

Install a stable [Rust toolchain](https://rustup.rs/), clone the repository, and run these commands from the repository root.

```sh
cargo build --release --locked
./target/release/bookconv convert book.epub book.md
```

On Windows PowerShell, invoke `.\target\release\bookconv.exe`.

## Browser development

After building the CLI, use Node.js 24 or later and run `node web/server.mjs` from the repository root. The server listens on loopback and needs no npm packages at runtime.

The browser tests need Python 3, `unzip`, the [pinned EPUB corpus](corpus/README.md), and the [pinned Kindle fixtures](tests/KINDLE.md). Run these commands from the repository root after restoring the fixtures.

```sh
cd web
npm ci
npm test
npx playwright install
npm run test:e2e
```

On Linux, use `npx playwright install --with-deps` to install the browser system dependencies. [Browser interface checks](https://github.com/bookconv/bookconv/actions/workflows/web-checks.yml) run the server and browser suites.

## Tests and benchmarks

Run the Rust suite with `cargo test --locked`. The [Kindle fixture guide](tests/KINDLE.md) covers tests that use the external libmobi samples. [GitHub Actions](https://github.com/bookconv/bookconv/actions/workflows/conversion-checks.yml) runs the Rust suite and pinned Kindle fixture checks.

- [Performance benchmark setup](bench/README.md)
- [Content fidelity audit](bench/FIDELITY.md)
- [Pinned corpus and restore instructions](corpus/README.md)
