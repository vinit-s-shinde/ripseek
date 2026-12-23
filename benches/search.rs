use criterion::{criterion_group, criterion_main, Criterion};
use ripseek::matcher::{build_matcher, Matcher};
use ripseek::searcher::{bench_scan_file, IoStrategy, SearchConfig, SearchMode};
use std::fmt::Write as _;
use std::fs;
use std::hint::black_box;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const DATA_SIZE: usize = 8 * 1024 * 1024;

/// A shared generated corpus under `target/`, so benchmark runs do not touch
/// the source tree or depend on an external repository checkout.
fn data_file() -> &'static Path {
    static PATH: OnceLock<PathBuf> = OnceLock::new();
    PATH.get_or_init(|| {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("bench-data");
        fs::create_dir_all(&dir).expect("create benchmark data directory");
        let path = dir.join("code.txt");

        let mut data = String::with_capacity(DATA_SIZE + 256);
        let mut index = 0usize;
        while data.len() < DATA_SIZE {
            writeln!(
                data,
                "pub fn handler_{index}(value: &str) -> bool {{ let needle = value.len() == {index}; !needle }}"
            )
            .expect("write benchmark line");
            index += 1;
        }

        fs::write(&path, data).expect("write benchmark data");
        path
    })
}

fn config(matcher: Matcher, mode: SearchMode) -> SearchConfig {
    SearchConfig {
        matcher,
        outline: None,
        ext_filter: None,
        type_extensions: None,
        max_filesize: None,
        max_results: usize::MAX,
        max_count: None,
        context: 0,
        context_before: 0,
        context_after: 0,
        mode,
    }
}

fn literal_vs_regex(c: &mut Criterion) {
    let file = data_file();
    let literal = config(
        build_matcher("needle", true, true).unwrap(),
        SearchMode::Count,
    );
    let regex = config(
        build_matcher("n[eE]edle", false, true).unwrap(),
        SearchMode::Count,
    );

    let mut group = c.benchmark_group("literal_vs_regex");
    group.bench_function("literal_fixed", |b| {
        b.iter(|| bench_scan_file(black_box(file), &literal, IoStrategy::Auto).expect("scan file"))
    });
    group.bench_function("regex", |b| {
        b.iter(|| bench_scan_file(black_box(file), &regex, IoStrategy::Auto).expect("scan file"))
    });
    group.finish();
}

fn count_vs_content(c: &mut Criterion) {
    let file = data_file();
    let count = config(
        build_matcher("needle", true, true).unwrap(),
        SearchMode::Count,
    );
    let content = config(
        build_matcher("needle", true, true).unwrap(),
        SearchMode::Content,
    );

    let mut group = c.benchmark_group("count_vs_content");
    group.sample_size(20);
    group.bench_function("count_only", |b| {
        b.iter(|| bench_scan_file(black_box(file), &count, IoStrategy::Auto).expect("scan file"))
    });
    group.bench_function("full_lines", |b| {
        b.iter(|| bench_scan_file(black_box(file), &content, IoStrategy::Auto).expect("scan file"))
    });
    group.finish();
}

fn mmap_vs_buffered(c: &mut Criterion) {
    let file = data_file();
    let count = config(
        build_matcher("needle", true, true).unwrap(),
        SearchMode::Count,
    );

    let mut group = c.benchmark_group("mmap_vs_buffered");
    group.sample_size(30);
    group.bench_function("mmap", |b| {
        b.iter(|| bench_scan_file(black_box(file), &count, IoStrategy::Mmap).expect("scan file"))
    });
    group.bench_function("buffered", |b| {
        b.iter(|| {
            bench_scan_file(black_box(file), &count, IoStrategy::Buffered).expect("scan file")
        })
    });
    group.finish();
}

criterion_group!(
    benches,
    literal_vs_regex,
    count_vs_content,
    mmap_vs_buffered
);
criterion_main!(benches);
