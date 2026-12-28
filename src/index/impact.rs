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
use std::process::Command;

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
    pub qualified: String,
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
    pub qualified: String,
    pub evidence: Option<super::references::Evidence>,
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

/// Aggregated impact across all indexed symbols intersecting a git diff.
#[derive(Debug, Clone)]
pub struct ChangedImpactReport {
    pub files: Vec<ChangedFile>,
    pub symbols: Vec<ImpactTarget>,
    pub callers: Vec<ImpactNode>,
    pub contracts: Vec<ImpactContract>,
    pub linked_tests: Vec<LinkedTest>,
}

/// One changed file and the old/new line ranges reported by git.
#[derive(Debug, Clone)]
pub struct ChangedFile {
    pub path: String,
    pub ranges: Vec<ChangedLineRange>,
}

/// A changed line interval on either side of a diff hunk.
#[derive(Debug, Clone)]
pub struct ChangedLineRange {
    pub side: &'static str,
    pub start_line: u32,
    pub end_line: u32,
}

/// Entry point for `ripseek impact <SYMBOL> [PATH]`.
pub fn run(args: ImpactArgs) -> Result<i32, String> {
    build::validate_root(&args.path)?;
    let index_file = store::index_path(&args.path);
    let mapped = store::load_index(&index_file).map_err(load_error)?;
    let archived = mapped.archived_validated();
    let options = ImpactOptions {
        file: args.file.clone(),
        depth: args.depth,
        time: args.time,
        epsilon: args.epsilon,
    };
    let rendered = if args.changed {
        let report = analyze_changed_with_index(archived, &args.path, args.staged, &options)?;
        render_changed_report(&report, args.json)
    } else {
        let symbol = args
            .symbol
            .as_deref()
            .ok_or_else(|| "impact requires a symbol name unless --changed is used".to_string())?;
        let report = analyze_impact_named(archived, symbol, &options)?;
        if args.json {
            render_json(&report)
        } else {
            render_human(&report)
        }
    };
    let stdout = io::stdout();
    let mut out = BufWriter::new(stdout.lock());
    out.write_all(rendered.as_bytes())
        .map_err(|err| format!("failed to write output: {err}"))?;
    out.flush()
        .map_err(|err| format!("failed to write output: {err}"))?;
    Ok(0)
}

/// Analyze git changes against the index at `root`.
pub fn analyze_changed(
    root: &Path,
    staged: bool,
    options: &ImpactOptions,
) -> Result<ChangedImpactReport, String> {
    build::validate_root(root)?;
    let index_file = store::index_path(root);
    let mapped = store::load_index(&index_file).map_err(|err| {
        format!(
            "impact --changed requires a valid index: {}",
            load_error(err)
        )
    })?;
    analyze_changed_with_index(mapped.archived_validated(), root, staged, options)
}

