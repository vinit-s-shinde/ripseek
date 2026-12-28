//! Local heat-kernel diffusion (`hk-relax`) over the CSR call graph.
//!
//! Diffusion evaluates the truncated heat-kernel series
//! `e^-t * sum((t^k / k!) * P^k * e_seed)` while keeping only an active
//! support bounded by `max_support` and the diffusion tolerance `epsilon`.
//! Generic utility names and high-degree hubs are dampened and are never
//! expanded through (unless the seed itself is a hub), keeping scores focused
//! around the seed instead of leaking into logging/error/string helpers.

use crate::index::schema::ArchivedIndex;
use std::collections::{BTreeMap, HashMap};

/// Default diffusion time `t`.
pub const DEFAULT_DIFFUSION_TIME: f64 = 2.0;
/// Default tail tolerance `epsilon`.
pub const DEFAULT_EPSILON: f64 = 1e-4;
/// Default bound on diffusion steps.
pub const DEFAULT_MAX_ITERATIONS: usize = 64;
/// Default bound on active support per step and on returned scores.
pub const DEFAULT_MAX_SUPPORT: usize = 512;
/// Nodes with more neighbors than this are treated as hubs.
pub const DEFAULT_HUB_DEGREE: usize = 24;

const MIN_HUB_PENALTY: f64 = 0.005;
const GENERIC_HUB_PENALTY: f64 = 0.05;
const DEGREE_HUB_MIN_PENALTY: f64 = 0.02;

const GENERIC_HUB_NAMES: &[&str] = &[
    "log",
    "logger",
    "logging",
    "error",
    "err",
    "string",
    "str",
    "format",
    "fmt",
    "println",
    "print",
    "debug",
    "info",
    "warn",
    "warning",
    "trace",
    "clone",
    "default",
    "new",
    "len",
    "iter",
    "into",
    "from",
    "try_from",
    "try_into",
    "unwrap",
    "expect",
    "display",
    "write",
    "writeln",
    "read",
    "parse",
    "vec",
    "panic",
    "assert",
    "assert_eq",
    "drop",
    "eq",
    "cmp",
    "hash",
    "send",
    "recv",
    "lock",
    "await",
    "then",
    "catch",
    "map",
    "filter",
    "push",
    "pop",
    "get",
    "set",
    "insert",
    "remove",
    "contains",
    "is_empty",
    "to_string",
    "to_owned",
    "as_str",
    "as_ref",
    "as_mut",
    "deref",
    "borrow",
    "option",
    "result",
    "box",
    "arc",
    "rc",
    "some",
    "none",
    "ok",
    "object",
    "array",
    "number",
    "boolean",
    "console",
    "math",
    "json",
];

/// Direction of graph traversal used for diffusion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffusionDirection {
    /// Follow reverse (`callers`) edges.
    Callers,
    /// Follow forward (`callees`) edges.
    Callees,
    /// Follow the union of callers and callees.
    Both,
}

/// Configuration for local heat-kernel diffusion.
#[derive(Debug, Clone, PartialEq)]
pub struct DiffusionConfig {
    pub direction: DiffusionDirection,
    pub time: f64,
    pub epsilon: f64,
    pub max_iterations: usize,
    pub max_support: usize,
    pub hub_degree: usize,
}

impl DiffusionConfig {
    /// Build a configuration with default bounds and the given direction.
    pub fn new(direction: DiffusionDirection) -> Self {
        Self {
            direction,
            time: DEFAULT_DIFFUSION_TIME,
            epsilon: DEFAULT_EPSILON,
            max_iterations: DEFAULT_MAX_ITERATIONS,
            max_support: DEFAULT_MAX_SUPPORT,
            hub_degree: DEFAULT_HUB_DEGREE,
        }
    }

    pub fn with_time(mut self, time: f64) -> Self {
        self.time = time;
        self
    }

    pub fn with_epsilon(mut self, epsilon: f64) -> Self {
        self.epsilon = epsilon;
        self
    }

    pub fn with_max_iterations(mut self, max_iterations: usize) -> Self {
        self.max_iterations = max_iterations;
        self
    }

