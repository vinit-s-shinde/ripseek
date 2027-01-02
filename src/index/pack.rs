//! Token-budgeted context packing for `ripseek pack` (alias `budget`).
//!
//! Candidates are selected from lexical query matches plus a bounded graph
//! neighborhood around the top lexical seeds, then scored with shaped spans,
//! clone/density signals, graph edges, and local `hk-relax` diffusion. An
//! Ising/QUBO-style objective is solved deterministically with greedy filling
//! plus 2-opt swaps under a hard token budget.

use crate::ast::syntax::{extract_symbols_with_parser, LanguageId};
use crate::cli::PackArgs;
use crate::index::build;
use crate::index::graph as index_graph;
use crate::index::hk::{self, DiffusionConfig, DiffusionDirection};
use crate::index::reuse::{FreshIndex, WarmIndexProvider};
use crate::index::schema::ArchivedIndex;
use crate::index::store;
use crate::search::dedup;
use crate::search::shape;
use ignore::{DirEntry, WalkBuilder};
use serde_json::{json, Map, Value};
use std::cmp::Ordering;
use std::collections::{BTreeSet, BinaryHeap, HashMap, HashSet, VecDeque};
use std::fs;
use std::io::{self, BufWriter, Write};
use std::path::Path;
use tree_sitter::Parser;

/// Default output token budget for `ripseek pack`.
pub const DEFAULT_MAX_TOKENS: usize = 4000;
/// Maximum number of candidate snippets considered by the QUBO solver.
pub const MAX_CANDIDATES: usize = 200;
/// Default diffusion epsilon used to rank candidates.
pub const PACK_DIFFUSION_EPSILON: f64 = 1e-4;
/// Default diffusion time used to rank candidates.
pub const PACK_DIFFUSION_TIME: f64 = 2.0;

const MAX_SOURCE_FILE_BYTES: u64 = 2 * 1024 * 1024;
const MAX_LEXICAL_CANDIDATES: usize = 80;
const MAX_LEXICAL_SEEDS: usize = 8;
const MAX_DIFFUSION_SEEDS: usize = 3;
const MAX_DIFFUSION_CANDIDATES: usize = 40;
const MAX_POOL: usize = 260;
const MAX_SWAPS: usize = 512;
const DUPLICATE_PENALTY: f64 = -1000.0;
const PAIR_GRAPH_BONUS: f64 = 0.18;
const PAIR_TYPE_BONUS: f64 = 0.35;
const RELEVANCE_WEIGHT: f64 = 2.0;
const BODY_LEXICAL_WEIGHT: f64 = 0.3;
const MOVE_EPSILON: f64 = 1e-12;

const QUERY_STOPWORDS: &[&str] = &[
    "the", "a", "an", "and", "or", "for", "to", "of", "in", "on", "with", "by", "from", "how",
    "what", "where", "when", "which", "is", "are", "be", "this", "that", "it", "as", "at", "into",
    "about", "please", "show", "find", "code", "file", "files", "me", "my",
];

/// How much of a selected symbol is rendered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnippetMode {
    Full,
    Signature,
}

impl SnippetMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Signature => "signature",
        }
    }
}

/// Approximate token count at four characters per token, including a trailing
/// newline. Empty text counts as zero tokens.
pub fn estimate_tokens(text: &str) -> usize {
    if text.is_empty() {
        0
    } else {
        (text.chars().count() + 1).div_ceil(4)
    }
}

/// Binary QUBO/Ising objective:
/// `sum_i unary[i] * x_i + sum_{i<j} pair[i][j] * x_i * x_j`.
#[derive(Debug, Clone)]
pub struct QuboProblem {
    pub unary: Vec<f64>,
    pub pair: Vec<Vec<f64>>,
    pub costs: Vec<usize>,
}

impl QuboProblem {
    /// Evaluate the objective for a boolean selection vector.
    pub fn objective(&self, selected: &[bool]) -> f64 {
        let mut value = 0.0;
        for i in 0..self.unary.len() {
            if !selected.get(i).copied().unwrap_or(false) {
                continue;
            }
            value += self.unary[i];
            for (j, &pair_weight) in self.pair[i].iter().enumerate().skip(i + 1) {
                if selected.get(j).copied().unwrap_or(false) {
                    value += pair_weight;
                }
            }
        }
        value
    }
}

/// Deterministic local-search solution to a QUBO problem.
#[derive(Debug, Clone)]
pub struct QuboSolution {
    pub selected: Vec<usize>,
    pub objective: f64,
    pub used_tokens: usize,
    pub swaps: usize,
}

/// Solve a QUBO objective with greedy adds plus improving 2-opt swaps while
/// enforcing the hard capacity `sum(costs[i] * x_i) <= budget`.
pub fn solve_qubo(problem: &QuboProblem, budget: usize) -> QuboSolution {
    let k = problem.unary.len();
    assert_eq!(problem.costs.len(), k, "cost vector length mismatch");
    assert_eq!(problem.pair.len(), k, "pair matrix row count mismatch");
    for row in &problem.pair {
        assert_eq!(row.len(), k, "pair matrix column count mismatch");
    }

    let mut selected = vec![false; k];
    let mut used = 0usize;
    let mut swaps = 0usize;

    while !crate::work::cancelled() {
        // Greedy fill: add the best positive-marginal candidate that fits.
        while !crate::work::cancelled() {
            let mut best: Option<(usize, f64)> = None;
            for j in 0..k {
                if selected[j] || used.saturating_add(problem.costs[j]) > budget {
                    continue;
                }
                let gain = marginal_gain(problem, &selected, j);
                if gain <= MOVE_EPSILON {
                    continue;
                }
                if better_candidate(gain, j, best) {
                    best = Some((j, gain));
                }
            }
            let Some((j, _)) = best else {
                break;
            };
            selected[j] = true;
            used += problem.costs[j];
        }

        // 2-opt exchange: flip one selected bit off and one unselected bit on.
        let mut best_swap: Option<(usize, usize, f64)> = None;
        for i in 0..k {
            if !selected[i] {
                continue;
            }
            let without_i = used.saturating_sub(problem.costs[i]);
            let remove_gain = marginal_gain(problem, &selected, i);
            for j in 0..k {
                if selected[j] || without_i.saturating_add(problem.costs[j]) > budget {
                    continue;
                }
                let add_gain = marginal_gain_without(problem, &selected, j, i);
                let delta = -remove_gain + add_gain;
                if delta <= MOVE_EPSILON {
                    continue;
                }
                let improves = match best_swap {
                    None => true,
                    Some((best_i, best_j, best_delta)) => {
                        delta > best_delta + MOVE_EPSILON
                            || ((delta - best_delta).abs() <= MOVE_EPSILON
                                && (i, j) < (best_i, best_j))
                    }
                };
                if improves {
                    best_swap = Some((i, j, delta));
                }
            }
        }
        if let Some((i, j, _)) = best_swap {
            selected[i] = false;
            selected[j] = true;
            used = used - problem.costs[i] + problem.costs[j];
            swaps += 1;
            if swaps >= MAX_SWAPS {
                break;
            }
            continue;
        }

        // Removal fallback in case a negative-marginal bit remains.
        let mut best_remove: Option<(usize, f64)> = None;
        for i in 0..k {
            if !selected[i] {
                continue;
            }
            let gain = marginal_gain(problem, &selected, i);
            if gain >= -MOVE_EPSILON {
                continue;
            }
            let improves = match best_remove {
                None => true,
                Some((best_i, best_gain)) => {
                    gain < best_gain - MOVE_EPSILON
                        || ((gain - best_gain).abs() <= MOVE_EPSILON && i < best_i)
                }
            };
            if improves {
                best_remove = Some((i, gain));
            }
        }
        if let Some((i, _)) = best_remove {
            selected[i] = false;
            used = used.saturating_sub(problem.costs[i]);
            swaps += 1;
            if swaps >= MAX_SWAPS {
                break;
            }
            continue;
        }
        break;
    }

    let selected_indices: Vec<usize> = (0..k).filter(|&index| selected[index]).collect();
    QuboSolution {
        selected: selected_indices,
        objective: problem.objective(&selected),
        used_tokens: used,
        swaps,
    }
}