fn analyze_changed_with_index(
    index: &ArchivedIndex,
    root: &Path,
    staged: bool,
    options: &ImpactOptions,
) -> Result<ChangedImpactReport, String> {
    if options.depth == 0 {
        return Err("depth must be at least 1".to_string());
    }

    let diff = changed_diff(root, staged)?;
    let files = parse_changed_files(&String::from_utf8_lossy(&diff));
    let mut changed_symbols = BTreeMap::<u32, ImpactTarget>::new();
    let ranges_by_path: HashMap<_, _> = files
        .iter()
        .filter(|file| !file.ranges.is_empty())
        .map(|file| (file.path.as_str(), file.ranges.as_slice()))
        .collect();
    if !ranges_by_path.is_empty() {
        let ranges_by_file: HashMap<_, _> = index
            .files
            .as_slice()
            .iter()
            .enumerate()
            .filter_map(|(id, file)| Some((id, *ranges_by_path.get(file.path.as_str())?)))
            .collect();
        for symbol in index.symbols.as_slice() {
            let Some(ranges) = ranges_by_file.get(&(symbol.file_id.to_native() as usize)) else {
                continue;
            };
            if ranges.iter().any(|range| {
                symbol.start_line.to_native() <= range.end_line
                    && symbol.end_line.to_native() >= range.start_line
            }) {
                if let Some(meta) = index_graph::symbol_meta_ref(index, symbol.id.to_native()) {
                    changed_symbols.insert(meta.id, impact_target(&meta));
                }
            }
        }
    }

    let mut callers = BTreeMap::<u32, ImpactNode>::new();
    let mut contracts = BTreeMap::<(String, String, u32, String), ImpactContract>::new();
    let mut tests = BTreeMap::<String, BTreeMap<(u32, String, String), LinkedTestSymbol>>::new();
    for target in changed_symbols.values() {
        let report = analyze_impact_id(index, target.id, options)?;
        for node in report
            .direct_callers
            .iter()
            .chain(report.transitive_callers.iter())
        {
            callers
                .entry(node.id)
                .and_modify(|existing| {
                    existing.distance = existing.distance.min(node.distance);
                    existing.score = existing.score.max(node.score);
                })
                .or_insert_with(|| node.clone());
        }
        for contract in report
            .contracts
            .into_iter()
            .filter(|contract| contract.kind != "import")
        {
            contracts
                .entry((
                    contract.kind.clone(),
                    contract.path.clone(),
                    contract.line,
                    contract.signature.clone(),
                ))
                .or_insert(contract);
        }
        for linked_test in report.linked_tests {
            let symbols = tests.entry(linked_test.path).or_default();
            for symbol in linked_test.symbols {
                symbols
                    .entry((symbol.line, symbol.name.clone(), symbol.kind.clone()))
                    .and_modify(|existing| {
                        existing.distance = existing.distance.min(symbol.distance);
                        existing.direct |= symbol.direct;
                    })
                    .or_insert(symbol);
            }
        }
    }

    let mut callers: Vec<_> = callers.into_values().collect();
    sort_nodes(&mut callers);
    let linked_tests = tests
        .into_iter()
        .map(|(path, symbols)| LinkedTest {
            path,
            symbols: symbols.into_values().collect(),
        })
        .collect();
    Ok(ChangedImpactReport {
        files,
        symbols: changed_symbols.into_values().collect(),
        callers,
        contracts: contracts.into_values().collect(),
        linked_tests,
    })
}

fn changed_diff(root: &Path, staged: bool) -> Result<Vec<u8>, String> {
    let mut command = Command::new("git");
    command.current_dir(root).arg("diff");
    if staged {
        command.arg("--cached");
    }
    command.args([
        "--patch",
        "--no-ext-diff",
        "--no-color",
        "--unified=0",
        "--no-renames",
        "--src-prefix=a/",
        "--dst-prefix=b/",
        "--",
    ]);
    let output = command
        .output()
        .map_err(|err| format!("impact --changed could not run git: {err}"))?;
    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if detail.is_empty() {
            "impact --changed failed to read git changes".to_string()
        } else {
            format!("impact --changed failed to read git changes: {detail}")
        });
    }
    Ok(output.stdout)
}

fn parse_changed_files(diff: &str) -> Vec<ChangedFile> {
    let mut files = BTreeMap::<String, Vec<ChangedLineRange>>::new();
    let mut current = None;
    for line in diff.lines() {
        if let Some(header) = line.strip_prefix("diff --git ") {
            current = no_rename_path(header).map(|path| files.entry(path).or_default());
        } else if let Some(path) = line
            .strip_prefix("diff --cc ")
            .or_else(|| line.strip_prefix("diff --combined "))
            .or_else(|| line.strip_prefix("* Unmerged path "))
        {
            current = Some(
                files
                    .entry(crate::tools::git::decode_patch_path(path))
                    .or_default(),
            );
        } else if let Some(ranges) = current.as_deref_mut() {
            append_hunk_ranges(line, ranges);
        }
    }
    files
        .into_iter()
        .map(|(path, ranges)| ChangedFile { path, ranges })
        .collect()
}

fn no_rename_path(header: &str) -> Option<String> {
    // Both paths have the same spelling with --no-renames, apart from their
    // equal-width prefixes. Split at the midpoint so embedded " b/" is safe.
    let (old, new) = header.split_at_checked(header.len() / 2)?;
    let new = new.strip_prefix(' ')?;
    let old_path = crate::tools::git::decode_patch_path(old);
    let new_path = crate::tools::git::decode_patch_path(new);
    let path = new_path.strip_prefix("b/")?;
    (old_path.strip_prefix("a/")? == path).then(|| path.to_owned())
}

