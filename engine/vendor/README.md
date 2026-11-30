# Vendored crates (patched)

Verbatim copies of crates.io releases, used through `[patch.crates-io]` in `../Cargo.toml`.
Every local change is marked with a `Tangent patch` comment; `grep -rn "Tangent patch"` lists them.
Why and how to upgrade: `../DECISIONS.md` D10.

| crate | version | patches |
|---|---|---|
| blitz-dom | 0.3.0-beta.6 | container queries: enable pref, answer `query_container_size` from the last layout, `invalidate_stale_container_queries`; `:has()`: enable pref, restyle relative-selector anchors on attribute/child-list changes; `external_iframe_loading` (the embedder loads iframes so frames get script) |
| stylo | 0.24.0 | parse `@container` and the `container` shorthand in servo builds when the pref is on |
