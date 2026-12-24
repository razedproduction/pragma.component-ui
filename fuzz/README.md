# PSS fuzz targets

This is a standalone cargo-fuzz workspace and is intentionally excluded from the main workspace.
It contains two targets:

- `pss_parse` parses arbitrary UTF-8 stylesheets and exercises variable resolution on sheets that
  parse successfully.
- `pss_variables` exercises `StyleVariables::resolve_value` with arbitrary UTF-8 values, including
  recursive references and fallbacks.

Install `cargo-fuzz`, then run bounded campaigns from the repository root:

```sh
cargo fuzz run pss_parse -- -max_total_time=60 -max_len=16384
cargo fuzz run pss_variables -- -max_total_time=60 -max_len=16384
```

Seeds live in `fuzz/corpus/<target>/`. Minimized crashes are written to `fuzz/artifacts/`; convert
each discovered bug into a deterministic unit test before treating it as fixed. Keep the
`fuzz/Cargo.lock` file so the standalone harness uses reproducible dependencies.

For a compile and seed smoke check without cargo-fuzz instrumentation:

```sh
cargo check --manifest-path fuzz/Cargo.toml --bins
cargo run --manifest-path fuzz/Cargo.toml --bin pss_parse -- fuzz/corpus/pss_parse -runs=100
cargo run --manifest-path fuzz/Cargo.toml --bin pss_variables -- fuzz/corpus/pss_variables -runs=100
```

The smoke check executes the seed corpus but does not provide coverage-guided fuzzing. Use the
`cargo fuzz` commands for actual campaigns. CI runs both targets for 30 seconds each on Linux and
uploads `fuzz/artifacts/` when a campaign fails.
