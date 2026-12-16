# Development

## Build from source

Install a stable [Rust toolchain](https://rustup.rs/), clone the repository, and run these commands from the repository root.

```sh
cargo build --release --locked
./target/release/bookconv convert book.epub book.md
```

On Windows PowerShell, invoke `.\target\release\bookconv.exe`.

## Tests and benchmarks

Run the Rust suite with `cargo test --locked`. The [Kindle fixture guide](tests/KINDLE.md) covers tests that use the external libmobi samples. [GitHub Actions](https://github.com/bookconv/bookconv/actions/workflows/conversion-checks.yml) runs the Rust suite and pinned Kindle fixture checks.

- [Performance benchmark setup](bench/README.md)
- [Content fidelity audit](bench/FIDELITY.md)
- [Pinned corpus and restore instructions](corpus/README.md)
