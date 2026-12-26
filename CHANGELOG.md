# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.2.0]

### Fixed (some inputs that were accepted are now errors)

- A trailing comment became part of the relation, so a cycle went unnoticed.
- The source of a `LINK` was not checked.
- Two spaces shifted the arguments of `LINK`.
- `BIND` kept only the first word of its value.
- A dropped duplicate `BIND` was not reported in non-strict mode. Within one
  module the last `BIND` of a name now wins.
- Extra arguments and non-finite `TICK` values are refused.

## [0.1.0] - 2026-12-24

### Added

- Initial crates.io release.
- `.qm` file format parser (BIND/LINK/EFFECT/VIEW/TICK + comments).
- Module linker: dangling-link detection, depends_on cycle detection,
  duplicate-bind detection (strict mode).
- Strict and non-strict linking modes.
- Transitive closure of dependency graphs.
- Human-readable report rendering.
- 14 unit tests + 1 doctest.

[0.1.0]: https://github.com/SuperInstance/quilt-link/releases/tag/v0.1.0
