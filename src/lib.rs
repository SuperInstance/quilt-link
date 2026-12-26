//! # quilt-link
//!
//! A linker-level validator for Quilt `.qm` modules.
//!
//! Layer 3 of the polyformalism: the 5 opcodes (BIND, LINK, EFFECT, VIEW,
//! TICK) materialize as symbols with typed references at the module level.
//! The linker catches **dangling LINKs** and **dependency cycles** at
//! compile time, before any runtime cost is paid.
//!
//! ## The .qm file format
//!
//! One declaration per line, `#` starts a comment:
//!
//! ```text
//! BIND name value
//! LINK from to relation
//! EFFECT target forward_fn inverse_fn
//! VIEW target viewer
//! TICK dt
//! # comments allowed
//! ```
//!
//! ## What the linker catches
//!
//! - **DanglingLinkError** — a LINK points to a name no module BINDs
//! - **CycleError** — a `depends_on` relation forms a cycle
//! - **DuplicateBindError** — the same name is BIND'd in two modules (strict mode)
//!
//! ## Example
//!
//! ```
//! use quilt_link::{parse_qm, link_modules, LinkError};
//!
//! let src = "\
//! BIND bathy:0 4.2
//! BIND tide:current 0.0
//! LINK bathy:0 tide:current depends_on
//! TICK 1.0
//! ";
//! let module = parse_qm("demo.qm", src).unwrap();
//! let report = link_modules(&[module], true).unwrap();
//! assert_eq!(report.total_binds(), 2);
//! assert_eq!(report.total_links(), 1);
//! assert!(report.errors.is_empty());
//! ```
//!
//! ## The polyformalism context
//!
//! This crate operates on the *declaration* layer, not the *runtime*
//! layer. It validates `.qm` files before they are materialized into
//! a running cell fabric. For the runtime traits, see `quilt-core`. For
//! substrate adapters, see `quilt-adapters`.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::Path;

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

/// Base error type for all link failures.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkError {
    /// A LINK points to a name that no module BINDs.
    DanglingLink(String),
    /// A `depends_on` relation forms a cycle.
    Cycle(Vec<String>),
    /// The same name is BIND'd in two different modules (strict mode).
    DuplicateBind(String, String, String),
    /// A .qm file could not be parsed.
    Parse(String),
}

impl fmt::Display for LinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DanglingLink(msg) => write!(f, "dangling link: {msg}"),
            Self::Cycle(path) => {
                write!(f, "dependency cycle: {} -> {}", path.join(" -> "), path[0])
            }
            Self::DuplicateBind(name, mod_a, mod_b) => {
                write!(f, "duplicate BIND: {name} in both {mod_a} and {mod_b}")
            }
            Self::Parse(msg) => write!(f, "parse error: {msg}"),
        }
    }
}

impl std::error::Error for LinkError {}

// ---------------------------------------------------------------------------
// Module representation
// ---------------------------------------------------------------------------

/// A parsed .qm module.
#[derive(Debug, Clone)]
pub struct Module {
    /// The module name (derived from the file stem).
    pub name: String,
    /// BIND declarations: name -> value.
    pub binds: Vec<(String, String)>,
    /// LINK declarations: (from, to, relation).
    pub links: Vec<(String, String, String)>,
    /// EFFECT declarations: (target, forward_name, inverse_name).
    pub effects: Vec<(String, String, String)>,
    /// VIEW declarations: (target, viewer).
    pub views: Vec<(String, String)>,
    /// TICK declarations: dt values.
    pub ticks: Vec<f64>,
}

impl Module {
    /// Create an empty module with the given name.
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_string(),
            binds: Vec::new(),
            links: Vec::new(),
            effects: Vec::new(),
            views: Vec::new(),
            ticks: Vec::new(),
        }
    }

    /// Add a BIND declaration.
    pub fn bind(&mut self, name: &str, value: &str) -> &mut Self {
        self.binds.push((name.to_string(), value.to_string()));
        self
    }

    /// Add a LINK declaration.
    pub fn link(&mut self, from: &str, to: &str, relation: &str) -> &mut Self {
        self.links
            .push((from.to_string(), to.to_string(), relation.to_string()));
        self
    }

    /// Add an EFFECT declaration.
    pub fn effect(&mut self, target: &str, forward: &str, inverse: &str) -> &mut Self {
        self.effects
            .push((target.to_string(), forward.to_string(), inverse.to_string()));
        self
    }

    /// Add a VIEW declaration.
    pub fn view(&mut self, target: &str, viewer: &str) -> &mut Self {
        self.views.push((target.to_string(), viewer.to_string()));
        self
    }

    /// Add a TICK declaration.
    pub fn tick(&mut self, dt: f64) -> &mut Self {
        self.ticks.push(dt);
        self
    }
}

