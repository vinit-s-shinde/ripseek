"""Shared constants for the ripseek benchmark harness."""

from __future__ import annotations

TOKEN = "TARGET_TOKEN"
REGEX = r"pub\s+async\s+fn\s+handler_\d+"
GREP_REGEX = r"pub[[:space:]]+async[[:space:]]+fn[[:space:]]+handler_[0-9]+"
OS_ORDER = ("windows", "macos", "linux")
LANGUAGE_ORDER = ("rust", "java", "python", "typescript", "javascript")
SOURCE_EXTENSIONS = {
    ".rs": "rust",
    ".java": "java",
    ".py": "python",
    ".ts": "typescript",
    ".tsx": "typescript",
    ".mts": "typescript",
    ".cts": "typescript",
    ".js": "javascript",
    ".jsx": "javascript",
    ".mjs": "javascript",
    ".cjs": "javascript",
}
CONFIG_EXTENSIONS = {".toml", ".yaml", ".yml", ".json"}
IGNORED_DIR_NAMES = {"node_modules", "target", "dist", "build", ".next", "coverage"}
LINE_COUNTS = (500, 800, 1200, 1600, 2200, 3000, 4000, 5000)
LARGE_FILE_BYTES = 5 * 1024 * 1024
FANOUT_CAP = 32
MCP_PROTOCOL_VERSION = "2025-06-18"
PACK_QUERY = "Service0 handle_request_0 transform_payload"