    pub fn with_max_support(mut self, max_support: usize) -> Self {
        self.max_support = max_support;
        self
    }

    pub fn with_hub_degree(mut self, hub_degree: usize) -> Self {
        self.hub_degree = hub_degree;
        self
    }

    /// Validate that numeric bounds are finite, positive, and usable.
    pub fn validate(&self) -> Result<(), String> {
        if !self.time.is_finite() || self.time <= 0.0 {
            return Err(format!(
                "diffusion time must be a positive finite number, got {}",
                self.time
            ));
        }
        if !self.epsilon.is_finite() || self.epsilon <= 0.0 {
            return Err(format!(
                "diffusion tolerance must be a positive finite number, got {}",
                self.epsilon
            ));
        }
        if self.max_iterations == 0 {
            return Err("diffusion max_iterations must be at least 1".to_string());
        }
        if self.max_support == 0 {
            return Err("diffusion max_support must be at least 1".to_string());
        }
        if self.hub_degree == 0 {
            return Err("diffusion hub_degree must be at least 1".to_string());
        }
        Ok(())
    }
}

/// Ranked diffusion scores for non-seed symbols.
#[derive(Debug, Clone, PartialEq)]
pub struct Diffusion {
    pub seed: u32,
    /// Non-seed `(symbol_id, score)` pairs sorted by score descending, then ID.
    pub scores: Vec<(u32, f64)>,
    /// Number of series terms propagated.
    pub iterations: usize,
    /// Number of distinct non-seed symbols with a score above tolerance.
    pub visited: usize,
    /// True when iteration, support, or tolerance truncation cut the series.
    pub truncated: bool,
}

impl Diffusion {
    /// Look up the score for a symbol ID, or `0.0` when unreached.
    pub fn score(&self, symbol_id: u32) -> f64 {
        self.scores
            .iter()
            .find(|(id, _)| *id == symbol_id)
            .map(|(_, score)| *score)
            .unwrap_or(0.0)
    }
}

/// Run localized heat-kernel diffusion from `seed` over the archived CSR graph.
pub fn diffuse_archived(
    index: &ArchivedIndex,
    seed: u32,
    config: &DiffusionConfig,
) -> Result<Diffusion, String> {
    config.validate()?;
    let symbol_count = index.symbols.len();
    if seed as usize >= symbol_count {
        return Err(format!(
            "diffusion seed {seed} is out of bounds for {symbol_count} symbols"
        ));
    }

    let mut neighbor_cache: HashMap<u32, Vec<u32>> = HashMap::new();
    let mut cur: BTreeMap<u32, f64> = BTreeMap::new();
    cur.insert(seed, 1.0);
    let mut scores_map: BTreeMap<u32, f64> = BTreeMap::new();
    let mut factor = (-config.time).exp();
    let mut iterations = 0usize;
    let mut truncated = false;
    let mut converged = false;

    while iterations < config.max_iterations {
        crate::work::checkpoint()?;
        let mut next: BTreeMap<u32, f64> = BTreeMap::new();
        for (&node, &weight) in &cur {
            crate::work::checkpoint()?;
            if weight <= 0.0 {
                continue;
            }
            let neighbors =
                neighbor_slice(index, node, config.direction, &mut neighbor_cache).to_vec();
            let degree = neighbors.len();
            if degree == 0 {
                continue;
            }
            let generic = is_generic_symbol(index, node);
            if node != seed
                && is_hub(
                    node_degree(index, node, config.direction, &mut neighbor_cache),
                    generic,
                    config.hub_degree,
                )
            {
                // Do not expand through non-seed hubs.
                continue;
            }
            let base = weight / degree as f64;
            for &neighbor in &neighbors {
                crate::work::checkpoint()?;
                let neighbor_degree =
                    node_degree(index, neighbor, config.direction, &mut neighbor_cache);
                let neighbor_generic = is_generic_symbol(index, neighbor);
                let penalty = if neighbor == seed {
                    1.0
                } else {
                    hub_penalty(neighbor_degree, neighbor_generic, config.hub_degree)
                };
                let contribution = base * penalty;
                if contribution < config.epsilon {
                    continue;
                }
                *next.entry(neighbor).or_insert(0.0) += contribution;
            }
        }

        iterations += 1;
        factor *= config.time / (iterations as f64);
        if next.is_empty() {
            converged = true;
            break;
        }
        next.retain(|_, weight| *weight >= config.epsilon);
        if next.is_empty() {
            converged = true;
            break;
        }
        if next.len() > config.max_support {
            next = keep_top_entries(next, config.max_support);
            truncated = true;
        }

        for (&node, &weight) in &next {
            if node != seed {
                *scores_map.entry(node).or_insert(0.0) += factor * weight;
            }
        }
        if scores_map.len() > config.max_support {
            scores_map = keep_top_entries(scores_map, config.max_support);
            truncated = true;
        }

        let next_term_factor = factor * config.time / ((iterations + 1) as f64);
        let tail_bound = if (iterations + 2) as f64 > config.time {
            let ratio = config.time / ((iterations + 2) as f64);
            next_term_factor / (1.0 - ratio)
        } else {
            f64::INFINITY
        };

        cur = next;
        if tail_bound <= config.epsilon {
            converged = true;
            break;
        }
    }

    if !converged && iterations >= config.max_iterations {
        truncated = true;
    }

    let mut scores: Vec<(u32, f64)> = scores_map
        .into_iter()
        .filter(|(id, score)| *id != seed && *score > 0.0)
        .collect();
    scores.sort_by(|left, right| {
        right
            .1
            .total_cmp(&left.1)
            .then_with(|| left.0.cmp(&right.0))
    });
    Ok(Diffusion {
        seed,
        visited: scores.len(),
        scores,
        iterations,
        truncated,
    })
}

