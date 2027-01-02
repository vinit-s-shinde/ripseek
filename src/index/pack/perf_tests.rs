use super::*;
use std::cell::RefCell;
use std::fmt::Write as _;

#[derive(Default)]
struct IndexedPackWork {
    import_sets: Vec<usize>,
    import_lookups: HashMap<usize, usize>,
    source_reads: HashMap<String, usize>,
}

thread_local! {
    static INDEXED_WORK: RefCell<Option<IndexedPackWork>> = const { RefCell::new(None) };
}

pub(super) fn record_import_sets(sets: &[BTreeSet<String>]) {
    INDEXED_WORK.with_borrow_mut(|work| {
        if let Some(work) = work {
            work.import_sets.extend(sets.iter().map(import_set_address));
        }
    });
}

pub(super) fn record_import_lookup(set: &BTreeSet<String>) {
    INDEXED_WORK.with_borrow_mut(|work| {
        if let Some(work) = work {
            *work
                .import_lookups
                .entry(import_set_address(set))
                .or_default() += 1;
        }
    });
}

fn import_set_address(set: &BTreeSet<String>) -> usize {
    std::ptr::from_ref(set) as usize
}

pub(super) fn record_source_read(path: &str) {
    INDEXED_WORK.with_borrow_mut(|work| {
        if let Some(work) = work {
            *work.source_reads.entry(path.to_string()).or_default() += 1;
        }
    });
}

#[test]
fn indexed_pack_borrows_import_sets_and_loads_each_candidate_file_once() {
    let root = tempfile::tempdir().unwrap();
    fs::write(
        root.path().join("entries.rs"),
        format!(
            "use crate::external::auth;\n\
             fn auth_alpha() {{ let clock = 1; }}\n\
             fn auth_beta() {{ let queue = 2; }}\n\
             fn auth_gamma() {{ let timer = 3; }}\n\
             fn zebra() {{ let route = 7; }}\n\
             fn entropy_stub() {{\n    // {}\n}}\n",
            "-".repeat(512)
        ),
    )
    .unwrap();
    fs::write(
        root.path().join("helpers.rs"),
        "use crate::external::auth;\nfn bison() { let limit = 8; }\n",
    )
    .unwrap();
    fs::write(root.path().join("unrelated.rs"), "fn rotate_log() {}\n").unwrap();

    build::build_index(root.path(), false).unwrap();
    let index = store::load_index(&store::index_path(root.path())).unwrap();
    let index = index.archived_validated();
    assert_eq!(index.imports.len(), 2);
    INDEXED_WORK.replace(Some(IndexedPackWork::default()));
    let repeated = pack_output(
        index,
        root.path(),
        "auth",
        &query_tokens("auth"),
        4000,
        true,
    );
    let work = INDEXED_WORK.take().unwrap();

    assert_eq!(work.import_sets.len(), index.files.len());
    let mut expected_lookups = HashMap::new();
    for symbol in index.symbols.as_slice() {
        let address = work.import_sets[symbol.file_id.to_native() as usize];
        *expected_lookups.entry(address).or_default() += 1;
    }
    assert_eq!(work.import_lookups, expected_lookups);
    assert_eq!(
        work.source_reads,
        HashMap::from([("entries.rs".to_string(), 1), ("helpers.rs".to_string(), 1)])
    );

    let output = repeated.unwrap();
    let record: Value = serde_json::from_str(&output).unwrap();
    let ranked: Vec<_> = record["snippets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|snippet| {
            (
                snippet["name"].as_str().unwrap(),
                snippet["mode"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        ranked,
        [
            ("auth_alpha", "full"),
            ("auth_beta", "full"),
            ("auth_gamma", "full"),
            ("zebra", "signature"),
            ("bison", "signature"),
        ]
    );
    assert_eq!(record["stats"]["dropped_boilerplate"], 1);
    assert_eq!(
        pack_output(
            index,
            root.path(),
            "auth",
            &query_tokens("auth"),
            4000,
            true
        )
        .unwrap(),
        output
    );
}

#[test]
fn fallback_pack_matches_full_collection_and_bounds_retention() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    for file in (0..12).rev() {
        let mut source = String::new();
        for symbol in 0..(MAX_CANDIDATES / 12 + 4) {
            writeln!(
                source,
                "fn anchor_slot_{symbol}() {{ let registry = 41; }} \
                 fn anchor_slot_{symbol}() {{ let catalogue = 43; }}"
            )
            .unwrap();
        }
        fs::write(root.join(format!("module_{file:02}.rs")), source).unwrap();
    }

    for (query, expected_max) in [("anchor", 1.0), ("anchor missing", 0.5)] {
        let tokens = query_tokens(query);
        let mut all = Vec::new();
        let generated = scan_fallback_candidates(root, &tokens, |candidate, _| all.push(candidate));
        assert!(all.len() > MAX_CANDIDATES * 2);
        assert_eq!(
            all.iter()
                .map(|candidate| candidate.lexical)
                .fold(0.0, f64::max),
            expected_max
        );
        let (expected, dropped) = full_collection_reference(all.clone(), expected_max);
        let mut bounded = FallbackCandidates::new(expected_max);
        let mut peak = 0;
        for (ordinal, candidate) in all.into_iter().enumerate() {
            bounded.push(candidate, ordinal);
            peak = peak.max(bounded.seeds.len() + bounded.signatures.len());
        }
        assert_eq!(peak, MAX_CANDIDATES + MAX_DIFFUSION_SEEDS);
        assert!(bounded.signatures_truncated);
        let (actual, actual_dropped) = bounded.finish(true);
        assert_eq!(actual_dropped, dropped);
        assert_eq!(actual.len(), expected.len());
        for (actual, expected) in actual.iter().zip(&expected) {
            // These IDs also distinguish symbols with identical path, line, and name.
            assert_eq!(actual.id, expected.id);
            assert_eq!(actual.lexical.to_bits(), expected.lexical.to_bits());
            assert_eq!(actual.relevance.to_bits(), expected.relevance.to_bits());
            assert_eq!(candidate_json(actual), candidate_json(expected));
        }

        let expected_output =
            render_fallback_candidates(query, 4000, true, expected, generated + dropped);
        assert_eq!(
            pack_text_with_provider(root, query, 4000, true, None).unwrap(),
            expected_output,
        );
        assert!(!store::index_path(root).exists());
    }
}

#[test]
fn fallback_pack_replays_when_normalization_changes_the_cutoff() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let name = "anchor_plum_azure_cedar_linen_cobalt_quartz_raven";
    let ordinary = format!("fn {name}() {{ let registry = 41; }}\n");
    fs::write(root.join("normal.rs"), ordinary.repeat(MAX_CANDIDATES + 1)).unwrap();
    fs::create_dir(root.join("tests")).unwrap();
    let reorders = format!("{name}_syrup_grain_pepper_brush_maple_satin");
    fs::write(
        root.join("tests/tulip.rs"),
        format!(
            "{}fn {reorders}() {{ let catalogue = 43; }}\n",
            ordinary.repeat(MAX_DIFFUSION_SEEDS)
        ),
    )
    .unwrap();

    let query = "anchor plum azure cedar linen cobalt quartz raven tulip absent";
    let mut provisional = FallbackCandidates::new(1.0);
    let mut all = Vec::new();
    let generated = scan_fallback_candidates(root, &query_tokens(query), |candidate, ordinal| {
        all.push(candidate.clone());
        provisional.push(candidate, ordinal);
    });
    let max_lexical = provisional.max_lexical().unwrap();
    assert!(max_lexical < 1.0);
    assert!(provisional.signatures_truncated);
    assert!(provisional
        .signatures
        .iter()
        .all(|candidate| candidate.snippet.name != reorders));

    let (expected, dropped) = full_collection_reference(all, max_lexical);
    assert!(expected
        .iter()
        .any(|candidate| candidate.name == reorders && candidate.mode == SnippetMode::Signature));
    let expected_output =
        render_fallback_candidates(query, 4000, true, expected, generated + dropped);
    let record: Value = serde_json::from_str(&expected_output).unwrap();
    assert!(record["snippets"]
        .as_array()
        .unwrap()
        .iter()
        .any(|snippet| snippet["name"] == reorders.as_str()));
    assert_eq!(
        pack_text_with_provider(root, query, 4000, true, None).unwrap(),
        expected_output
    );
}