// ---------------------------------------------------------------------------
// Parser
// ---------------------------------------------------------------------------

/// Cut a comment: a `#` at the start of the line or after white space, unless
/// it is inside double quotes.
fn strip_comment(line: &str) -> &str {
    let mut quoted = false;
    let mut after_space = true;
    for (i, c) in line.char_indices() {
        if c == '"' {
            quoted = !quoted;
        } else if c == '#' && after_space && !quoted {
            return &line[..i];
        }
        after_space = c.is_whitespace();
    }
    line
}

fn after_two_words(line: &str) -> &str {
    let mut rest = line;
    for _ in 0..2 {
        rest = rest.trim_start();
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        rest = &rest[end..];
    }
    rest.trim()
}

/// Parse a .qm source string into a Module.
///
/// The `source_name` is used in error messages (typically the file path).
pub fn parse_qm(source_name: &str, src: &str) -> Result<Module, LinkError> {
    let name = Path::new(source_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(source_name)
        .to_string();

    let mut module = Module::new(&name);

    for (lineno, raw) in src.lines().enumerate() {
        let line = strip_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        let tokens: Vec<&str> = line.split_whitespace().collect();
        if tokens.len() < 2 {
            return Err(LinkError::Parse(format!(
                "{source_name}:{}: too few tokens: {raw:?}",
                lineno + 1
            )));
        }
        let op = tokens[0].to_uppercase();
        let most = match op.as_str() {
            "LINK" | "EFFECT" => 4,
            "VIEW" => 3,
            "TICK" => 2,
            _ => usize::MAX,
        };
        if tokens.len() > most {
            return Err(LinkError::Parse(format!(
                "{source_name}:{}: too many arguments for {op}: {raw:?}",
                lineno + 1
            )));
        }
        match op.as_str() {
            "BIND" => {
                // The value is the rest of the line, spaces and all.
                let value = after_two_words(line);
                module.bind(tokens[1], value);
            }
            "LINK" => {
                if tokens.len() < 4 {
                    return Err(LinkError::Parse(format!(
                        "{source_name}:{}: LINK needs 3 args: from to relation",
                        lineno + 1
                    )));
                }
                module.link(tokens[1], tokens[2], tokens[3]);
            }
            "EFFECT" => {
                if tokens.len() < 4 {
                    return Err(LinkError::Parse(format!(
                        "{source_name}:{}: EFFECT needs 3 args: target fwd inv",
                        lineno + 1
                    )));
                }
                module.effect(tokens[1], tokens[2], tokens[3]);
            }
            "VIEW" => {
                if tokens.len() < 3 {
                    return Err(LinkError::Parse(format!(
                        "{source_name}:{}: VIEW needs 2 args: target viewer",
                        lineno + 1
                    )));
                }
                module.view(tokens[1], tokens[2]);
            }
            "TICK" => {
                let dt: f64 = tokens[1].parse().map_err(|_| {
                    LinkError::Parse(format!(
                        "{source_name}:{}: TICK dt must be a float, got {:?}",
                        lineno + 1,
                        tokens[1]
                    ))
                })?;
                if !dt.is_finite() {
                    return Err(LinkError::Parse(format!(
                        "{source_name}:{}: TICK dt must be finite",
                        lineno + 1
                    )));
                }
                module.tick(dt);
            }
            _ => {
                return Err(LinkError::Parse(format!(
                    "{source_name}:{}: unknown op: {op}",
                    lineno + 1
                )));
            }
        }
    }

    Ok(module)
}

// ---------------------------------------------------------------------------
// Link report
// ---------------------------------------------------------------------------

/// The result of linking a set of modules.
#[derive(Debug, Clone)]
pub struct LinkReport {
    /// Names of all modules that were linked.
    pub modules: Vec<String>,
    /// All BINDs across all modules: name -> (module_name, value).
    pub all_binds: HashMap<String, (String, String)>,
    /// All LINKs that resolved successfully.
    pub all_links: Vec<ResolvedLink>,
    /// Non-fatal errors (populated when strict = false).
    pub errors: Vec<LinkError>,
}

/// A link that was successfully resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedLink {
    /// The module containing the LINK declaration.
    pub from_module: String,
    /// The module containing the BIND for the target.
    pub to_module: String,
    /// The source cell name.
    pub from: String,
    /// The target cell name.
    pub to: String,
    /// The relation.
    pub relation: String,
}

