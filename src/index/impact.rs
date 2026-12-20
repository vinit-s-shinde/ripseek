//! Blast-radius, linked-test, and API/schema contract analysis for
//! `ripseek impact` (aliases `graph` and `deps`).

use crate::cli::ImpactArgs;
use crate::index::build;
use crate::index::graph as index_graph;
use crate::index::hk::{self, DiffusionConfig, DiffusionDirection};
use crate::index::schema::ArchivedIndex;
use crate::index::store;
use crate::search::shape;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::io::{self, BufWriter, Write};
use std::path::Path;

/// Options controlling one impact analysis.
#[derive(Debug, Clone)]
pub struct ImpactOptions {
    pub file: Option<String>,
    pub depth: usize,
    pub time: f64,
    pub epsilon: f64,
}

/// Resolved target symbol metadata.
#[derive(Debug, Clone)]
pub struct ImpactTarget {
    pub id: u32,
    pub name: String,
    pub kind: String,
    pub path: String,
    pub line: u32,
    pub end_line: u32,
    pub signature: String,
    pub public: bool,
}

/// One caller or callee in the blast radius.
#[derive(Debug, Clone)]
pub struct ImpactNode {
    pub id: u32,
    pub name: String,
    pub kind: String,
    pub path: String,
    pub line: u32,
    pub end_line: u32,
    pub distance: usize,
    pub score: f64,
}

/// One test symbol linked to the target through the call graph.
#[derive(Debug, Clone)]
pub struct LinkedTestSymbol {
    pub name: String,
    pub kind: String,
    pub line: u32,
    pub distance: usize,
    pub direct: bool,
}

/// Linked test symbols grouped by test file.
#[derive(Debug, Clone)]
pub struct LinkedTest {
    pub path: String,
    pub symbols: Vec<LinkedTestSymbol>,
}

/// One API/schema contract impacted by changing the target.
#[derive(Debug, Clone)]
pub struct ImpactContract {
    pub kind: String,
    pub name: Option<String>,
    pub path: String,
    pub line: u32,
    pub signature: String,
}

/// Diffusion statistics reported alongside an impact analysis.
#[derive(Debug, Clone)]
pub struct DiffusionStats {
    pub time: f64,
    pub epsilon: f64,
    pub iterations: usize,
    pub visited: usize,
    pub truncated: bool,
}

/// Aggregate blast-radius counts.
#[derive(Debug, Clone)]
pub struct ImpactCounts {
    pub direct_callers: usize,
    pub transitive_callers: usize,
    pub callees: usize,
    pub transitive_callees: usize,
    pub linked_tests: usize,
    pub contracts: usize,
}

/// Complete impact report for one symbol.
#[derive(Debug, Clone)]
pub struct ImpactReport {
    pub target: ImpactTarget,
    pub direct_callers: Vec<ImpactNode>,
    pub transitive_callers: Vec<ImpactNode>,
    pub callees: Vec<ImpactNode>,
    pub transitive_callees: Vec<ImpactNode>,
    pub linked_tests: Vec<LinkedTest>,
    pub contracts: Vec<ImpactContract>,
    pub diffusion: DiffusionStats,
    pub counts: ImpactCounts,
}

/// Entry point for `ripseek impact <SYMBOL> [PATH]`.
pub fn run(args: ImpactArgs) -> Result<i32, String> {
    build::validate_root(&args.path)?;
    let index_file = store::index_path(&args.path);
    let mapped = store::load_index(&index_file).map_err(load_error)?;
    let archived = mapped.archived().map_err(|err| {
        format!("failed to validate index: {err} (run 'ripseek index --rebuild' to rebuild it)")
    })?;
    let options = ImpactOptions {
        file: args.file.clone(),
        depth: args.depth,
        time: args.time,
        epsilon: args.epsilon,
    };
    let report = analyze_impact_named(archived, &args.symbol, &options)?;
    let rendered = if args.json {
        render_json(&report)
    } else {
        render_human(&report)
    };
    let stdout = io::stdout();
    let mut out = BufWriter::new(stdout.lock());
    out.write_all(rendered.as_bytes())
        .map_err(|err| format!("failed to write output: {err}"))?;
    out.flush()
        .map_err(|err| format!("failed to write output: {err}"))?;
    Ok(0)
}

fn load_error(err: store::StoreError) -> String {
    if err.is_missing() {
        format!("{err} (run 'ripseek index' to build it)")
    } else {
        format!("{err} (run 'ripseek index --rebuild' to rebuild it)")
    }
}

