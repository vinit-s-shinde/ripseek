"""Dataclasses shared by the benchmark harness."""

from __future__ import annotations

from dataclasses import dataclass

from .constants import LARGE_FILE_BYTES

@dataclass
class CorpusConfig:
    source_files_per_language: int = 120
    configs_per_kind: int = 60
    ignored_node_modules: int = 800
    ignored_target_files: int = 200
    ignored_dist_files: int = 100
    binary_blobs: int = 20
    binary_bytes: int = 256 * 1024
    large_files: int = 4
    large_file_bytes: int = LARGE_FILE_BYTES
    deep_levels: int = 20
    quick: bool = False

    @classmethod
    def quick_mode(cls) -> "CorpusConfig":
        return cls(
            source_files_per_language=20,
            configs_per_kind=6,
            ignored_node_modules=40,
            ignored_target_files=20,
            ignored_dist_files=10,
            binary_blobs=4,
            binary_bytes=64 * 1024,
            large_files=2,
            large_file_bytes=512 * 1024,
            deep_levels=8,
            quick=True,
        )


@dataclass
class RunResult:
    elapsed_ms: float
    peak_mb: float | None
    code: int
    error: str | None = None

    @property
    def ok(self) -> bool:
        return self.error is None


@dataclass
class CaptureResult:
    elapsed_ms: float
    peak_mb: float | None
    code: int
    stdout: bytes
    stderr: bytes
    error: str | None = None

    @property
    def ok(self) -> bool:
        return self.error is None

    @property
    def stdout_text(self) -> str:
        return self.stdout.decode("utf-8", errors="replace")

    @property
    def stderr_text(self) -> str:
        return self.stderr.decode("utf-8", errors="replace")
