use criterion::{criterion_group, criterion_main, BenchmarkId, Criterion, Throughput};
use ignore::WalkBuilder;
use regex::Regex;
use std::fs::{self, File};
use std::hint::black_box;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

fn create_synthetic_repo(root: &Path, num_files: usize, lines_per_file: usize) {
    let src_dir = root.join("src");
    let ignored_dir = root.join("node_modules").join("pkg");
    fs::create_dir_all(&src_dir).unwrap();
    fs::create_dir_all(&ignored_dir).unwrap();

    fs::write(root.join(".gitignore"), "node_modules/\ntarget/\n").unwrap();

    for i in 0..num_files {
        let sub = src_dir.join(format!("mod_{}", i % 10));
        fs::create_dir_all(&sub).unwrap();
        let file_path = sub.join(format!("file_{i}.rs"));
        let mut f = File::create(file_path).unwrap();
        for l in 0..lines_per_file {
            if l % 50 == 0 {
                writeln!(f, "pub fn handler_{i}_{l}() {{ /* TARGET_TOKEN */ }}").unwrap();
            } else {
                writeln!(f, "let value_{l} = compute_something({l});").unwrap();
            }
        }
    }

    // Ignored noise files that ripseek should skip via .gitignore
    for i in 0..200 {
        let noise = ignored_dir.join(format!("bundle_{i}.js"));
        fs::write(noise, "var TARGET_TOKEN = 1;\n".repeat(100)).unwrap();
    }
}

fn find_release_binary() -> Option<PathBuf> {
    let exe = PathBuf::from("target/release/ripseek.exe");
    if exe.exists() {
        return Some(exe);
    }
    let unix_exe = PathBuf::from("target/release/ripseek");
    if unix_exe.exists() {
        return Some(unix_exe);
    }
    None
}

fn bench_parallel_walk_and_regex(c: &mut Criterion) {
    let temp = std::env::temp_dir().join("ripseek_bench_repo");
    let _ = fs::remove_dir_all(&temp);
    create_synthetic_repo(&temp, 1_000, 200);

    let mut group = c.benchmark_group("ripseek_core");
    group.throughput(Throughput::Elements(1_000));

    let re = Regex::new("TARGET_TOKEN").unwrap();

    group.bench_function(BenchmarkId::new("parallel_walk_regex", "1000_files"), |b| {
        b.iter(|| {
            let mut hits = 0usize;
            let (tx, rx) = std::sync::mpsc::channel();
            WalkBuilder::new(&temp)
                .git_ignore(true)
                .threads(num_cpus_or_default())
                .build_parallel()
                .run(|| {
                    let tx = tx.clone();
                    let re = &re;
                    Box::new(move |entry| {
                        if let Ok(e) = entry {
                            if e.file_type().map(|ft| ft.is_file()).unwrap_or(false) {
                                if let Ok(content) = fs::read_to_string(e.path()) {
                                    let count = content.lines().filter(|l| re.is_match(l)).count();
                                    let _ = tx.send(count);
                                }
                            }
                        }
                        ignore::WalkState::Continue
                    })
                });
            drop(tx);
            for c in rx {
                hits += c;
            }
            black_box(hits)
        });
    });

    if let Some(bin) = find_release_binary() {
        group.bench_function(BenchmarkId::new("cli_ripseek_count", "1000_files"), |b| {
            b.iter(|| {
                let out = Command::new(&bin)
                    .args(["-c", "-F", "TARGET_TOKEN"])
                    .arg(&temp)
                    .output()
                    .unwrap();
                black_box(out.stdout.len())
            });
        });
    }

    group.finish();
    let _ = fs::remove_dir_all(&temp);
}

fn num_cpus_or_default() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
}

criterion_group!(benches, bench_parallel_walk_and_regex);
criterion_main!(benches);