fn neighbor_slice<'a>(
    index: &ArchivedIndex,
    node: u32,
    direction: DiffusionDirection,
    cache: &'a mut HashMap<u32, Vec<u32>>,
) -> &'a [u32] {
    cache
        .entry(node)
        .or_insert_with(|| {
            let mut neighbors = Vec::new();
            if matches!(
                direction,
                DiffusionDirection::Callers | DiffusionDirection::Both
            ) {
                if let Some(callers) = index.callers_iter(node as usize) {
                    neighbors.extend(callers);
                }
            }
            if matches!(
                direction,
                DiffusionDirection::Callees | DiffusionDirection::Both
            ) {
                if let Some(callees) = index.callees_iter(node as usize) {
                    neighbors.extend(callees);
                }
            }
            neighbors.sort_unstable();
            neighbors.dedup();
            neighbors
        })
        .as_slice()
}

fn node_degree(
    index: &ArchivedIndex,
    node: u32,
    direction: DiffusionDirection,
    cache: &mut HashMap<u32, Vec<u32>>,
) -> usize {
    neighbor_slice(index, node, direction, cache).len()
}

fn is_generic_symbol(index: &ArchivedIndex, node: u32) -> bool {
    index
        .symbols
        .as_slice()
        .get(node as usize)
        .is_some_and(|symbol| is_generic_name(symbol.name.as_str()))
}

/// True for generic utility names that should be dampened during diffusion.
pub fn is_generic_name(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    GENERIC_HUB_NAMES.contains(&lower.as_str())
}

fn is_hub(degree: usize, generic: bool, hub_degree: usize) -> bool {
    generic || degree > hub_degree
}

fn hub_penalty(degree: usize, generic: bool, hub_degree: usize) -> f64 {
    if degree == 0 {
        return 1.0;
    }
    let mut penalty = 1.0;
    if generic {
        penalty *= GENERIC_HUB_PENALTY;
    }
    if degree > hub_degree {
        penalty *= (hub_degree as f64 / degree as f64).max(DEGREE_HUB_MIN_PENALTY);
    }
    penalty.clamp(MIN_HUB_PENALTY, 1.0)
}