fn marginal_gain(problem: &QuboProblem, selected: &[bool], candidate: usize) -> f64 {
    let mut gain = problem.unary[candidate];
    for (other, &is_selected) in selected.iter().enumerate() {
        if is_selected && other != candidate {
            gain += problem.pair[candidate][other];
        }
    }
    gain
}

fn marginal_gain_without(
    problem: &QuboProblem,
    selected: &[bool],
    candidate: usize,
    excluded: usize,
) -> f64 {
    let mut gain = problem.unary[candidate];
    for (other, &is_selected) in selected.iter().enumerate() {
        if is_selected && other != candidate && other != excluded {
            gain += problem.pair[candidate][other];
        }
    }
    gain
}

fn better_candidate(score: f64, index: usize, best: Option<(usize, f64)>) -> bool {
    match best {
        None => true,
        Some((best_index, best_score)) => {
            score > best_score + MOVE_EPSILON
                || ((score - best_score).abs() <= MOVE_EPSILON && index < best_index)
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct CandidateRole {
    lexical: bool,
    edge: Option<(u32, u32)>,
    force_full: bool,
}

#[derive(Debug, Clone)]
struct Candidate {
    id: u32,
    qualified: Option<String>,
    evidence: Option<super::references::Evidence>,
    name: String,
    kind: String,
    path: String,
    line: u32,
    end_line: u32,
    signature: String,
    content: String,
    mode: SnippetMode,
    tokens: BTreeSet<String>,
    lexical: f64,
    diffusion: f64,
    relevance: f64,
    noisy: bool,
    token_cost: usize,
    content_tokens: usize,
}

#[derive(Debug, Clone)]
struct PackStats {
    candidates: usize,
    dropped_boilerplate: usize,
    duplicate_pairs: usize,
    swaps: usize,
    lexical_seeds: Vec<String>,
    diffusion_iterations: usize,
    diffusion_visited: usize,
    diffusion_truncated: bool,
}

#[derive(Debug, Default)]
struct DiffusionTotals {
    iterations: usize,
    visited: usize,
    truncated: bool,
}

struct SourceCache<'a> {
    root: &'a Path,
    file: Option<(String, Option<Vec<String>>)>,
}

impl<'a> SourceCache<'a> {
    fn new(root: &'a Path) -> Self {
        Self { root, file: None }
    }

    fn body(&mut self, path: &str, start_line: u32, end_line: u32, signature: &str) -> String {
        if self.file.as_ref().is_none_or(|(cached, _)| cached != path) {
            self.file = Some((path.to_string(), read_source_lines(self.root, path)));
        }
        if let Some((_, Some(lines))) = &self.file {
            return body_from_lines(lines, start_line, end_line, signature);
        }
        signature.to_string()
    }
}

fn body_from_lines(lines: &[String], start_line: u32, end_line: u32, signature: &str) -> String {
    let start = (start_line as usize).saturating_sub(1);
    let end = (end_line as usize).min(lines.len());
    if start < end {
        let body = lines[start..end].join("\n");
        let trimmed = body.trim_end();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    signature.to_string()
}

fn read_source_lines(root: &Path, path: &str) -> Option<Vec<String>> {
    #[cfg(test)]
    perf_tests::record_source_read(path);
    let full_path = root.join(path);
    let metadata = fs::metadata(&full_path).ok()?;
    if !metadata.is_file() || metadata.len() > MAX_SOURCE_FILE_BYTES {
        return None;
    }
    let bytes = fs::read(&full_path).ok()?;
    if bytes.len() as u64 > MAX_SOURCE_FILE_BYTES || memchr::memchr(0, &bytes).is_some() {
        return None;
    }
    let source = String::from_utf8(bytes).ok()?;
    Some(source.lines().map(str::to_string).collect())
}

pub(crate) fn query_tokens(query: &str) -> Vec<String> {
    dedup::tokenize(query)
        .into_iter()
        .filter(|token| !QUERY_STOPWORDS.contains(&token.as_str()))
        .collect()
}

fn match_quality(query: &str, token: &str) -> f64 {
    if token == query {
        1.0
    } else if token.starts_with(query) || query.starts_with(token) {
        if token.len().min(query.len()) >= 2 {
            0.75
        } else {
            0.0
        }
    } else if token.contains(query) || (query.len() >= 4 && query.contains(token)) {
        0.45
    } else {
        0.0
    }
}

fn best_match(query: &str, tokens: &BTreeSet<String>) -> f64 {
    tokens
        .iter()
        .map(|token| match_quality(query, token))
        .fold(0.0, f64::max)
}

struct LexicalScore {
    metadata: f64,
    with_body: f64,
    metadata_covers_query: bool,
}

fn lexical_score(
    query_tokens: &[String],
    name_tokens: &BTreeSet<String>,
    signature_tokens: &BTreeSet<String>,
    path_tokens: &BTreeSet<String>,
    import_tokens: Option<&BTreeSet<String>>,
    body_tokens: Option<&BTreeSet<String>>,
) -> LexicalScore {
    #[cfg(test)]
    if let Some(tokens) = import_tokens {
        perf_tests::record_import_lookup(tokens);
    }
    let mut metadata = 0.0;
    let mut with_body = 0.0;
    let mut metadata_covers_query = !query_tokens.is_empty();
    for query in query_tokens {
        let best_metadata = best_match(query, name_tokens)
            .max(best_match(query, signature_tokens) * 0.55)
            .max(best_match(query, path_tokens) * 0.4)
            .max(import_tokens.map_or(0.0, |tokens| best_match(query, tokens) * 0.2));
        let body = body_tokens.map_or(0.0, |tokens| {
            best_match(query, tokens) * BODY_LEXICAL_WEIGHT
        });
        metadata += best_metadata;
        with_body += best_metadata.max(body);
        metadata_covers_query &= best_metadata >= BODY_LEXICAL_WEIGHT;
    }
    let terms = query_tokens.len().max(1) as f64;
    LexicalScore {
        metadata: metadata / terms,
        with_body: with_body / terms,
        metadata_covers_query,
    }
}

fn sort_lexical_hits(hits: &mut [(u32, f64)]) {
    hits.sort_unstable_by(|left, right| {
        right
            .1
            .total_cmp(&left.1)
            .then_with(|| left.0.cmp(&right.0))
    });
}

/// Score bodies using archived spans without reparsing. Retain one file and a bounded
/// shortlist at a time. A changed file invalidates the probe's snapshot.
fn indexed_body_hits(
    index: &ArchivedIndex,
    root: &Path,
    query_tokens: &[String],
    path_tokens: &[BTreeSet<String>],
    import_tokens: &[BTreeSet<String>],
) -> Result<Option<HashMap<u32, f64>>, String> {
    let mut hits = Vec::with_capacity(MAX_LEXICAL_CANDIDATES * 2);
    for symbols in index
        .symbols
        .as_slice()
        .chunk_by(|a, b| a.file_id == b.file_id)
    {
        crate::work::checkpoint()?;
        let file_id = symbols[0].file_id.to_native() as usize;
        let file = &index.files[file_id];
        let path = file.path.as_str();
        if shape::is_generated_path(Path::new(path)) {
            continue;
        }
        #[cfg(test)]
        perf_tests::record_source_read(path);
        let Some(read) = build::read_text_candidate(&root.join(path)) else {
            return Ok(None);
        };
        if read.hash != file.hash.as_str() {
            return Ok(None);
        }
        let source = read.source;
        let may_match = {
            let file_tokens = dedup::tokenize(&source);
            query_tokens
                .iter()
                .any(|query| best_match(query, &file_tokens) > 0.0)
        };
        if !may_match {
            continue;
        }
        let line_starts: Vec<_> = std::iter::once(0)
            .chain(memchr::memchr_iter(b'\n', source.as_bytes()).map(|offset| offset + 1))
            .collect();
        for symbol in symbols {
            crate::work::checkpoint()?;
            let start = (symbol.start_line.to_native() as usize).saturating_sub(1);
            let end = symbol.end_line.to_native() as usize;
            let Some(&start_offset) = line_starts.get(start) else {
                return Ok(None);
            };
            let end_offset = line_starts.get(end).copied().unwrap_or(source.len());
            let body_tokens = dedup::tokenize(&source[start_offset..end_offset]);
            let score = lexical_score(
                query_tokens,
                &dedup::tokenize(symbol.name.as_str()),
                &dedup::tokenize(symbol.signature.as_str()),
                &path_tokens[file_id],
                Some(&import_tokens[file_id]),
                Some(&body_tokens),
            );
            if score.with_body > score.metadata {
                hits.push((symbol.id.to_native(), score.with_body));
                if hits.len() == MAX_LEXICAL_CANDIDATES * 2 {
                    sort_lexical_hits(&mut hits);
                    hits.truncate(MAX_LEXICAL_CANDIDATES);
                }
            }
        }
    }
    sort_lexical_hits(&mut hits);
    hits.truncate(MAX_LEXICAL_CANDIDATES);
    Ok(Some(hits.into_iter().collect()))
}

fn density_score(content: &str, tokens: &BTreeSet<String>, noisy: bool) -> (f64, bool) {
    if dedup::is_low_entropy(content) {
        return (0.05, true);
    }
    let words = content.split_whitespace().count().max(1) as f64;
    let unique_ratio = (tokens.len() as f64 / words).clamp(0.0, 1.0);
    let mut density = 0.45 + 0.55 * unique_ratio;
    if tokens.is_empty() {
        density *= 0.5;
    }
    if noisy {
        density *= 0.6;
    }
    (density.clamp(0.0, 1.0), false)
}

fn jaccard(left: &BTreeSet<String>, right: &BTreeSet<String>) -> f64 {
    if left.is_empty() || right.is_empty() {
        return 0.0;
    }
    let intersection = left.intersection(right).count() as f64;
    let union = left.union(right).count() as f64;
    if union == 0.0 {
        0.0
    } else {
        intersection / union
    }
}

fn are_clones(left: &Candidate, right: &Candidate) -> bool {
    if left.id == right.id || left.mode != right.mode {
        return false;
    }
    if left.content.trim().is_empty() || right.content.trim().is_empty() {
        return false;
    }
    if left.content == right.content {
        return true;
    }
    left.mode == SnippetMode::Full
        && left.path == right.path
        && Path::new(&left.path)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("rs"))
        && jaccard(&left.tokens, &right.tokens) >= dedup::JACCARD_THRESHOLD
        && rust_function_text_without_name(left)
            .is_some_and(|text| rust_function_text_without_name(right) == Some(text))
}

// Preserve the existing treatment of copied Rust functions declared under a
// different name in the same file. Ignore only the declared name. Every other
// byte in the declaration and body must agree.
fn rust_function_text_without_name(candidate: &Candidate) -> Option<(&str, &str)> {
    if candidate.kind != "function" {
        return None;
    }
    let (prefix, _) = candidate.signature.split_once("fn ")?;
    let after_name = candidate
        .content
        .trim_start()
        .strip_prefix(prefix)?
        .strip_prefix("fn ")?
        .strip_prefix(candidate.name.as_str())?;
    after_name
        .trim_start()
        .starts_with(['(', '<'])
        .then_some((prefix, after_name))
}

fn connected(index: &ArchivedIndex, left: u32, right: u32) -> bool {
    if let Some(callees) = index.callees(left as usize) {
        if callees.contains(&right) {
            return true;
        }
    }
    if let Some(callees) = index.callees(right as usize) {
        if callees.contains(&left) {
            return true;
        }
    }
    false
}

fn type_reference_pair(type_candidate: &Candidate, other: &Candidate) -> bool {
    if !index_graph::is_type_declaration(&type_candidate.kind) {
        return false;
    }
    let type_tokens = dedup::tokenize(&type_candidate.name);
    if type_tokens.is_empty() {
        return false;
    }
    type_tokens.iter().any(|token| other.tokens.contains(token))
}

fn type_pair_bonus(left: &Candidate, right: &Candidate) -> bool {
    type_reference_pair(left, right) || type_reference_pair(right, left)
}

fn build_pair_matrix(candidates: &[Candidate], index: &ArchivedIndex) -> (Vec<Vec<f64>>, usize) {
    let k = candidates.len();
    let mut pair = vec![vec![0.0; k]; k];
    let mut duplicate_pairs = 0usize;
    for i in 0..k {
        for j in (i + 1)..k {
            let mut weight = 0.0;
            if are_clones(&candidates[i], &candidates[j]) {
                weight += DUPLICATE_PENALTY;
                duplicate_pairs += 1;
            } else {
                if connected(index, candidates[i].id, candidates[j].id) {
                    weight += PAIR_GRAPH_BONUS;
                }
                if type_pair_bonus(&candidates[i], &candidates[j]) {
                    weight += PAIR_TYPE_BONUS;
                }
            }
            pair[i][j] = weight;
            pair[j][i] = weight;
        }
    }
    (pair, duplicate_pairs)
}

fn round_output_relevance(relevance: f64) -> f64 {
    (relevance * 10_000.0).round() / 10_000.0
}

fn candidate_json(candidate: &Candidate) -> Value {
    let mut map = Map::new();
    map.insert("name".to_string(), Value::from(candidate.name.clone()));
    if let Some(key) = &candidate.qualified {
        map.insert("qualified".into(), json!(key));
    }
    if let Some(edge) = &candidate.evidence {
        map.insert("evidence".into(), json!(edge));
    }
    map.insert("kind".to_string(), Value::from(candidate.kind.clone()));
    map.insert("path".to_string(), Value::from(candidate.path.clone()));
    map.insert("start_line".to_string(), Value::from(candidate.line));
    map.insert("end_line".to_string(), Value::from(candidate.end_line));
    map.insert(
        "mode".to_string(),
        Value::from(candidate.mode.as_str().to_string()),
    );
    map.insert(
        "relevance".to_string(),
        json!(round_output_relevance(candidate.relevance)),
    );
    map.insert(
        "signature".to_string(),
        Value::from(candidate.signature.clone()),
    );
    if candidate.mode == SnippetMode::Full {
        map.insert("body".to_string(), Value::from(candidate.content.clone()));
    }
    map.insert("tokens".to_string(), Value::from(candidate.content_tokens));
    Value::Object(map)
}

fn human_block(candidate: &Candidate) -> String {
    let mut out = format!(
        "{}:{}-{} {} {} [{}] rel={:.3}\n{}\n",
        candidate.path,
        candidate.line,
        candidate.end_line,
        candidate.kind,
        candidate.name,
        candidate.mode.as_str(),
        candidate.relevance,
        candidate.content.trim_end()
    );
    if let Some(edge) = &candidate.evidence {
        out.push_str(&format!("  {edge}\n"));
    }
    out
}

fn candidate_block_cost(candidate: &Candidate, json_output: bool) -> usize {
    let text = if json_output {
        format!("{}\n", candidate_json(candidate))
    } else {
        human_block(candidate)
    };
    estimate_tokens(&text).max(1)
}

fn sanitize_query_header(query: &str) -> String {
    query
        .replace(['\n', '\r'], " ")
        .replace('"', "'")
        .trim()
        .to_string()
}

fn render_human(
    query: &str,
    max_tokens: usize,
    snippets: &[Candidate],
    stats: &PackStats,
) -> String {
    let mut out = format!(
        "pack: query=\"{}\" max_tokens={} snippets={} candidates={}\n",
        sanitize_query_header(query),
        max_tokens,
        snippets.len(),
        stats.candidates
    );
    for snippet in snippets {
        out.push_str(&human_block(snippet));
    }
    out
}

fn render_json(
    query: &str,
    max_tokens: usize,
    snippets: &[Candidate],
    stats: &PackStats,
) -> String {
    let record = json!({
        "type": "pack",
        "query": query,
        "max_tokens": max_tokens,
        "snippets": snippets.iter().map(candidate_json).collect::<Vec<_>>(),
        "stats": {
            "candidates": stats.candidates,
            "selected": snippets.len(),
            "dropped_boilerplate": stats.dropped_boilerplate,
            "duplicate_pairs": stats.duplicate_pairs,
            "swaps": stats.swaps,
            "lexical_seeds": stats.lexical_seeds.clone(),
            "diffusion": {
                "iterations": stats.diffusion_iterations,
                "visited": stats.diffusion_visited,
                "truncated": stats.diffusion_truncated,
            },
        },
    });
    format!("{record}\n")
}

/// Entry point for `ripseek pack --query <TEXT> --max-tokens <N> [PATH]`.
pub fn run(args: PackArgs) -> Result<i32, String> {
    let output =
        pack_text_with_provider(&args.path, &args.query, args.max_tokens, args.json, None)?;
    let stdout = io::stdout();
    let mut out = BufWriter::new(stdout.lock());
    out.write_all(output.as_bytes())
        .map_err(|err| format!("failed to write output: {err}"))?;
    out.flush()
        .map_err(|err| format!("failed to write output: {err}"))?;
    Ok(0)
}

pub(crate) fn pack_text_with_provider(
    root: &Path,
    query: &str,
    max_tokens: usize,
    json_output: bool,
    provider: Option<&dyn WarmIndexProvider>,
) -> Result<String, String> {
    let query = query.trim();
    if query.is_empty() {
        return Err("query must not be empty".to_string());
    }
    let tokens = query_tokens(query);
    if tokens.is_empty() {
        return Err("query must contain at least one searchable term".to_string());
    }
    if max_tokens == 0 {
        return Err("max tokens must be at least 1".to_string());
    }
    build::validate_root(root)?;
    let fresh_index = if store::index_path(root).is_file() {
        let canonical_root = fs::canonicalize(root)
            .map_err(|err| format!("failed to resolve {}: {err}", root.display()))?;
        FreshIndex::open(root, provider).filter(|index| {
            index.index_root() == canonical_root.as_path() && index.scope_prefix().is_empty()
        })
    } else {
        None
    };
    if let Some(index) = fresh_index {
        return pack_output(
            index.archived(),
            root,
            query,
            &tokens,
            max_tokens,
            json_output,
        );
    }
    fallback_pack_output(root, query, &tokens, max_tokens, json_output)
}

pub(crate) fn pack_output(
    index: &ArchivedIndex,
    root: &Path,
    query: &str,
    query_tokens: &[String],
    max_tokens: usize,
    json_output: bool,
) -> Result<String, String> {
    let files = index.files.as_slice();
    let mut path_tokens: Vec<BTreeSet<String>> = Vec::with_capacity(files.len());
    for file in files {
        crate::work::checkpoint()?;
        path_tokens.push(dedup::tokenize(file.path.as_str()));
    }
    let mut import_tokens: Vec<BTreeSet<String>> = vec![BTreeSet::new(); files.len()];
    for import in index.imports.as_slice() {
        crate::work::checkpoint()?;
        let file_id = import.file_id.to_native() as usize;
        if let Some(set) = import_tokens.get_mut(file_id) {
            for token in dedup::tokenize(import.signature.as_str()) {
                set.insert(token);
            }
        }
    }

    #[cfg(test)]
    perf_tests::record_import_sets(&import_tokens);
    let is_generated_symbol = |id: u32| {
        let symbol = &index.symbols[id as usize];
        let file = &files[symbol.file_id.to_native() as usize];
        shape::is_generated_path(Path::new(file.path.as_str()))
    };
    let mut metadata_covers_query = false;
    let mut lexical_hits: Vec<(u32, f64)> = Vec::new();
    for symbol in index.symbols.as_slice() {
        crate::work::checkpoint()?;
        let id = symbol.id.to_native();
        let file_id = symbol.file_id.to_native() as usize;
        let name_tokens = dedup::tokenize(symbol.name.as_str());
        let signature_tokens = dedup::tokenize(symbol.signature.as_str());
        let score = lexical_score(
            query_tokens,
            &name_tokens,
            &signature_tokens,
            &path_tokens[file_id],
            Some(&import_tokens[file_id]),
            None,
        );
        if score.metadata > 0.0 {
            lexical_hits.push((id, score.metadata));
        }
        metadata_covers_query =
            metadata_covers_query || (score.metadata_covers_query && !is_generated_symbol(id));
    }
    // Skip the body probe when one non-generated declaration already has
    // metadata evidence as strong as an exact body match for every term.
    let body_hits = if metadata_covers_query {
        HashMap::new()
    } else {
        let Some(hits) =
            indexed_body_hits(index, root, query_tokens, &path_tokens, &import_tokens)?
        else {
            return fallback_pack_output(root, query, query_tokens, max_tokens, json_output);
        };
        lexical_hits.retain(|(id, _)| !hits.contains_key(id));
        lexical_hits.extend(hits.iter().map(|(&id, &score)| (id, score)));
        hits
    };
    let max_lexical = lexical_hits
        .iter()
        .map(|(_, score)| *score)
        .fold(0.0, f64::max);
    if max_lexical > 0.0 {
        for (_, score) in &mut lexical_hits {
            *score /= max_lexical;
        }
    }
    sort_lexical_hits(&mut lexical_hits);
    let lexical_scores: HashMap<u32, f64> = lexical_hits.iter().copied().collect();
    let seeds: Vec<u32> = lexical_hits
        .iter()
        .filter(|(id, _)| !is_generated_symbol(*id))
        .take(MAX_LEXICAL_SEEDS)
        .map(|(id, _)| *id)
        .collect();

    let mut diffusion_scores: HashMap<u32, f64> = HashMap::new();
    let mut diffusion_totals = DiffusionTotals::default();
    let mut diffusion_visited: HashSet<u32> = HashSet::new();
    if !seeds.is_empty() {
        let config = DiffusionConfig::new(DiffusionDirection::Both)
            .with_time(PACK_DIFFUSION_TIME)
            .with_epsilon(PACK_DIFFUSION_EPSILON);
        for &seed in seeds.iter().take(MAX_DIFFUSION_SEEDS) {
            let diffusion = hk::diffuse_archived(index, seed, &config)?;
            diffusion_totals.iterations = diffusion_totals.iterations.max(diffusion.iterations);
            diffusion_totals.truncated |= diffusion.truncated;
            let max_score = diffusion
                .scores
                .iter()
                .map(|(_, score)| *score)
                .fold(0.0, f64::max);
            for (id, score) in diffusion.scores {
                diffusion_visited.insert(id);
                let normalized = if max_score > 0.0 {
                    score / max_score
                } else {
                    0.0
                };
                let entry = diffusion_scores.entry(id).or_insert(0.0);
                if normalized > *entry {
                    *entry = normalized;
                }
            }
        }
        diffusion_totals.visited = diffusion_visited.len();
    }

    let mut roles: HashMap<u32, CandidateRole> = HashMap::new();
    let hot_ids: HashSet<u32> = lexical_hits
        .iter()
        .filter(|(id, _)| !is_generated_symbol(*id))
        .take(MAX_DIFFUSION_SEEDS)
        .map(|(id, _)| *id)
        .collect();
    for &(id, _) in lexical_hits.iter().take(MAX_LEXICAL_CANDIDATES) {
        let role = roles.entry(id).or_default();
        role.lexical = true;
        role.force_full = hot_ids.contains(&id) || body_hits.contains_key(&id);
    }
    let mut caller_queue: VecDeque<(u32, usize)> = VecDeque::new();
    let mut callee_queue: VecDeque<(u32, usize)> = VecDeque::new();
    let mut seen_callers: HashSet<u32> = seeds.iter().copied().collect();
    let mut seen_callees: HashSet<u32> = seeds.iter().copied().collect();
    for &seed in &seeds {
        if let Some(callers) = index.callers(seed as usize) {
            for id in callers {
                if roles.len() >= MAX_POOL && !roles.contains_key(&id) {
                    continue;
                }
                roles.entry(id).or_default().edge.get_or_insert((id, seed));
                roles
                    .entry(seed)
                    .or_default()
                    .edge
                    .get_or_insert((id, seed));
                if seen_callers.insert(id) {
                    caller_queue.push_back((id, 1));
                }
            }
        }
        if let Some(callees) = index.callees(seed as usize) {
            for id in callees {
                if roles.len() >= MAX_POOL && !roles.contains_key(&id) {
                    continue;
                }
                let role = roles.entry(id).or_default();
                role.force_full = true;
                role.edge.get_or_insert((seed, id));
                roles
                    .entry(seed)
                    .or_default()
                    .edge
                    .get_or_insert((seed, id));
                if seen_callees.insert(id) {
                    callee_queue.push_back((id, 1));
                }
            }
        }
    }
    while let Some((node, depth)) = caller_queue.pop_front() {
        if depth >= 2 || roles.len() >= MAX_POOL {
            continue;
        }
        if let Some(callers) = index.callers(node as usize) {
            for id in callers {
                if roles.len() >= MAX_POOL && !roles.contains_key(&id) {
                    continue;
                }
                roles.entry(id).or_default().edge.get_or_insert((id, node));
                if seen_callers.insert(id) {
                    caller_queue.push_back((id, depth + 1));
                }
            }
        }
    }
    while let Some((node, depth)) = callee_queue.pop_front() {
        if depth >= 2 || roles.len() >= MAX_POOL {
            continue;
        }
        if let Some(callees) = index.callees(node as usize) {
            for id in callees {
                if roles.len() >= MAX_POOL && !roles.contains_key(&id) {
                    continue;
                }
                let role = roles.entry(id).or_default();
                role.force_full = true;
                role.edge.get_or_insert((node, id));
                if seen_callees.insert(id) {
                    callee_queue.push_back((id, depth + 1));
                }
            }
        }
    }
    let mut diffused: Vec<(u32, f64)> = diffusion_scores.iter().map(|(&id, &s)| (id, s)).collect();
    diffused.sort_by(|left, right| {
        right
            .1
            .total_cmp(&left.1)
            .then_with(|| left.0.cmp(&right.0))
    });
    for (id, _) in diffused.into_iter().take(MAX_DIFFUSION_CANDIDATES) {
        if roles.len() >= MAX_POOL && !roles.contains_key(&id) {
            continue;
        }
        let Some(meta) = index_graph::symbol_meta(index, id) else {
            continue;
        };
        let role = roles.entry(id).or_default();
        if index_graph::is_type_declaration(&meta.kind) {
            role.force_full = true;
        }
    }

    let mut roles: Vec<_> = roles
        .into_iter()
        .filter_map(|(id, role)| Some((id, role, index_graph::symbol_meta(index, id)?)))
        .collect();
    // Group both snippet modes by path so one cache entry serves the whole file.
    roles.sort_unstable_by(|left, right| left.2.path.cmp(&right.2.path));

    let mut dropped_boilerplate = 0usize;
    let mut source_cache = SourceCache::new(root);
    let mut candidates: Vec<Candidate> = Vec::new();
    for (id, role, meta) in roles {
        let noisy = shape::is_noisy_path(Path::new(&meta.path));
        if shape::is_generated_path(Path::new(&meta.path)) {
            dropped_boilerplate += 1;
            continue;
        }
        let mode = if role.force_full {
            SnippetMode::Full
        } else {
            SnippetMode::Signature
        };
        let content = match mode {
            SnippetMode::Full => {
                source_cache.body(&meta.path, meta.start_line, meta.end_line, &meta.signature)
            }
            SnippetMode::Signature => {
                if role.lexical {
                    let body = source_cache.body(
                        &meta.path,
                        meta.start_line,
                        meta.end_line,
                        &meta.signature,
                    );
                    if dedup::is_low_entropy(&body) {
                        dropped_boilerplate += 1;
                        continue;
                    }
                }
                meta.signature.clone()
            }
        };
        if content.trim().is_empty() {
            dropped_boilerplate += 1;
            continue;
        }
        let tokens = dedup::tokenize(&content);
        let (density, boilerplate) = density_score(&content, &tokens, noisy);
        if boilerplate {
            dropped_boilerplate += 1;
            continue;
        }
        let lexical = lexical_scores.get(&id).copied().unwrap_or(0.0);
        let diffusion = diffusion_scores.get(&id).copied().unwrap_or(0.0);
        let relevance = (lexical * 0.62 + diffusion * 0.28 + density * 0.10).clamp(0.0, 1.0);
        let content_tokens = estimate_tokens(&content);
        let mut candidate = Candidate {
            id,
            qualified: Some(index.contexts[id as usize].qualified.as_str().into()),
            evidence: role
                .edge
                .and_then(|(source, target)| index.edge_evidence(source, target)),
            name: meta.name,
            kind: meta.kind,
            path: meta.path,
            line: meta.start_line,
            end_line: meta.end_line,
            signature: meta.signature,
            content,
            mode,
            tokens,
            lexical,
            diffusion,
            relevance,
            noisy,
            token_cost: 0,
            content_tokens,
        };
        candidate.token_cost = candidate_block_cost(&candidate, json_output);
        candidates.push(candidate);
    }
    candidates.sort_by(|left, right| {
        right
            .relevance
            .total_cmp(&left.relevance)
            .then_with(|| right.lexical.total_cmp(&left.lexical))
            .then_with(|| right.diffusion.total_cmp(&left.diffusion))
            .then_with(|| left.path.cmp(&right.path))
            .then_with(|| left.line.cmp(&right.line))
            .then_with(|| left.name.cmp(&right.name))
            .then_with(|| left.id.cmp(&right.id))
    });
    if candidates.len() > MAX_CANDIDATES {
        candidates.truncate(MAX_CANDIDATES);
    }

    let (pair, duplicate_pairs) = build_pair_matrix(&candidates, index);
    let unary: Vec<f64> = candidates
        .iter()
        .map(|candidate| {
            let noisy_penalty = if candidate.noisy { 0.22 } else { 0.0 };
            let generic_penalty =
                if candidate.lexical <= 0.0 && hk::is_generic_name(&candidate.name) {
                    0.5
                } else {
                    0.0
                };
            candidate.relevance * RELEVANCE_WEIGHT - noisy_penalty - generic_penalty
        })
        .collect();
    let costs: Vec<usize> = candidates
        .iter()
        .map(|candidate| candidate.token_cost)
        .collect();
    let problem = QuboProblem { unary, pair, costs };

    let lexical_seeds: Vec<String> = seeds
        .iter()
        .take(MAX_DIFFUSION_SEEDS)
        .filter_map(|&id| index_graph::symbol_meta(index, id))
        .map(|meta| meta.name)
        .collect();
    let mut stats = PackStats {
        candidates: candidates.len(),
        dropped_boilerplate,
        duplicate_pairs,
        swaps: 0,
        lexical_seeds,
        diffusion_iterations: diffusion_totals.iterations,
        diffusion_visited: diffusion_totals.visited,
        diffusion_truncated: diffusion_totals.truncated,
    };

    stats.candidates = candidates.len();
    Ok(select_and_render(
        query,
        max_tokens,
        json_output,
        candidates,
        problem,
        stats,
    ))
}

fn select_and_render(
    query: &str,
    max_tokens: usize,
    json_output: bool,
    candidates: Vec<Candidate>,
    problem: QuboProblem,
    mut stats: PackStats,
) -> String {
    let empty_output = if json_output {
        render_json(query, max_tokens, &[], &stats)
    } else {
        render_human(query, max_tokens, &[], &stats)
    };
    let solver_budget = max_tokens.saturating_sub(estimate_tokens(&empty_output));
    let solution = solve_qubo(&problem, solver_budget);
    stats.swaps = solution.swaps;

    let mut selected: Vec<Candidate> = solution
        .selected
        .iter()
        .filter_map(|&index| candidates.get(index).cloned())
        .collect();
    selected.sort_by(|left, right| {
        right
            .relevance
            .total_cmp(&left.relevance)
            .then_with(|| left.path.cmp(&right.path))
            .then_with(|| left.line.cmp(&right.line))
            .then_with(|| left.name.cmp(&right.name))
            .then_with(|| left.id.cmp(&right.id))
    });
    let mut deduped: Vec<Candidate> = Vec::with_capacity(selected.len());
    for candidate in selected {
        if deduped.iter().any(|kept| are_clones(kept, &candidate)) {
            continue;
        }
        deduped.push(candidate);
    }
    let mut selected = deduped;

    let mut output = if json_output {
        render_json(query, max_tokens, &selected, &stats)
    } else {
        render_human(query, max_tokens, &selected, &stats)
    };
    while estimate_tokens(&output) > max_tokens && !selected.is_empty() {
        selected.pop();
        output = if json_output {
            render_json(query, max_tokens, &selected, &stats)
        } else {
            render_human(query, max_tokens, &selected, &stats)
        };
    }
    if estimate_tokens(&output) > max_tokens {
        output.clear();
    }
    output
}

struct FallbackCandidate {
    snippet: Candidate,
    ordinal: usize,
    density: f64,
    normalized_lexical: f64,
}

impl FallbackCandidate {
    fn raw_order(&self, other: &Self) -> Ordering {
        let left = &self.snippet;
        let right = &other.snippet;
        right
            .lexical
            .total_cmp(&left.lexical)
            .then_with(|| left.path.cmp(&right.path))
            .then_with(|| left.line.cmp(&right.line))
            .then_with(|| left.name.cmp(&right.name))
            .then_with(|| self.ordinal.cmp(&other.ordinal))
    }

    fn score(&mut self, mode: SnippetMode) -> bool {
        let candidate = &mut self.snippet;
        candidate.mode = mode;
        if mode == SnippetMode::Signature {
            candidate.content = candidate.signature.clone();
        }
        candidate.tokens = dedup::tokenize(&candidate.content);
        let (density, boilerplate) =
            density_score(&candidate.content, &candidate.tokens, candidate.noisy);
        self.density = density;
        !boilerplate
    }

    fn normalize(&mut self, max_lexical: f64) {
        self.normalized_lexical = self.snippet.lexical / max_lexical;
        self.snippet.relevance =
            (self.normalized_lexical * 0.9 + self.density * 0.1).clamp(0.0, 1.0);
    }
}

impl Ord for FallbackCandidate {
    fn cmp(&self, other: &Self) -> Ordering {
        let left = &self.snippet;
        let right = &other.snippet;
        right
            .relevance
            .total_cmp(&left.relevance)
            .then_with(|| other.normalized_lexical.total_cmp(&self.normalized_lexical))
            .then_with(|| left.path.cmp(&right.path))
            .then_with(|| left.line.cmp(&right.line))
            .then_with(|| left.name.cmp(&right.name))
            // The previous stable sort kept raw rank order for equal final keys.
            .then_with(|| self.raw_order(other))
    }
}

impl PartialOrd for FallbackCandidate {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for FallbackCandidate {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}

impl Eq for FallbackCandidate {}

struct FallbackCandidates {
    seeds: Vec<FallbackCandidate>,
    signatures: BinaryHeap<FallbackCandidate>,
    normalizer: f64,
    signatures_truncated: bool,
    dropped_boilerplate: usize,
}

impl FallbackCandidates {
    fn new(normalizer: f64) -> Self {
        Self {
            seeds: Vec::with_capacity(MAX_DIFFUSION_SEEDS),
            signatures: BinaryHeap::with_capacity(MAX_CANDIDATES),
            normalizer,
            signatures_truncated: false,
            dropped_boilerplate: 0,
        }
    }

    fn max_lexical(&self) -> Option<f64> {
        self.seeds.first().map(|seed| seed.snippet.lexical)
    }

    fn push(&mut self, snippet: Candidate, ordinal: usize) {
        let mut candidate = FallbackCandidate {
            snippet,
            ordinal,
            density: 0.0,
            normalized_lexical: 0.0,
        };
        let rank = self
            .seeds
            .partition_point(|seed| seed.raw_order(&candidate).is_lt());
        if rank < MAX_DIFFUSION_SEEDS {
            if self.seeds.len() < MAX_DIFFUSION_SEEDS {
                self.seeds.insert(rank, candidate);
                return;
            }
            let displaced = self.seeds.pop().expect("seed list is full");
            self.seeds.insert(rank, candidate);
            candidate = displaced;
        }

        if !candidate.score(SnippetMode::Signature) {
            self.dropped_boilerplate += 1;
            return;
        }
        candidate.normalize(self.normalizer);
        if self.signatures.len() < MAX_CANDIDATES {
            self.signatures.push(candidate);
        } else {
            self.signatures_truncated = true;
            let mut worst = self.signatures.peek_mut().expect("signature heap is full");
            if candidate < *worst {
                *worst = candidate;
            }
        }
    }

    fn finish(self, json_output: bool) -> (Vec<Candidate>, usize) {
        let max_lexical = self.max_lexical().unwrap_or(1.0);
        let mut retained = self.signatures.into_vec();
        let mut dropped = self.dropped_boilerplate;
        for mut seed in self.seeds {
            if seed.score(SnippetMode::Full) {
                retained.push(seed);
            } else {
                dropped += 1;
            }
        }
        for candidate in &mut retained {
            candidate.normalize(max_lexical);
        }
        retained.sort_unstable();
        retained.truncate(MAX_CANDIDATES);
        let snippets = retained
            .into_iter()
            .map(|mut candidate| {
                candidate.snippet.lexical = candidate.normalized_lexical;
                candidate.snippet.content_tokens = estimate_tokens(&candidate.snippet.content);
                candidate.snippet.token_cost =
                    candidate_block_cost(&candidate.snippet, json_output);
                candidate.snippet
            })
            .collect();
        (snippets, dropped)
    }
}

fn fallback_pack_output(
    root: &Path,
    query: &str,
    query_tokens: &[String],
    max_tokens: usize,
    json_output: bool,
) -> Result<String, String> {
    let mut candidates = FallbackCandidates::new(1.0);
    let mut generated = scan_fallback_candidates(root, query_tokens, |candidate, ordinal| {
        candidates.push(candidate, ordinal)
    });
    if let Some(max_lexical) = candidates.max_lexical() {
        // A lower maximum increases the lexical weight relative to density.
        // Replay the scan at the exact scale if we already discarded signatures.
        if candidates.signatures_truncated && max_lexical != candidates.normalizer {
            candidates = FallbackCandidates::new(max_lexical);
            generated = scan_fallback_candidates(root, query_tokens, |candidate, ordinal| {
                candidates.push(candidate, ordinal)
            });
        }
    } else {
        crate::lang::missing_scope(root)?;
    }
    let (filtered, boilerplate) = candidates.finish(json_output);
    Ok(render_fallback_candidates(
        query,
        max_tokens,
        json_output,
        filtered,
        generated + boilerplate,
    ))
}

fn scan_fallback_candidates(
    root: &Path,
    query_tokens: &[String],
    mut visit: impl FnMut(Candidate, usize),
) -> usize {
    let mut parser = Parser::new();
    let mut builder = WalkBuilder::new(root);
    builder
        .hidden(true)
        .git_ignore(true)
        .git_global(true)
        .git_exclude(true)
        .ignore(true)
        .parents(true)
        .require_git(false)
        .filter_entry(|entry| !is_hard_skipped_dir(entry));

    let mut ordinal = 0;
    let mut dropped_boilerplate = 0usize;
    for result in builder.build() {
        if crate::work::cancelled() {
            break;
        }
        let Ok(entry) = result else {
            continue;
        };
        if !entry.file_type().is_some_and(|kind| kind.is_file()) {
            continue;
        }
        let path = entry.path();
        let Some(language) = LanguageId::from_path(path) else {
            continue;
        };
        let Some(source) = read_fallback_source(path) else {
            continue;
        };
        let relative_path = path
            .strip_prefix(root)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/");
        let path_tokens = dedup::tokenize(&relative_path);
        for symbol in extract_symbols_with_parser(&source, language, &mut parser) {
            if symbol.is_import() {
                continue;
            }
            let Some(name) = symbol.name.as_deref() else {
                continue;
            };
            if shape::is_generated_path(Path::new(&relative_path)) {
                dropped_boilerplate += 1;
                continue;
            }
            let signature = symbol.signature.text.clone();
            let content = symbol
                .text(&source)
                .replace("\r\n", "\n")
                .trim_end()
                .to_string();
            let content = if content.trim().is_empty() {
                signature.clone()
            } else {
                content
            };
            let body_tokens = dedup::tokenize(&content);
            let raw = lexical_score(
                query_tokens,
                &dedup::tokenize(name),
                &dedup::tokenize(&signature),
                &path_tokens,
                None,
                Some(&body_tokens),
            )
            .with_body;
            if raw <= 0.0 {
                continue;
            }
            let candidate = Candidate {
                id: u32::try_from(ordinal).unwrap_or(u32::MAX),
                qualified: None,
                evidence: None,
                name: name.to_string(),
                kind: symbol.kind.to_string(),
                path: relative_path.clone(),
                line: u32::try_from(symbol.span.start).unwrap_or(u32::MAX),
                end_line: u32::try_from(symbol.span.end).unwrap_or(u32::MAX),
                signature,
                content,
                mode: SnippetMode::Full,
                tokens: BTreeSet::new(),
                lexical: raw,
                diffusion: 0.0,
                relevance: 0.0,
                noisy: shape::is_noisy_path(Path::new(&relative_path)),
                token_cost: 0,
                content_tokens: 0,
            };
            visit(candidate, ordinal);
            ordinal += 1;
        }
    }
    dropped_boilerplate
}

fn render_fallback_candidates(
    query: &str,
    max_tokens: usize,
    json_output: bool,
    filtered: Vec<Candidate>,
    dropped_boilerplate: usize,
) -> String {
    let (pair, duplicate_pairs) = build_fallback_pair_matrix(&filtered);
    let lexical_seeds = filtered
        .iter()
        .take(MAX_DIFFUSION_SEEDS)
        .map(|candidate| candidate.name.clone())
        .collect();
    let stats = PackStats {
        candidates: filtered.len(),
        dropped_boilerplate,
        duplicate_pairs,
        swaps: 0,
        lexical_seeds,
        diffusion_iterations: 0,
        diffusion_visited: 0,
        diffusion_truncated: false,
    };
    let unary = filtered
        .iter()
        .map(|candidate| {
            let noisy_penalty = if candidate.noisy { 0.22 } else { 0.0 };
            candidate.relevance * RELEVANCE_WEIGHT - noisy_penalty
        })
        .collect();
    let costs = filtered
        .iter()
        .map(|candidate| candidate.token_cost)
        .collect();
    let problem = QuboProblem { unary, pair, costs };
    select_and_render(query, max_tokens, json_output, filtered, problem, stats)
}

fn read_fallback_source(path: &Path) -> Option<String> {
    let metadata = fs::metadata(path).ok()?;
    if !metadata.is_file() || metadata.len() > MAX_SOURCE_FILE_BYTES {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    if bytes.len() as u64 > MAX_SOURCE_FILE_BYTES || memchr::memchr(0, &bytes).is_some() {
        return None;
    }
    String::from_utf8(bytes).ok()
}

fn is_hard_skipped_dir(entry: &DirEntry) -> bool {
    if entry.depth() == 0 {
        return false;
    }
    let Some(name) = entry.file_name().to_str() else {
        return false;
    };
    entry.file_type().is_some_and(|kind| kind.is_dir())
        && build::HARD_SKIP_DIRS
            .iter()
            .any(|skipped| name.eq_ignore_ascii_case(skipped))
}

fn build_fallback_pair_matrix(candidates: &[Candidate]) -> (Vec<Vec<f64>>, usize) {
    let mut pair = vec![vec![0.0; candidates.len()]; candidates.len()];
    let mut duplicate_pairs = 0;
    for left in 0..candidates.len() {
        for right in (left + 1)..candidates.len() {
            let weight = if are_clones(&candidates[left], &candidates[right]) {
                duplicate_pairs += 1;
                DUPLICATE_PENALTY
            } else if type_pair_bonus(&candidates[left], &candidates[right]) {
                PAIR_TYPE_BONUS
            } else {
                0.0
            };
            pair[left][right] = weight;
            pair[right][left] = weight;
        }
    }
    (pair, duplicate_pairs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_root(label: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "ripseek-pack-{label}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("system time")
                .as_nanos()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("src")).expect("create temp root");
        root
    }

    #[test]
    fn estimates_tokens_with_trailing_newline_convention() {
        assert_eq!(estimate_tokens(""), 0);
        assert_eq!(estimate_tokens("abc"), 1);
        assert_eq!(estimate_tokens("abcd"), 2);
        assert_eq!(estimate_tokens("abcde"), 2);
        assert_eq!(estimate_tokens(&"x".repeat(400)), 101);
    }

    #[test]
    fn qubo_enforces_budget_and_rewards_pairs() {
        let problem = QuboProblem {
            unary: vec![0.9, 0.2, 0.75],
            pair: vec![
                vec![0.0, 0.8, 0.0],
                vec![0.8, 0.0, 0.0],
                vec![0.0, 0.0, 0.0],
            ],
            costs: vec![4, 4, 4],
        };
        let budgeted = solve_qubo(&problem, 8);
        assert_eq!(budgeted.selected, vec![0, 1]);
        assert!(budgeted.used_tokens <= 8);
        let objective = problem.objective(&[true, true, false]);
        assert!((budgeted.objective - objective).abs() < 1e-9);
        assert!(budgeted.objective > problem.objective(&[true, false, true]));

        let tight = solve_qubo(&problem, 4);
        assert_eq!(tight.selected, vec![0]);
        assert!(tight.used_tokens <= 4);
    }

    #[test]
    fn qubo_penalizes_duplicate_candidates() {
        let problem = QuboProblem {
            unary: vec![0.9, 0.8],
            pair: vec![vec![0.0, DUPLICATE_PENALTY], vec![DUPLICATE_PENALTY, 0.0]],
            costs: vec![4, 4],
        };
        let solution = solve_qubo(&problem, 8);
        assert_eq!(solution.selected, vec![0]);
        assert!(solution.objective > 0.0);
    }

    #[test]
    fn qubo_two_opt_swap_improves_greedy_selection() {
        // Greedy takes A (0.9) then B (0.8), but swapping A for D unlocks the
        // strong B-D pair: 0.8 + 0.1 + 1.0 = 1.9 > 1.7.
        let problem = QuboProblem {
            unary: vec![0.9, 0.8, 0.1],
            pair: vec![
                vec![0.0, 0.0, 0.0],
                vec![0.0, 0.0, 1.0],
                vec![0.0, 1.0, 0.0],
            ],
            costs: vec![5, 5, 5],
        };
        let solution = solve_qubo(&problem, 10);
        assert_eq!(solution.selected, vec![1, 2]);
        assert_eq!(solution.swaps, 1);
        assert!(solution.used_tokens <= 10);
        assert!((solution.objective - 1.9).abs() < 1e-9);
    }

    #[test]
    fn qubo_never_exceeds_capacity_for_oversized_candidates() {
        let problem = QuboProblem {
            unary: vec![2.0, 1.0],
            pair: vec![vec![0.0, 0.0], vec![0.0, 0.0]],
            costs: vec![10, 20],
        };
        let solution = solve_qubo(&problem, 9);
        assert!(solution.selected.is_empty());
        assert_eq!(solution.used_tokens, 0);
    }

    #[test]
    fn query_tokens_drop_stopwords_and_clone_detection_matches_tokens() {
        let tokens = query_tokens("show the auth middleware");
        assert_eq!(tokens, vec!["auth".to_string(), "middleware".to_string()]);
        assert!(query_tokens("the of and").is_empty());

        let left_tokens = dedup::tokenize("let user = make_user(1);");
        let right_tokens = dedup::tokenize("let user = make_user(2);");
        assert!((jaccard(&left_tokens, &right_tokens) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn pack_falls_back_to_disk_ast_without_creating_an_index() {
        let root = temp_root("fallback");
        fs::write(
            root.join("src/auth.rs"),
            "pub fn authenticate_user(token: &str) -> bool {\n    !token.trim().is_empty()\n}\n",
        )
        .expect("write source");

        let output = pack_text_with_provider(&root, "authenticate user", 512, false, None)
            .expect("disk fallback");
        assert!(output.contains("authenticate_user"), "{output}");
        assert!(estimate_tokens(&output) <= 512);
        assert!(
            !store::index_path(&root).exists(),
            "fallback must not create an index"
        );

        let json = pack_text_with_provider(&root, "authenticate user", 512, true, None)
            .expect("JSON disk fallback");
        let record: Value = serde_json::from_str(json.trim()).expect("valid pack JSON");
        assert_eq!(record["type"], "pack");
        assert!(record["snippets"][0]["name"]
            .as_str()
            .is_some_and(|name| name == "authenticate_user"));
        assert_eq!(record["stats"]["diffusion"]["visited"], 0);

        let _ = fs::remove_dir_all(&root);
    }
}

#[cfg(test)]
#[path = "pack/perf_tests.rs"]
mod perf_tests;