impl LinkReport {
    /// Total number of BIND declarations across all modules.
    pub fn total_binds(&self) -> usize {
        self.all_binds.len()
    }

    /// Total number of resolved LINK declarations.
    pub fn total_links(&self) -> usize {
        self.all_links.len()
    }

    /// Whether the link was clean (no errors).
    pub fn is_clean(&self) -> bool {
        self.errors.is_empty()
    }
}

// ---------------------------------------------------------------------------
// Linker
// ---------------------------------------------------------------------------

/// Link a set of modules, validating cross-module references.
///
/// When `strict` is true, the first error is returned as `Err`.
/// When `strict` is false, all errors are collected in the report.
pub fn link_modules(modules: &[Module], strict: bool) -> Result<LinkReport, LinkError> {
    let mut report = LinkReport {
        modules: modules.iter().map(|m| m.name.clone()).collect(),
        all_binds: HashMap::new(),
        all_links: Vec::new(),
        errors: Vec::new(),
    };

    // Pass 1: register all BINDs.
    for m in modules {
        for (name, value) in &m.binds {
            if let Some((existing_mod, existing)) = report.all_binds.get_mut(name) {
                if existing_mod == &m.name {
                    // Binding again in one module is allowed: the last wins.
                    existing.clone_from(value);
                } else {
                    let err = LinkError::DuplicateBind(
                        name.clone(),
                        existing_mod.clone(),
                        m.name.clone(),
                    );
                    if strict {
                        return Err(err);
                    }
                    report.errors.push(err);
                }
            } else {
                report
                    .all_binds
                    .insert(name.clone(), (m.name.clone(), value.clone()));
            }
        }
    }

    // Pass 2: resolve all LINKs.
    for m in modules {
        for (from, to, relation) in &m.links {
            if !report.all_binds.contains_key(from) {
                let err = LinkError::DanglingLink(format!(
                    "DANGLING LINK in {}: source {from} of --{relation}--> {to} is not BIND'd anywhere",
                    m.name
                ));
                if strict {
                    return Err(err);
                }
                report.errors.push(err);
            }
            if let Some((to_mod, _)) = report.all_binds.get(to) {
                report.all_links.push(ResolvedLink {
                    from_module: m.name.clone(),
                    to_module: to_mod.clone(),
                    from: from.clone(),
                    to: to.clone(),
                    relation: relation.clone(),
                });
            } else {
                let msg = format!(
                    "DANGLING LINK in {}: {from} --{relation}--> {to} (not BIND'd anywhere)",
                    m.name
                );
                let err = LinkError::DanglingLink(msg);
                if strict {
                    return Err(err);
                }
                report.errors.push(err);
            }
        }
    }

    // Pass 3: cycle detection in depends_on relations.
    let dep_graph = build_dep_graph(&report);
    if let Some(cycle) = find_cycle(&dep_graph) {
        let err = LinkError::Cycle(cycle);
        if strict {
            return Err(err);
        }
        report.errors.push(err);
    }

    Ok(report)
}

// ---------------------------------------------------------------------------
// Transitive closure
// ---------------------------------------------------------------------------