fn append_hunk_ranges(line: &str, ranges: &mut Vec<ChangedLineRange>) {
    let Some(header) = line
        .strip_prefix("@@ ")
        .and_then(|header| header.split_once(" @@").map(|(range, _)| range))
    else {
        return;
    };
    let mut sides = header.split_whitespace();
    let (Some(old), Some(new)) = (sides.next(), sides.next()) else {
        return;
    };
    for (value, prefix, side) in [(old, b'-', "old"), (new, b'+', "new")] {
        if let Some((start_line, end_line)) = parse_hunk_range(value, prefix) {
            ranges.push(ChangedLineRange {
                side,
                start_line,
                end_line,
            });
        }
    }
}

fn parse_hunk_range(range: &str, prefix: u8) -> Option<(u32, u32)> {
    let bytes = range.as_bytes();
    if bytes.first().copied()? != prefix {
        return None;
    }
    let value = range.get(1..)?;
    let (start, length) = match value.split_once(',') {
        Some((start, length)) => (start.parse::<u32>().ok()?, length.parse::<u32>().ok()?),
        None => (value.parse::<u32>().ok()?, 1),
    };
    (length > 0).then(|| (start, start.saturating_add(length - 1)))
}

fn load_error(err: store::StoreError) -> String {
    super::load_failure(err).with_hint()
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
    let Some(target_meta) = index_graph::symbol_meta_ref(index, target_id) else {
        return Err(format!(
            "target symbol {target_id} is missing from the index"
        ));
    };
    let target = impact_target(&target_meta);

    let caller_distances = traverse(target_id, options.depth, |node| {
        index.callers_iter(node as usize).into_iter().flatten()
    })?;
    let callee_distances = traverse(target_id, options.depth, |node| {
        index.callees_iter(node as usize).into_iter().flatten()
    })?;

    let config = DiffusionConfig::new(DiffusionDirection::Both)
        .with_time(options.time)
        .with_epsilon(options.epsilon);
    let diffusion = hk::diffuse_archived(index, target_id, &config)?;
    let scores: HashMap<u32, f64> = diffusion.scores.iter().copied().collect();

    let (direct_callers, transitive_callers) =
        split_nodes(index, target_id, &caller_distances, &scores, true);
    let (callees, transitive_callees) =
        split_nodes(index, target_id, &callee_distances, &scores, false);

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
    crate::work::checkpoint()?;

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

fn impact_target(meta: &index_graph::SymbolMetaRef<'_>) -> ImpactTarget {
    ImpactTarget {
        id: meta.id,
        qualified: meta.qualified.into(),
        name: meta.name.to_owned(),
        kind: meta.kind.to_owned(),
        path: meta.path.to_owned(),
        line: meta.start_line,
        end_line: meta.end_line,
        signature: meta.signature.to_owned(),
        public: meta.is_public(),
    }
}

fn traverse<I: Iterator<Item = u32>>(
    start: u32,
    depth: usize,
    mut neighbors: impl FnMut(u32) -> I,
) -> Result<BTreeMap<u32, usize>, String> {
    let mut distances = BTreeMap::new();
    let mut queue = VecDeque::new();
    queue.push_back((start, 0usize));
    while let Some((node, distance)) = queue.pop_front() {
        crate::work::checkpoint()?;
        if distance >= depth {
            continue;
        }
        for next in neighbors(node) {
            crate::work::checkpoint()?;
            if next == start {
                continue;
            }
            if let std::collections::btree_map::Entry::Vacant(entry) = distances.entry(next) {
                let next_distance = distance + 1;
                entry.insert(next_distance);
                queue.push_back((next, next_distance));
            }
        }
    }
    Ok(distances)
}

fn split_nodes(
    index: &ArchivedIndex,
    target_id: u32,
    distances: &BTreeMap<u32, usize>,
    scores: &HashMap<u32, f64>,
    callers: bool,
) -> (Vec<ImpactNode>, Vec<ImpactNode>) {
    let mut direct = Vec::new();
    let mut transitive = Vec::new();
    for (&id, &distance) in distances {
        if crate::work::cancelled() {
            break;
        }
        let Some(meta) = index_graph::symbol_meta_ref(index, id) else {
            continue;
        };
        // For a transitive result, explain a real hop one level closer
        // to the target. Never imply a direct link across multiple hops.
        let closer = |neighbor: &u32| distances.get(neighbor) == Some(&(distance - 1));
        let previous = if distance == 1 {
            Some(target_id)
        } else if callers {
            index
                .callees_iter(id as usize)
                .into_iter()
                .flatten()
                .find(closer)
        } else {
            index
                .callers_iter(id as usize)
                .into_iter()
                .flatten()
                .find(closer)
        };
        let node = ImpactNode {
            id,
            qualified: meta.qualified.into(),
            evidence: previous.and_then(|prev| {
                if callers {
                    index.edge_evidence(id, prev)
                } else {
                    index.edge_evidence(prev, id)
                }
            }),
            name: meta.name.to_owned(),
            kind: meta.kind.to_owned(),
            path: meta.path.to_owned(),
            line: meta.start_line,
            end_line: meta.end_line,
            distance,
            score: round_score(scores.get(&id).copied().unwrap_or(0.0)),
        };
        if distance == 1 {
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
    target: &index_graph::SymbolMetaRef<'_>,
    blast_ids: &BTreeSet<u32>,
) -> Vec<ImpactContract> {
    let mut contracts = BTreeMap::new();
    let symbols =
        (0..index.symbol_count()).filter_map(|id| index_graph::symbol_meta_ref(index, id as u32));
    for meta in symbols {
        if crate::work::cancelled() {
            break;
        }
        let type_decl = index_graph::is_type_declaration(meta.kind);
        if !type_decl && !meta.is_public() {
            continue;
        }
        if !blast_ids.contains(&meta.id)
            && !index_graph::contains_identifier(meta.signature, target.name)
            && !(type_decl && index_graph::contains_identifier(target.signature, meta.name))
        {
            continue;
        }
        let kind = if type_decl {
            "type_declaration"
        } else {
            "public_api"
        };
        contracts
            .entry((kind, meta.path, meta.start_line, meta.signature))
            .or_insert(Some(meta.name));
    }
    for import in index.imports.as_slice() {
        if crate::work::cancelled() {
            break;
        }
        if !index_graph::contains_identifier(import.signature.as_str(), target.name) {
            continue;
        }
        let file_id = import.file_id.to_native() as usize;
        let Some(file) = index.files.as_slice().get(file_id) else {
            continue;
        };
        contracts
            .entry((
                "import",
                file.path.as_str(),
                import.line.to_native(),
                import.signature.as_str(),
            ))
            .or_insert(None);
    }
    let rank = |kind: &str| match kind {
        "public_api" => 0,
        "type_declaration" => 1,
        "import" => 2,
        _ => 3,
    };
    let mut list: Vec<_> = contracts
        .into_iter()
        .map(|((kind, path, line, signature), name)| ImpactContract {
            kind: kind.to_owned(),
            name: name.map(str::to_owned),
            path: path.to_owned(),
            line,
            signature: signature.to_owned(),
        })
        .collect();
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
            "qualified": report.target.qualified,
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
    map.insert("qualified".into(), json!(node.qualified));
    map.insert("evidence".into(), json!(node.evidence));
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

/// Render an aggregate changed-files impact report as JSONL or text.
pub fn render_changed_report(report: &ChangedImpactReport, json_output: bool) -> String {
    if json_output {
        let record = json!({
            "type": "impact_changed",
            "changed_files": report.files.iter().map(|file| json!({
                "path": file.path,
                "ranges": file.ranges.iter().map(|range| json!({
                    "side": range.side,
                    "start_line": range.start_line,
                    "end_line": range.end_line,
                })).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
            "symbols": report.symbols.iter().map(|target| json!({
                "id": target.id,
                "name": target.name,
                "qualified": target.qualified,
                "kind": target.kind,
                "path": target.path,
                "line": target.line,
                "end_line": target.end_line,
                "signature": target.signature,
                "public": target.public,
            })).collect::<Vec<_>>(),
            "callers": report.callers.iter().map(node_json).collect::<Vec<_>>(),
            "public_api_contracts": report.contracts.iter().map(|contract| json!({
                "kind": contract.kind,
                "name": contract.name,
                "path": contract.path,
                "line": contract.line,
                "signature": contract.signature,
            })).collect::<Vec<_>>(),
            "linked_tests": report.linked_tests.iter().map(|test| json!({
                "path": test.path,
                "symbols": test.symbols.iter().map(|symbol| json!({
                    "name": symbol.name,
                    "kind": symbol.kind,
                    "line": symbol.line,
                    "distance": symbol.distance,
                    "direct": symbol.direct,
                })).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
        });
        return format!("{record}\n");
    }

    let mut out = String::new();
    out.push_str(&format!("changed files ({}):\n", report.files.len()));
    for file in &report.files {
        out.push_str(&format!("  {}", file.path));
        if !file.ranges.is_empty() {
            let ranges = file
                .ranges
                .iter()
                .map(|range| {
                    if range.start_line == range.end_line {
                        format!("{}:{}", range.side, range.start_line)
                    } else {
                        format!("{}:{}-{}", range.side, range.start_line, range.end_line)
                    }
                })
                .collect::<Vec<_>>()
                .join(", ");
            out.push_str(&format!(" ({ranges})"));
        }
        out.push('\n');
    }
    out.push_str(&format!("touched symbols ({}):\n", report.symbols.len()));
    for target in &report.symbols {
        out.push_str(&format!(
            "  {} ({}) {}:{}-{}\n",
            target.name, target.kind, target.path, target.line, target.end_line
        ));
    }
    push_node_section(&mut out, "impacted callers", &report.callers);
    out.push_str(&format!(
        "public API contracts touched ({}):\n",
        report.contracts.len()
    ));
    for contract in &report.contracts {
        out.push_str(&format!(
            "  {} {}:{} {}\n",
            contract.kind, contract.path, contract.line, contract.signature
        ));
    }
    out.push_str(&format!(
        "linked test files ({}):\n",
        report.linked_tests.len()
    ));
    for test in &report.linked_tests {
        out.push_str(&format!("  {}\n", test.path));
        for symbol in &test.symbols {
            out.push_str(&format!("    {} L{}\n", symbol.name, symbol.line));
        }
    }
    out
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
    out.push_str(&format!(" [{}]", report.target.qualified));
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
        if let Some(edge) = &node.evidence {
            out.push_str(&format!("    {edge}\n"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static TEST_COUNTER: AtomicUsize = AtomicUsize::new(0);

    #[test]
    fn cancelled_traversal_stops_inside_a_high_degree_node() {
        let flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let visited = std::cell::Cell::new(0);
        let result = crate::work::on_worker(flag.clone(), || {
            traverse(0, 1, |_| {
                (1..1000).inspect(|id| {
                    visited.set(*id);
                    if *id == 5 {
                        flag.store(true, Ordering::Relaxed);
                    }
                })
            })
        });
        assert_eq!(result.unwrap_err(), "request cancelled");
        assert_eq!(visited.get(), 5);
        assert!(!crate::work::cancelled());
    }

    fn temp_root(label: &str) -> std::path::PathBuf {
        let id = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system time")
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "ripseek-impact-changed-{label}-{}-{id}-{timestamp}",
            std::process::id()
        ));
        fs::create_dir_all(&root).expect("create temporary repository");
        root
    }

    fn git(root: &Path, args: &[&str]) {
        let output = Command::new("git")
            .args(args)
            .current_dir(root)
            .output()
            .expect("run git fixture command");
        assert!(
            output.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&output.stderr)
        );
    }

    fn git_test_repo() -> std::path::PathBuf {
        let root = temp_root("repo");
        fs::create_dir_all(root.join("src")).expect("create src");
        fs::create_dir_all(root.join("tests")).expect("create tests");
        fs::write(root.join("src/lib.rs"), "pub fn greet() {}\n").expect("write baseline source");
        fs::write(
            root.join("tests/greet.rs"),
            "#[test]\nfn greeting_test() { greet(); }\n",
        )
        .expect("write linked test");
        git(&root, &["init", "--quiet"]);
        git(&root, &["add", "--", "src/lib.rs", "tests/greet.rs"]);
        git(
            &root,
            &[
                "-c",
                "user.name=Ripseek",
                "-c",
                "user.email=ripseek@example.invalid",
                "commit",
                "--quiet",
                "-m",
                "baseline",
            ],
        );
        fs::write(
            root.join("src/lib.rs"),
            "pub fn greet() {\n    greet_helper();\n}\nfn greet_helper() {}\n",
        )
        .expect("modify source");
        crate::index::build_index(&root, true).expect("build index");
        root
    }

    #[test]
    fn contracts_and_cyclic_traversal_ignore_unrelated_archived_symbols() {
        use crate::index::{FileEntry, ImportEntry, Index, SymbolEntry};

        fn report_with_irrelevant_symbols(irrelevant_count: usize) -> ImpactReport {
            let rows = [
                (
                    "function",
                    "target",
                    "pub fn target() -> Payload",
                    &["helper"][..],
                ),
                ("function", "helper", "fn helper()", &["target"][..]),
                ("function", "caller", "fn caller()", &["target"][..]),
                ("function", "upper", "fn upper()", &["caller"][..]),
                ("struct", "Payload", "struct Payload", &[][..]),
                (
                    "function",
                    "reference",
                    "pub fn reference(target: u32)",
                    &[][..],
                ),
                (
                    "function",
                    "duplicate",
                    "pub fn reference(target: u32)",
                    &[][..],
                ),
            ];
            let mut symbols = Vec::new();
            let mut offsets = vec![0];
            let mut names = Vec::new();
            for (id, (kind, name, signature, calls)) in rows.into_iter().enumerate() {
                // The last two rows share one rendered contract key. Keep the first name.
                let line = (id + 1).min(6) as u32;
                symbols.push(SymbolEntry {
                    id: id as u32,
                    file_id: 0,
                    kind: kind.to_owned(),
                    name: name.to_owned(),
                    signature: signature.to_owned(),
                    start_line: line,
                    end_line: line,
                });
                names.extend(calls.iter().map(|call| (*call).to_owned()));
                offsets.push(names.len() as u32);
            }
            for number in 0..irrelevant_count {
                let name = format!("unrelated_{number}");
                symbols.push(SymbolEntry {
                    id: symbols.len() as u32,
                    file_id: 0,
                    kind: "function".to_owned(),
                    signature: format!("pub fn {name}()"),
                    name,
                    start_line: 9,
                    end_line: 9,
                });
                offsets.push(names.len() as u32);
            }
            let mut index = Index::new(
                vec![FileEntry {
                    path: "src/lib.rs".to_owned(),
                    language: "rust".to_owned(),
                    line_count: 10,
                    hash: "a".repeat(64),
                }],
                symbols,
                vec![ImportEntry {
                    file_id: 0,
                    line: 8,
                    signature: "use example::target;".to_owned(),
                }],
                offsets,
                names,
            );
            index.rebuild_edges().unwrap();
            let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&index).unwrap();
            let archived = rkyv::access::<ArchivedIndex, rkyv::rancor::Error>(&bytes).unwrap();
            crate::index::schema::validate_archived(archived).unwrap();
            analyze_impact_named(
                archived,
                "target",
                &ImpactOptions {
                    file: None,
                    depth: 2,
                    time: 2.0,
                    epsilon: 0.0001,
                },
            )
            .unwrap()
        }

        let small = report_with_irrelevant_symbols(0);
        let large = report_with_irrelevant_symbols(4096);
        for json in [false, true] {
            assert_eq!(render_report(&large, json), render_report(&small, json));
        }
        assert_eq!(
            large.callees.iter().map(|node| node.id).collect::<Vec<_>>(),
            [1]
        );
        assert!(large.transitive_callees.is_empty());
        assert_eq!(large.direct_callers.len(), 2);
        assert_eq!(large.transitive_callers.len(), 1);
        assert_eq!(
            (
                large.transitive_callers[0].id,
                large.transitive_callers[0].distance
            ),
            (3, 2)
        );
        let contracts: Vec<_> = large
            .contracts
            .iter()
            .map(|c| (c.kind.as_str(), c.name.as_deref()))
            .collect();
        assert_eq!(
            contracts,
            [
                ("public_api", Some("target")),
                ("public_api", Some("reference")),
                ("type_declaration", Some("Payload")),
                ("import", None),
            ]
        );
    }

    #[test]
    fn parses_old_and_new_diff_hunk_ranges() {
        let mut ranges = Vec::new();
        append_hunk_ranges("@@ -4,2 +4,3 @@ fn greet()", &mut ranges);
        append_hunk_ranges("@@ -12 +13,0 @@", &mut ranges);
        assert_eq!(ranges.len(), 3);
        assert_eq!(
            (ranges[0].side, ranges[0].start_line, ranges[0].end_line),
            ("old", 4, 5)
        );
        assert_eq!(
            (ranges[1].side, ranges[1].start_line, ranges[1].end_line),
            ("new", 4, 6)
        );
        assert_eq!(
            (ranges[2].side, ranges[2].start_line, ranges[2].end_line),
            ("old", 12, 12)
        );
    }

    #[test]
    fn one_patch_preserves_staged_unstaged_and_non_text_changes() {
        let root = git_test_repo();
        let spaced = "src/a b/deleted.rs";
        let quoted = "src/caf\u{e9}.rs";
        fs::create_dir_all(root.join("src/a b")).unwrap();
        fs::write(root.join(spaced), "fn deleted() {}\n").unwrap();
        fs::write(root.join(quoted), "fn first() {}\n").unwrap();
        fs::write(root.join("image.bin"), [0, 1]).unwrap();
        git(&root, &["add", "--", spaced, quoted, "image.bin"]);
        git(
            &root,
            &[
                "-c",
                "user.name=Ripseek",
                "-c",
                "user.email=ripseek@example.invalid",
                "commit",
                "--quiet",
                "-m",
                "add fixtures",
            ],
        );
        git(&root, &["config", "core.quotePath", "true"]);
        fs::remove_file(root.join(spaced)).unwrap();
        fs::write(root.join(quoted), "fn second() {}\n").unwrap();
        fs::write(root.join("image.bin"), [0, 2]).unwrap();
        git(&root, &["add", "--", spaced, "image.bin"]);

        let staged = changed_diff(&root, true).unwrap();
        let files = parse_changed_files(&String::from_utf8_lossy(&staged));
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].path, "image.bin");
        assert!(files[0].ranges.is_empty());
        assert_eq!(files[1].path, spaced);
        assert_eq!(files[1].ranges.len(), 1);
        assert_eq!(files[1].ranges[0].side, "old");

        let unstaged = changed_diff(&root, false).unwrap();
        let files = parse_changed_files(&String::from_utf8_lossy(&unstaged));
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].path, quoted);
        assert_eq!(files[0].ranges.len(), 2);
        assert_eq!(files[1].path, "src/lib.rs");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn changed_impact_maps_symbols_and_dry_run_selects_linked_test_target() {
        let root = git_test_repo();
        let options = ImpactOptions {
            file: None,
            depth: 4,
            time: 2.0,
            epsilon: 0.0001,
        };
        let report = analyze_changed(&root, false, &options).expect("analyze unstaged diff");
        assert_eq!(report.files.len(), 1);
        assert!(report.symbols.iter().any(|target| target.name == "greet"));
        assert!(report
            .contracts
            .iter()
            .any(|contract| contract.kind == "public_api"));
        assert!(report
            .linked_tests
            .iter()
            .any(|test| test.path == "tests/greet.rs"));

        let rendered = render_changed_report(&report, true);
        let record: Value = serde_json::from_str(rendered.trim()).expect("valid changed JSON");
        assert_eq!(record["type"], "impact_changed");
        assert_eq!(record["changed_files"][0]["path"], "src/lib.rs");

        let mut output = Vec::new();
        let code = crate::tools::test::run_at(
            &root,
            crate::cli::TestArgs {
                dry_run: true,
                staged: false,
                json: true,
            },
            &mut output,
        )
        .expect("dry-run test selection");
        assert_eq!(code, 0);
        let plan: Value = serde_json::from_slice(&output).expect("valid dry-run JSON");
        assert_eq!(plan["targets"][0]["path"], "tests/greet.rs");
        assert_eq!(plan["targets"][0]["command"][2], "--test");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn changed_impact_reports_missing_index() {
        let root = temp_root("no-index");
        let options = ImpactOptions {
            file: None,
            depth: 4,
            time: 2.0,
            epsilon: 0.0001,
        };
        let error = analyze_changed(&root, false, &options).expect_err("missing index");
        assert!(error.contains("requires a valid index"), "{error}");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn changed_impact_reports_non_repository() {
        let root = temp_root("not-repo");
        fs::write(root.join("lib.rs"), "pub fn greet() {}\n").expect("write source");
        crate::index::build_index(&root, true).expect("build index");
        let options = ImpactOptions {
            file: None,
            depth: 4,
            time: 2.0,
            epsilon: 0.0001,
        };
        let error = analyze_changed(&root, false, &options).expect_err("not a git repository");
        assert!(error.contains("failed to read git changes"), "{error}");
        let _ = fs::remove_dir_all(root);
    }
}
