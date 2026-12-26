# quilt-link

A linker-level validator for Quilt `.qm` modules.

Layer 3 of the [Quilt polyformalism](https://github.com/SuperInstance/quilt-core):
the 5 opcodes (BIND, LINK, EFFECT, VIEW, TICK) materialize as symbols with
typed references at the module level. This linker catches **dangling LINKs**
and **dependency cycles** at compile time — before any runtime cost is paid.

## The .qm file format

```text
BIND name value
LINK from to relation
EFFECT target forward_fn inverse_fn
VIEW target viewer
TICK dt
# comments allowed
```

A comment is a `#` at the start of a line or after a space, outside double
quotes. A `BIND` value is the rest of the line. Both ends of a `LINK` must be
bound, and extra arguments are an error.

## What the linker catches

- **DanglingLinkError** — a LINK points to a name no module BINDs
- **CycleError** — a `depends_on` relation forms a cycle
- **DuplicateBindError** — the same name is BIND'd in two modules (strict mode)

## Usage

```rust
use quilt_link::{parse_qm, link_modules};

let src = "\
BIND bathy:0 4.2
BIND tide:current 0.0
LINK bathy:0 tide:current depends_on
TICK 1.0
";
let module = parse_qm("demo.qm", src).unwrap();
let report = link_modules(&[module], true).unwrap();
assert!(report.is_clean());
```

## Ecosystem

| Layer | Crate | Purpose |
|-------|-------|---------|
| 0 | quilt-subleq, quilt-vm, quilt-rust-vibe, quilt-edge-arch | Substrates |
| 1 | [quilt-core](https://crates.io/crates/quilt-core) | Cell/Fabric traits |
| 1.5 | [quilt-adapters](https://crates.io/crates/quilt-adapters) | Substrate adapters |
| 2 | quilt-types | Typed declarations |
| 3 | **quilt-link** | This crate — .qm linker |
| 4 | quilt-opt | Algebraic optimizer |

## Version history

| Version | Released | What changed |
|---|---|---|
| 0.2.0 | see crates.io | Stricter parsing: comments, spacing and full values. Unbound link sources and dropped binds are reported. |
| 0.1.0 | see crates.io | First release. |

## License

MIT