/// Analyze the blast radius for an explicit symbol ID.
pub fn analyze_impact_id(
    index: &ArchivedIndex,
    target_id: u32,
    options: &ImpactOptions,
) -> Result<ImpactReport, String> {
    if options.depth == 0 {
        return Err("depth must be at least 1".to_string());
    }
    let Some(target_meta) = index_graph::symbol_meta(index, target_id) else {
        return Err(format!(
            "target symbol {target_id} is missing from the index"
        ));
    };
    let target = ImpactTarget {
        id: target_meta.id,
        name: target_meta.name.clone(),
        kind: target_meta.kind.clone(),
        path: target_meta.path.clone(),
        line: target_meta.start_line,
        end_line: target_meta.end_line,
        signature: target_meta.signature.clone(),
        public: index_graph::is_public_symbol(&target_meta),
    };

    let caller_distances = traverse(target_id, options.depth, |node| {
        index.callers(node as usize).unwrap_or_default()
    });
    let callee_distances = traverse(target_id, options.depth, |node| {
        index.callees(node as usize).unwrap_or_default()
    });

    let config = DiffusionConfig::new(DiffusionDirection::Both)
        .with_time(options.time)
        .with_epsilon(options.epsilon);
    let diffusion = hk::diffuse_archived(index, target_id, &config)?;
    let scores: HashMap<u32, f64> = diffusion.scores.iter().copied().collect();

    let (direct_callers, transitive_callers) = split_callers(index, &caller_distances, &scores);
    let (callees, transitive_callees) = split_callees(index, &callee_distances, &scores);

    let mut test_groups: BTreeMap<String, Vec<LinkedTestSymbol>> = BTreeMap::new();
    for node in direct_callers.iter().chain(transitive_callers.iter()) {
        if !shape::is_test_path(Path::new(&node.path)) {
            continue;
        }
        test_groups
            .entry(node.path.clone())
            .or_default()
            .push(LinkedTestSymbol {
                name: node.name.clone(),
                kind: node.kind.clone(),
                line: node.line,
                distance: node.distance,
                direct: node.distance == 1,
            });
    }
    let mut linked_tests: Vec<LinkedTest> = test_groups
        .into_iter()
        .map(|(path, mut symbols)| {
            symbols.sort_by(|left, right| {
                (
                    left.distance,
                    left.line,
                    left.name.as_str(),
                    left.kind.as_str(),
                )
                    .cmp(&(
                        right.distance,
                        right.line,
                        right.name.as_str(),
                        right.kind.as_str(),
                    ))
            });
            LinkedTest { path, symbols }
        })
        .collect();
    linked_tests.sort_by(|left, right| left.path.cmp(&right.path));

    let mut blast_ids: BTreeSet<u32> = BTreeSet::new();
    blast_ids.insert(target_id);
    blast_ids.extend(caller_distances.keys().copied());
    blast_ids.extend(callee_distances.keys().copied());
    let contracts = collect_contracts(index, &target_meta, &blast_ids);

    let counts = ImpactCounts {
        direct_callers: direct_callers.len(),
        transitive_callers: transitive_callers.len(),
        callees: callees.len(),
        transitive_callees: transitive_callees.len(),
        linked_tests: linked_tests.len(),
        contracts: contracts.len(),
    };
    let diffusion_stats = DiffusionStats {
        time: options.time,
        epsilon: options.epsilon,
        iterations: diffusion.iterations,
        visited: diffusion.visited,
        truncated: diffusion.truncated,
    };

    Ok(ImpactReport {
        target,
        direct_callers,
        transitive_callers,
        callees,
        transitive_callees,
        linked_tests,
        contracts,
        diffusion: diffusion_stats,
        counts,
    })
}

/// Resolve a symbol name and analyze it. Useful for library callers and tests.
pub fn analyze_impact_named(
    index: &ArchivedIndex,
    symbol: &str,
    options: &ImpactOptions,
) -> Result<ImpactReport, String> {
    if options.depth == 0 {
        return Err("depth must be at least 1".to_string());
    }
    let target_id = index_graph::resolve_symbol(index, symbol, options.file.as_deref())?;
    analyze_impact_id(index, target_id, options)
}

fn traverse<F>(start: u32, depth: usize, mut neighbors: F) -> BTreeMap<u32, usize>
where
    F: FnMut(u32) -> Vec<u32>,
{
    let mut distances = BTreeMap::new();
    let mut seen = BTreeSet::new();
    seen.insert(start);
    let mut queue = VecDeque::new();
    queue.push_back((start, 0usize));
    while let Some((node, distance)) = queue.pop_front() {
        if distance >= depth {
            continue;
        }
        for next in neighbors(node) {
            if !seen.insert(next) {
                continue;
            }
            let next_distance = distance + 1;
            distances.insert(next, next_distance);
            queue.push_back((next, next_distance));
        }
    }
    distances
}