/// Compute the transitive closure of the depends_on dependency graph.
///
/// Returns a map from each cell name to the sorted list of all cells it
/// transitively depends on.
pub fn transitive_closure(report: &LinkReport) -> HashMap<String, Vec<String>> {
    let mut deps: HashMap<String, HashSet<String>> = HashMap::new();
    for link in &report.all_links {
        if link.relation == "depends_on" {
            deps.entry(link.from.clone())
                .or_default()
                .insert(link.to.clone());
        }
    }

    // Floyd-Warshall style propagation.
    let keys: Vec<String> = deps.keys().cloned().collect();
    for k in &keys {
        let k_deps = match deps.get(k) {
            Some(d) => d.clone(),
            None => continue,
        };
        for i in &keys {
            if deps.get(i).is_some_and(|d| d.contains(k)) {
                if let Some(d) = deps.get_mut(i) {
                    for dep in &k_deps {
                        d.insert(dep.clone());
                    }
                }
            }
        }
    }

    deps.into_iter()
        .map(|(k, v)| {
            (k, {
                let mut sorted: Vec<String> = v.into_iter().collect();
                sorted.sort();
                sorted
            })
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Report rendering
// ---------------------------------------------------------------------------

/// Render a human-readable link report.
pub fn render_report(report: &LinkReport) -> String {
    let mut lines = vec![
        "=".repeat(60),
        "Quilt Module Link Report".to_string(),
        "=".repeat(60),
        String::new(),
        format!("Modules linked: {}", report.modules.len()),
    ];
    for m in &report.modules {
        lines.push(format!("  - {m}"));
    }
    lines.push(String::new());
    lines.push(format!("Total BINDs: {}", report.all_binds.len()));
    let mut binds: Vec<_> = report.all_binds.iter().collect();
    binds.sort_by_key(|(name, _)| name.as_str());
    for (name, (mod_name, value)) in binds {
        lines.push(format!("  {name:30} = {value:20}  in {mod_name}"));
    }
    lines.push(String::new());
    lines.push(format!("Total LINKs: {}", report.all_links.len()));
    for link in &report.all_links {
        lines.push(format!(
            "  {:20} --{:<15}--> {:20}  ({} -> {})",
            link.from, link.relation, link.to, link.from_module, link.to_module
        ));
    }
    lines.push(String::new());
    if report.errors.is_empty() {
        lines.push("No errors. Module graph is sound.".to_string());
    } else {
        lines.push(format!("ERRORS: {}", report.errors.len()));
        for e in &report.errors {
            lines.push(format!("  ! {e}"));
        }
    }
    lines.join("\n")
}

// ---------------------------------------------------------------------------
// Internal helpers
// ---------------------------------------------------------------------------

fn build_dep_graph(report: &LinkReport) -> HashMap<String, Vec<String>> {
    let mut graph: HashMap<String, Vec<String>> = HashMap::new();
    for link in &report.all_links {
        if link.relation == "depends_on" {
            graph
                .entry(link.from.clone())
                .or_default()
                .push(link.to.clone());
        }
    }
    graph
}

/// Iterative DFS cycle detection. Returns the cycle path if found.
fn find_cycle(graph: &HashMap<String, Vec<String>>) -> Option<Vec<String>> {
    #[derive(Clone, Copy, PartialEq)]
    enum Color {
        White,
        Gray,
        Black,
    }

    let mut color: HashMap<String, Color> = HashMap::new();
    for node in graph.keys() {
        color.insert(node.clone(), Color::White);
    }

    // We need to track the DFS path for cycle reporting.
    // Iterative DFS with an explicit stack.
    for start in graph.keys() {
        let start = start.clone();
        if color[&start] != Color::White {
            continue;
        }
        let mut stack: Vec<(String, usize)> = vec![(start.clone(), 0)];
        let mut path: Vec<String> = vec![start.clone()];
        color.insert(start.clone(), Color::Gray);

        while let Some((node, child_idx)) = stack.last().cloned() {
            let neighbors = match graph.get(&node) {
                Some(n) => n,
                None => {
                    color.insert(node, Color::Black);
                    stack.pop();
                    path.pop();
                    continue;
                }
            };

            if child_idx < neighbors.len() {
                let neighbor = &neighbors[child_idx];
                stack.last_mut().unwrap().1 += 1;
                match color.get(neighbor) {
                    Some(Color::Gray) => {
                        // Found a cycle. Extract from path.
                        let cycle_start = path.iter().position(|n| n == neighbor).unwrap();
                        let cycle: Vec<String> = path[cycle_start..].to_vec();
                        return Some(cycle);
                    }
                    Some(Color::White) | None => {
                        color.insert(neighbor.clone(), Color::Gray);
                        path.push(neighbor.clone());
                        stack.push((neighbor.clone(), 0));
                    }
                    Some(Color::Black) => {}
                }
            } else {
                color.insert(node, Color::Black);
                stack.pop();
                path.pop();
            }
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_simple_module() {
        let src = "\
# demo module
BIND bathy:0 4.2
BIND tide:current 0.0
LINK bathy:0 tide:current depends_on
EFFECT counter inc dec
VIEW bathy:0 anyone
TICK 1.0
";
        let m = parse_qm("demo.qm", src).unwrap();
        assert_eq!(m.name, "demo");
        assert_eq!(m.binds.len(), 2);
        assert_eq!(m.links.len(), 1);
        assert_eq!(m.effects.len(), 1);
        assert_eq!(m.views.len(), 1);
        assert_eq!(m.ticks.len(), 1);
        assert!((m.ticks[0] - 1.0).abs() < f64::EPSILON);
    }

    #[test]
    fn parse_skips_comments_and_blanks() {
        let src = "\
# comment

BIND a 1
# another comment
BIND b 2
";
        let m = parse_qm("test.qm", src).unwrap();
        assert_eq!(m.binds.len(), 2);
    }

    #[test]
    fn parse_error_too_few_tokens() {
        let src = "BIND";
        assert!(parse_qm("bad.qm", src).is_err());
    }

    #[test]
    fn parse_error_unknown_op() {
        let src = "FROBNICATE a b";
        assert!(parse_qm("bad.qm", src).is_err());
    }

    #[test]
    fn link_clean() {
        let mut a = Module::new("a");
        a.bind("x", "1").link("x", "y", "depends_on");
        let mut b = Module::new("b");
        b.bind("y", "2");
        let report = link_modules(&[a, b], true).unwrap();
        assert_eq!(report.total_binds(), 2);
        assert_eq!(report.all_links.len(), 1);
        assert!(report.is_clean());
    }

    #[test]
    fn link_dangling() {
        let mut a = Module::new("a");
        a.bind("x", "1").link("x", "missing", "depends_on");
        let err = link_modules(&[a], true).unwrap_err();
        assert!(matches!(err, LinkError::DanglingLink(_)));
    }

    #[test]
    fn link_dangling_nonstrict() {
        let mut a = Module::new("a");
        a.bind("x", "1").link("x", "missing", "depends_on");
        let report = link_modules(&[a], false).unwrap();
        assert_eq!(report.errors.len(), 1);
        assert!(matches!(&report.errors[0], LinkError::DanglingLink(_)));
    }

    #[test]
    fn link_cycle_detected() {
        let mut a = Module::new("a");
        a.bind("x", "1")
            .bind("y", "2")
            .link("x", "y", "depends_on")
            .link("y", "x", "depends_on");
        let err = link_modules(&[a], true).unwrap_err();
        match err {
            LinkError::Cycle(path) => {
                assert_eq!(path.len(), 2);
                assert!(path.contains(&"x".to_string()));
                assert!(path.contains(&"y".to_string()));
            }
            other => panic!("expected Cycle, got {other:?}"),
        }
    }

    #[test]
    fn link_no_cycle_in_other_relations() {
        // cycles in non-depends_on relations are NOT errors
        let mut a = Module::new("a");
        a.bind("x", "1")
            .bind("y", "2")
            .link("x", "y", "in")
            .link("y", "x", "in");
        let report = link_modules(&[a], true).unwrap();
        assert!(report.is_clean());
    }

    #[test]
    fn link_duplicate_bind_strict() {
        let mut a = Module::new("a");
        a.bind("x", "1");
        let mut b = Module::new("b");
        b.bind("x", "2");
        assert!(link_modules(&[a, b], true).is_err());
    }

    #[test]
    fn link_duplicate_bind_same_module_ok() {
        // re-binding the same name in the SAME module is allowed
        let mut a = Module::new("a");
        a.bind("x", "1").bind("x", "2");
        let report = link_modules(&[a], true).unwrap();
        assert!(report.is_clean());
        assert_eq!(report.total_binds(), 1);
    }

    #[test]
    fn transitive_closure_basic() {
        let mut a = Module::new("a");
        a.bind("x", "1")
            .bind("y", "2")
            .bind("z", "3")
            .link("x", "y", "depends_on")
            .link("y", "z", "depends_on");
        let report = link_modules(&[a], true).unwrap();
        let closure = transitive_closure(&report);
        assert_eq!(closure["x"], vec!["y".to_string(), "z".to_string()]);
        assert_eq!(closure["y"], vec!["z".to_string()]);
        assert!(!closure.contains_key("z"));
    }

    #[test]
    fn render_report_clean() {
        let mut a = Module::new("demo");
        a.bind("hello", "1")
            .bind("world", "2")
            .link("hello", "world", "depends_on");
        let report = link_modules(&[a], true).unwrap();
        let text = render_report(&report);
        assert!(text.contains("Quilt Module Link Report"));
        assert!(text.contains("No errors"));
        assert!(text.contains("hello"));
    }

    #[test]
    fn render_report_with_errors() {
        let mut a = Module::new("demo");
        a.bind("hello", "1").link("hello", "ghost", "depends_on");
        let report = link_modules(&[a], false).unwrap();
        let text = render_report(&report);
        assert!(text.contains("ERRORS: 1"));
        assert!(text.contains("DANGLING LINK"));
    }
}

#[cfg(test)]
mod reader_fault_tests {
    use super::*;

    fn parse(src: &str) -> Module {
        parse_qm("m.qm", src).unwrap()
    }

    #[test]
    fn trailing_comment_does_not_hide_a_cycle() {
        let m = parse("BIND a 1\nBIND b 2\nLINK a b depends_on\nLINK b a depends_on # back");
        assert!(matches!(link_modules(&[m], true), Err(LinkError::Cycle(_))));
    }

    #[test]
    fn link_source_must_be_bound() {
        let m = parse("BIND b 2\nLINK ghost b depends_on");
        assert!(!link_modules(&[m], false).unwrap().is_clean());
    }

    #[test]
    fn repeated_spaces_and_tabs_separate_one_argument() {
        let m = parse("LINK a  b \t depends_on");
        assert_eq!(m.links, vec![("a".into(), "b".into(), "depends_on".into())]);
    }

    #[test]
    fn bind_keeps_the_whole_value() {
        let m = parse("BIND msg hello  world # note\nBIND c \"a # b\"\nBIND hex a#f");
        let values: Vec<&str> = m.binds.iter().map(|b| b.1.as_str()).collect();
        assert_eq!(values, ["hello  world", "\"a # b\"", "a#f"]);
    }

    #[test]
    fn extra_arguments_and_bad_ticks_are_errors() {
        for bad in [
            "LINK a b depends_on x",
            "EFFECT a b c d",
            "VIEW a b c",
            "TICK 1 2",
            "TICK nan",
        ] {
            assert!(parse_qm("m.qm", bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_dropped_bind_is_reported() {
        let a = parse_qm("a.qm", "BIND x 1").unwrap();
        let b = parse_qm("b.qm", "BIND x 2").unwrap();
        assert!(!link_modules(&[a, b], false).unwrap().is_clean());
        let same = parse("BIND x 1\nBIND x 2");
        let report = link_modules(&[same], false).unwrap();
        assert_eq!(report.all_binds["x"].1, "2");
    }

    #[test]
    fn cycles_match_a_plain_closure() {
        let mut seed = 9u64;
        let mut next = move |m: u64| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            ((seed >> 33) % m) as usize
        };
        for _ in 0..2000 {
            let n = 1 + next(5);
            let mut m = Module::new("m");
            let mut reach = vec![vec![false; n]; n];
            for i in 0..n {
                m.bind(&i.to_string(), "v");
            }
            for _ in 0..next(7) {
                let (a, b) = (next(n as u64), next(n as u64));
                m.link(&a.to_string(), &b.to_string(), "depends_on");
                reach[a][b] = true;
            }
            for k in 0..n {
                for i in 0..n {
                    for j in 0..n {
                        reach[i][j] |= reach[i][k] && reach[k][j];
                    }
                }
            }
            let cyclic = (0..n).any(|i| reach[i][i]);
            let report = link_modules(&[m], false).unwrap();
            assert_eq!(!report.is_clean(), cyclic);
        }
    }
}

#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