fn keep_top_entries(entries: BTreeMap<u32, f64>, limit: usize) -> BTreeMap<u32, f64> {
    let mut ranked: Vec<(u32, f64)> = entries.into_iter().collect();
    ranked.sort_by(|left, right| {
        right
            .1
            .total_cmp(&left.1)
            .then_with(|| left.0.cmp(&right.0))
    });
    ranked.truncate(limit);
    ranked.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::schema::{ArchivedIndex, FileEntry, Index, SymbolEntry};
    use crate::index::store;

    fn build_bytes(specs: Vec<(&str, Vec<&str>)>) -> Vec<u8> {
        let symbols: Vec<SymbolEntry> = specs
            .iter()
            .enumerate()
            .map(|(index, (name, _))| SymbolEntry {
                id: index as u32,
                file_id: 0,
                kind: "function".to_string(),
                name: (*name).to_string(),
                signature: format!("fn {name}()"),
                start_line: index as u32 + 1,
                end_line: index as u32 + 1,
            })
            .collect();
        let mut offsets = vec![0u32];
        let mut raw_names = Vec::new();
        for (_, calls) in &specs {
            for call in calls {
                raw_names.push((*call).to_string());
            }
            offsets.push(raw_names.len() as u32);
        }
        let files = vec![FileEntry {
            path: "src/lib.rs".to_string(),
            language: "rust".to_string(),
            line_count: symbols.len() as u32,
            hash: "a".repeat(64),
        }];
        let mut index = Index::new(files, symbols, Vec::new(), offsets, raw_names);
        index.rebuild_edges().expect("rebuild edges");
        store::encode_index(&index).expect("encode index")
    }

    fn access(bytes: &[u8]) -> &ArchivedIndex {
        rkyv::access::<ArchivedIndex, rkyv::rancor::Error>(&bytes[store::HEADER_LEN..])
            .expect("access archived index")
    }

    #[test]
    fn diffuses_upstream_chain_and_ignores_disconnected_nodes() {
        // 0 target <- 1 mid <- 2 top, 3 isolated
        let bytes = build_bytes(vec![
            ("target", vec![]),
            ("mid", vec!["target"]),
            ("top", vec!["mid"]),
            ("isolated", vec![]),
        ]);
        let index = access(&bytes);
        let config = DiffusionConfig::new(DiffusionDirection::Callers).with_time(1.0);
        let diffusion = diffuse_archived(index, 0, &config).expect("diffuse");
        assert_eq!(diffusion.seed, 0);
        assert!(!diffusion.truncated);
        assert_eq!(diffusion.visited, 2);
        let ids: Vec<u32> = diffusion.scores.iter().map(|(id, _)| *id).collect();
        assert!(ids.contains(&1) && ids.contains(&2), "{ids:?}");
        assert!(
            !ids.contains(&3),
            "disconnected node must stay out: {ids:?}"
        );
        assert!(
            diffusion.score(1) > diffusion.score(2),
            "{:?}",
            diffusion.scores
        );
        assert!(diffusion.score(1) > 0.3);

        let forward = DiffusionConfig::new(DiffusionDirection::Callees).with_time(1.0);
        let none = diffuse_archived(index, 0, &forward).expect("forward diffusion");
        assert!(none.scores.is_empty(), "{:?}", none.scores);
    }

    #[test]
    fn dampens_generic_and_high_degree_hubs_and_stops_expansion() {
        let mut specs: Vec<(&str, Vec<&str>)> = vec![
            ("target", vec![]),
            ("log", vec!["target"]),
            ("audit", vec!["target"]),
            ("noise", vec!["log"]),
            ("hub", vec!["target"]),
        ];
        let hub_callers: Vec<String> = (0..30).map(|index| format!("hub_caller_{index}")).collect();
        for name in &hub_callers {
            specs.push((name.as_str(), vec!["hub"]));
        }
        let bytes = build_bytes(specs);
        let index = access(&bytes);
        // IDs: target=0, log=1, audit=2, noise=3, hub=4, hub_caller_*=5..
        let config = DiffusionConfig::new(DiffusionDirection::Callers).with_time(1.0);
        let diffusion = diffuse_archived(index, 0, &config).expect("diffuse");
        let audit_score = diffusion.score(2);
        let log_score = diffusion.score(1);
        let hub_score = diffusion.score(4);
        assert!(
            audit_score > log_score,
            "audit {audit_score} log {log_score}"
        );
        assert!(
            audit_score > hub_score,
            "audit {audit_score} hub {hub_score}"
        );
        assert!(log_score > 0.0 && hub_score > 0.0);
        assert_eq!(diffusion.score(3), 0.0, "must not expand through log");
        for index in 5..35usize {
            assert_eq!(
                diffusion.score(index as u32),
                0.0,
                "must not expand through high-degree hub"
            );
        }
    }

    #[test]
    fn respects_iteration_support_and_tolerance_bounds() {
        let bytes = build_bytes(vec![
            ("target", vec![]),
            ("a", vec!["target"]),
            ("b", vec!["a"]),
            ("c", vec!["b"]),
        ]);
        let index = access(&bytes);

        let capped = DiffusionConfig::new(DiffusionDirection::Callers)
            .with_time(1.0)
            .with_max_iterations(1);
        let capped_result = diffuse_archived(index, 0, &capped).expect("capped");
        assert_eq!(capped_result.iterations, 1);
        assert!(capped_result.truncated);
        assert_eq!(capped_result.score(2), 0.0);

        let support = DiffusionConfig::new(DiffusionDirection::Callers)
            .with_time(1.0)
            .with_epsilon(1e-9)
            .with_max_support(1);
        let support_result = diffuse_archived(index, 0, &support).expect("support");
        assert!(support_result.truncated);
        assert!(
            support_result.scores.len() <= 1,
            "{:?}",
            support_result.scores
        );
        assert_eq!(support_result.visited, support_result.scores.len());

        let loose = DiffusionConfig::new(DiffusionDirection::Callers)
            .with_time(0.2)
            .with_epsilon(0.25);
        let loose_result = diffuse_archived(index, 0, &loose).expect("loose");
        assert!(!loose_result.truncated);
        assert_eq!(loose_result.iterations, 1);

        let shorter = DiffusionConfig::new(DiffusionDirection::Callers).with_time(0.5);
        let longer = DiffusionConfig::new(DiffusionDirection::Callers).with_time(3.0);
        let shorter_result = diffuse_archived(index, 0, &shorter).expect("shorter");
        let longer_result = diffuse_archived(index, 0, &longer).expect("longer");
        assert!(
            longer_result.iterations >= shorter_result.iterations,
            "{} vs {}",
            longer_result.iterations,
            shorter_result.iterations
        );
    }

    #[test]
    fn handles_cycles_without_unbounded_growth() {
        let bytes = build_bytes(vec![("a", vec!["b"]), ("b", vec!["a"])]);
        let index = access(&bytes);
        let config = DiffusionConfig::new(DiffusionDirection::Both).with_time(1.0);
        let diffusion = diffuse_archived(index, 0, &config).expect("cycle diffusion");
        assert!(!diffusion.truncated);
        assert!(diffusion.iterations <= DEFAULT_MAX_ITERATIONS);
        assert_eq!(diffusion.scores.len(), 1);
        assert_eq!(diffusion.scores[0].0, 1);
        assert!(diffusion.scores[0].1 > 0.0);
    }

    #[test]
    fn rejects_invalid_bounds_and_out_of_range_seed() {
        let bytes = build_bytes(vec![("a", vec![])]);
        let index = access(&bytes);
        let bad_time = DiffusionConfig::new(DiffusionDirection::Both).with_time(0.0);
        assert!(diffuse_archived(index, 0, &bad_time).is_err());
        let bad_epsilon = DiffusionConfig::new(DiffusionDirection::Both).with_epsilon(f64::NAN);
        assert!(diffuse_archived(index, 0, &bad_epsilon).is_err());
        let good = DiffusionConfig::new(DiffusionDirection::Both);
        assert!(diffuse_archived(index, 9, &good).is_err());
    }
}