fn split_callers(
    index: &ArchivedIndex,
    distances: &BTreeMap<u32, usize>,
    scores: &HashMap<u32, f64>,
) -> (Vec<ImpactNode>, Vec<ImpactNode>) {
    split_nodes(index, distances, scores, |distance| distance == 1)
}

fn split_callees(
    index: &ArchivedIndex,
    distances: &BTreeMap<u32, usize>,
    scores: &HashMap<u32, f64>,
) -> (Vec<ImpactNode>, Vec<ImpactNode>) {
    split_nodes(index, distances, scores, |distance| distance == 1)
}

fn split_nodes(
    index: &ArchivedIndex,
    distances: &BTreeMap<u32, usize>,
    scores: &HashMap<u32, f64>,
    is_direct: impl Fn(usize) -> bool,
) -> (Vec<ImpactNode>, Vec<ImpactNode>) {
    let mut direct = Vec::new();
    let mut transitive = Vec::new();
    for (&id, &distance) in distances {
        let Some(meta) = index_graph::symbol_meta(index, id) else {
            continue;
        };
        let node = ImpactNode {
            id,
            name: meta.name,
            kind: meta.kind,
            path: meta.path,
            line: meta.start_line,
            end_line: meta.end_line,
            distance,
            score: round_score(scores.get(&id).copied().unwrap_or(0.0)),
        };
        if is_direct(distance) {
            direct.push(node);
        } else {
            transitive.push(node);
        }
    }
    sort_nodes(&mut direct);
    sort_nodes(&mut transitive);
    (direct, transitive)
}

fn sort_nodes(nodes: &mut [ImpactNode]) {
    nodes.sort_by(|left, right| {
        left.distance
            .cmp(&right.distance)
            .then_with(|| right.score.total_cmp(&left.score))
            .then_with(|| left.path.cmp(&right.path))
            .then_with(|| left.line.cmp(&right.line))
            .then_with(|| left.name.cmp(&right.name))
            .then_with(|| left.id.cmp(&right.id))
    });
}

fn round_score(score: f64) -> f64 {
    (score * 1_000_000.0).round() / 1_000_000.0
}

fn collect_contracts(
    index: &ArchivedIndex,
    target: &index_graph::SymbolMeta,
    blast_ids: &BTreeSet<u32>,
) -> Vec<ImpactContract> {
    let mut contracts: BTreeMap<(String, String, u32, String), ImpactContract> = BTreeMap::new();
    for meta in index_graph::collect_symbol_meta(index) {
        let public = index_graph::is_public_symbol(&meta);
        let type_decl = index_graph::is_type_declaration(&meta.kind);
        if !public && !type_decl {
            continue;
        }
        let in_blast = blast_ids.contains(&meta.id) || meta.id == target.id;
        let references_target = index_graph::contains_identifier(&meta.signature, &target.name);
        let target_references_type =
            type_decl && index_graph::contains_identifier(&target.signature, &meta.name);
        if !in_blast && !references_target && !target_references_type {
            continue;
        }
        let kind = if type_decl {
            "type_declaration"
        } else {
            "public_api"
        };
        let contract = ImpactContract {
            kind: kind.to_string(),
            name: Some(meta.name.clone()),
            path: meta.path.clone(),
            line: meta.start_line,
            signature: meta.signature.clone(),
        };
        contracts
            .entry((
                contract.kind.clone(),
                contract.path.clone(),
                contract.line,
                contract.signature.clone(),
            ))
            .or_insert(contract);
    }
    for import in index.imports.as_slice() {
        if !index_graph::contains_identifier(import.signature.as_str(), &target.name) {
            continue;
        }
        let file_id = import.file_id.to_native() as usize;
        let Some(file) = index.files.as_slice().get(file_id) else {
            continue;
        };
        let contract = ImpactContract {
            kind: "import".to_string(),
            name: None,
            path: file.path.as_str().to_string(),
            line: import.line.to_native(),
            signature: import.signature.as_str().to_string(),
        };
        contracts
            .entry((
                contract.kind.clone(),
                contract.path.clone(),
                contract.line,
                contract.signature.clone(),
            ))
            .or_insert(contract);
    }
    let rank = |kind: &str| match kind {
        "public_api" => 0,
        "type_declaration" => 1,
        "import" => 2,
        _ => 3,
    };
    let mut list: Vec<ImpactContract> = contracts.into_values().collect();
    list.sort_by(|left, right| {
        (
            rank(&left.kind),
            left.path.as_str(),
            left.line,
            left.signature.as_str(),
            left.name.as_deref().unwrap_or(""),
        )
            .cmp(&(
                rank(&right.kind),
                right.path.as_str(),
                right.line,
                right.signature.as_str(),
                right.name.as_deref().unwrap_or(""),
            ))
    });
    list
}

