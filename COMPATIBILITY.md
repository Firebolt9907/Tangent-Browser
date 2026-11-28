# Web compatibility — Tangent engine

Applies to the experimental Tangent engine only. The production browser uses GeckoView and has
Gecko's compatibility. Legend: **tested** (automated test in `engine/crates/tangent-engine/tests`),
**works** (inherited from a reused component and seen working in the PoC render, not
individually tested by us), **no** (not implemented — the engine refuses or reports it).

| Area | Status | Notes |
|---|---|---|
| HTML parsing (html5ever, spec tree builder) | works | Full parser; only what layout/paint consume is exercised. |
| CSS cascade, selectors, inheritance, `var()` (Stylo) | works | Same style engine as Firefox. |
| `background-color`, block box layout, margins | tested | |
| Viewport-relative sizes, resize relayout | tested | `%` width re-resolves on resize. |
| Flexbox | works | Taffy; seen in PoC render. Grid: Taffy supports it, untested here. |
| Floats | no | Blitz `floats` feature not enabled yet. |
| Text shaping, wrapping, bold/italic, system fonts | tested (basic) | Parley + fontique Android `fonts.xml` backend. Complex scripts feature not enabled. |
| `linear-gradient`, `border-radius`, `box-shadow` | works | Seen in PoC render. |
| Device pixel ratio | tested | CSS px → physical px. |
| Root viewport scrolling, clamping | tested | Scroll frames repaint only the exposed strip; fixed/sticky pages repaint fully (BENCHMARKS.md). |
| Nested scroll containers (`overflow: scroll`) | no | Blitz supports it; not wired to touch input yet. |
| Link activation (tap → `<a href>` → navigation) | tested | Resolved against the base URL; navigation policy is the host's. |
| Forms, focus, text input, IME | no | |
| Images | no | No net provider; packaged images not wired yet. |
| `<link rel=stylesheet>`, `@import`, `@font-face` | no | No resource loading yet. |
| Network (`http:`, `https:`) | no | **Refused** with an explicit message (`TangentUrlPolicy`). |
| JavaScript / WebAssembly | no | `javascript:` refused; `<script>` not executed. |
| Pinch zoom | no | |
| Accessibility tree | no | Blitz has AccessKit support (feature off); Android bridge not built. |
| Media (audio/video) | no | Planned via MediaCodec. |
| Storage, cookies | no | |