// Reference the pre-cap stable sort, including the raw rank used to pick full snippets.
fn full_collection_reference(mut all: Vec<Candidate>, max_lexical: f64) -> (Vec<Candidate>, usize) {
    all.sort_by(|left, right| {
        right
            .lexical
            .total_cmp(&left.lexical)
            .then_with(|| left.path.cmp(&right.path))
            .then_with(|| left.line.cmp(&right.line))
            .then_with(|| left.name.cmp(&right.name))
    });
    let mut dropped = 0;
    let mut filtered = Vec::new();
    for (rank, mut candidate) in all.into_iter().enumerate() {
        candidate.lexical /= max_lexical;
        if rank >= MAX_DIFFUSION_SEEDS {
            candidate.mode = SnippetMode::Signature;
            candidate.content = candidate.signature.clone();
        }
        candidate.tokens = dedup::tokenize(&candidate.content);
        let (density, boilerplate) =
            density_score(&candidate.content, &candidate.tokens, candidate.noisy);
        if boilerplate {
            dropped += 1;
            continue;
        }
        candidate.relevance = (candidate.lexical * 0.9 + density * 0.1).clamp(0.0, 1.0);
        candidate.content_tokens = estimate_tokens(&candidate.content);
        candidate.token_cost = candidate_block_cost(&candidate, true);
        filtered.push(candidate);
    }
    filtered.sort_by(|left, right| {
        right
            .relevance
            .total_cmp(&left.relevance)
            .then_with(|| right.lexical.total_cmp(&left.lexical))
            .then_with(|| left.path.cmp(&right.path))
            .then_with(|| left.line.cmp(&right.line))
            .then_with(|| left.name.cmp(&right.name))
    });
    filtered.truncate(MAX_CANDIDATES);
    (filtered, dropped)
}