fn render_json(report: &ImpactReport) -> String {
    let record = json!({
        "type": "impact",
        "target": {
            "id": report.target.id,
            "name": report.target.name,
            "kind": report.target.kind,
            "path": report.target.path,
            "line": report.target.line,
            "end_line": report.target.end_line,
            "signature": report.target.signature,
            "public": report.target.public,
        },
        "direct_callers": report.direct_callers.iter().map(node_json).collect::<Vec<_>>(),
        "transitive_callers": report.transitive_callers.iter().map(node_json).collect::<Vec<_>>(),
        "callees": report.callees.iter().map(node_json).collect::<Vec<_>>(),
        "transitive_callees": report.transitive_callees.iter().map(node_json).collect::<Vec<_>>(),
        "linked_tests": report.linked_tests.iter().map(|test| {
            json!({
                "path": test.path,
                "symbols": test.symbols.iter().map(|symbol| json!({
                    "name": symbol.name,
                    "kind": symbol.kind,
                    "line": symbol.line,
                    "distance": symbol.distance,
                    "direct": symbol.direct,
                })).collect::<Vec<_>>(),
            })
        }).collect::<Vec<_>>(),
        "contracts": report.contracts.iter().map(|contract| json!({
            "kind": contract.kind,
            "name": contract.name,
            "path": contract.path,
            "line": contract.line,
            "signature": contract.signature,
        })).collect::<Vec<_>>(),
        "diffusion": {
            "time": report.diffusion.time,
            "epsilon": report.diffusion.epsilon,
            "iterations": report.diffusion.iterations,
            "visited": report.diffusion.visited,
            "truncated": report.diffusion.truncated,
        },
        "counts": {
            "direct_callers": report.counts.direct_callers,
            "transitive_callers": report.counts.transitive_callers,
            "callees": report.counts.callees,
            "transitive_callees": report.counts.transitive_callees,
            "linked_tests": report.counts.linked_tests,
            "contracts": report.counts.contracts,
        },
    });
    format!("{record}\n")
}

fn node_json(node: &ImpactNode) -> Value {
    let mut map = Map::new();
    map.insert("id".to_string(), Value::from(node.id));
    map.insert("name".to_string(), Value::from(node.name.clone()));
    map.insert("kind".to_string(), Value::from(node.kind.clone()));
    map.insert("path".to_string(), Value::from(node.path.clone()));
    map.insert("line".to_string(), Value::from(node.line));
    map.insert("end_line".to_string(), Value::from(node.end_line));
    map.insert("distance".to_string(), Value::from(node.distance));
    map.insert("score".to_string(), json!(node.score));
    Value::Object(map)
}

/// Render an impact report as JSONL or human text.
pub fn render_report(report: &ImpactReport, json: bool) -> String {
    if json {
        render_json(report)
    } else {
        render_human(report)
    }
}

fn render_human(report: &ImpactReport) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "impact: {} ({}) {}:{}",
        report.target.name, report.target.kind, report.target.path, report.target.line
    ));
    if report.target.public {
        out.push_str(" public");
    }
    out.push('\n');
    out.push_str(&format!(
        "diffusion: iterations {}, visited {}, truncated {} (t={}, epsilon={})\n",
        report.diffusion.iterations,
        report.diffusion.visited,
        report.diffusion.truncated,
        report.diffusion.time,
        report.diffusion.epsilon
    ));
    push_node_section(&mut out, "direct callers", &report.direct_callers);
    push_node_section(&mut out, "transitive callers", &report.transitive_callers);
    push_node_section(&mut out, "callees", &report.callees);
    push_node_section(&mut out, "transitive callees", &report.transitive_callees);

    out.push_str(&format!("linked tests ({}):\n", report.linked_tests.len()));
    for test in &report.linked_tests {
        out.push_str(&format!("  {}\n", test.path));
        for symbol in &test.symbols {
            let direct = if symbol.direct { "direct" } else { "indirect" };
            out.push_str(&format!(
                "    {} ({}) L{} distance {} {}\n",
                symbol.name, symbol.kind, symbol.line, symbol.distance, direct
            ));
        }
    }

    out.push_str(&format!("contracts ({}):\n", report.contracts.len()));
    for contract in &report.contracts {
        let name = contract
            .name
            .as_deref()
            .map(|name| format!(" {name}"))
            .unwrap_or_default();
        out.push_str(&format!(
            "  {} {}:{}{} {}\n",
            contract.kind, contract.path, contract.line, name, contract.signature
        ));
    }
    out
}

fn push_node_section(out: &mut String, title: &str, nodes: &[ImpactNode]) {
    out.push_str(&format!("{title} ({}):\n", nodes.len()));
    for node in nodes {
        out.push_str(&format!(
            "  {} ({}) {}:{} distance {} score {:.4}\n",
            node.name, node.kind, node.path, node.line, node.distance, node.score
        ));
    }
}
