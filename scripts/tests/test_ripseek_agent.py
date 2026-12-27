import importlib.util
import io
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from urllib.error import HTTPError
from unittest.mock import Mock, patch


ROOT = Path(__file__).resolve().parents[2]
SPEC = importlib.util.spec_from_file_location("ripseek_agent", ROOT / ".github/scripts/ripseek_agent.py")
agent = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(agent)


class ScoutTests(unittest.TestCase):
    def test_scout_still_proposes_four_issues_with_a_large_backlog(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            model = Mock()
            existing = [{"number": i, "title": f"Existing issue {i}"} for i in range(8)]
            proposals = [{"title": f"Verified proposal {i}"} for i in range(4)]
            with (patch.object(agent, "issue_list", return_value=existing), patch.object(agent, "Mcp"),
                  patch.object(agent, "inspect", return_value={"issues": proposals}) as inspect,
                  patch.object(agent, "valid_issues", return_value=proposals) as validate,
                  patch.object(agent, "issue_body", return_value="proposal body"),
                  patch.object(agent, "summary"), patch.object(agent, "step_output")):
                agent.scout("owner/repo", root, root / "ripseek", "abc", root / "plan.json", model)
            inspect.assert_called_once()
            self.assertEqual(validate.call_args.args[2], existing)
            self.assertEqual(json.loads((root / "plan.json").read_text(encoding="utf-8"))["issues"], proposals)

    def test_closed_issue_duplicate_and_unverified_evidence_are_dropped(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "lib.rs").write_text("first line\nlet ready = false;\n", encoding="utf-8")
            item = {"title": "Handle a missing metadata record", "category": "Reliability", "path": "lib.rs",
                    "line": 2, "quote": "let ready = false", "problem": "Handle the missing record.", "fix": "Check it."}
            result = {"issues": [item, {**item, "title": "Check missing readiness", "line": 1},
                                {**item, "title": "Preserve the readiness result"}]}
            history = [{"title": "Handle missing metadata record", "state": "CLOSED"}]
            validated = list(agent.valid_issues(root, result, history))
            self.assertEqual([row["title"] for row in validated], ["Preserve the readiness result"])

    def test_publish_continues_with_a_large_backlog_and_still_checks_duplicates(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            plan = root / "plan.json"
            plan.write_text('{"issues": []}', encoding="utf-8")
            duplicate = {"title": "Existing issue 4"}
            candidate = {"title": "A new verified candidate"}
            existing = [{"title": f"Existing issue {i}"} for i in range(8)]
            with (patch.object(agent, "issue_list", side_effect=[[], existing, existing]),
                  patch.object(agent, "valid_issues", return_value=[duplicate, candidate]),
                  patch.object(agent, "issue_body", return_value="proposal body"),
                  patch.object(agent, "gh", return_value={"number": 42}) as gh):
                agent.publish_scout("owner/repo", root, "abc", plan)
            gh.assert_called_once_with("api", "repos/owner/repo/issues", "--method", "POST",
                                       payload={"title": candidate["title"], "body": "proposal body"})


class ReviewTests(unittest.TestCase):
    def test_partial_and_oversized_patches_are_omitted(self):
        complete = "@@ -3,2 +3,2 @@\n context\n-old line\n+++ code line\n\\ No newline at end of file"
        files = [
            {"filename": "src/lib.rs", "patch": complete, "additions": 1, "deletions": 1},
            {"filename": "partial.rs", "patch": complete, "additions": 2, "deletions": 1},
            {"filename": "image.png", "additions": 0, "deletions": 0},
            {"filename": "big.txt", "patch": "@@ -0,0 +1 @@\n+" + "a" * 25_000, "additions": 1, "deletions": 0},
        ]
        selected, anchors, omitted = agent.review_context(files, 5)
        self.assertEqual(len(selected), 1)
        self.assertEqual(omitted, 4)
        self.assertEqual(anchors, {"src/lib.rs": {"added": {4: "++ code line"}, "removed": {4: "old line"}}})
        valid = {"path": "src/lib.rs", "side": "added", "line": 4, "category": "Edge Case",
                 "quote": "code line", "problem": "A regression", "fix": "Handle it",
                 "suggestion": "return Err(error);"}
        removed = {**valid, "side": "removed", "quote": "old line"}
        findings = agent.valid_findings({"findings": [valid, {**valid, "line": 3}, removed]}, anchors)
        self.assertEqual(list(findings), [valid, removed])

    def test_review_stops_before_inspection_when_pr_changes(self):
        pull = {"number": 42, "base": {"sha": "old-base"}, "head": {"sha": "old-head"}}
        current = {"state": "open", "base": {"sha": "new-base"},
                   "head": {"sha": "old-head", "repo": {"full_name": "owner/repo"}}}
        with patch.object(agent, "gh", return_value=current) as gh, patch.object(agent, "Mcp") as mcp:
            agent.review("owner/repo", ROOT, Path("ripseek"), Mock(), {"pull_request": pull})
        gh.assert_called_once_with("api", "repos/owner/repo/pulls/42")
        mcp.assert_not_called()

    def test_bot_body_is_sha_scoped_and_neutralizes_mentions(self):
        finding = {"path": "a file.rs", "side": "added", "line": 2, "category": "Bug",
                   "problem": "@maintainer <script>", "fix": "Check this.",
                   "suggestion": "return Err(\"bad input\");"}
        overview = ["Parses user supplied ranges.", "The diff has a panic risk on oversized input."]
        body = agent.review_comment("owner/repo", 42, "abcdef", overview,
                                    [finding, {**finding, "side": "removed"}], 1, 2)
        self.assertTrue(body.startswith(agent.MARKER))
        self.assertIn("### Pull Request Overview", body)
        self.assertIn("- Parses user supplied ranges.", body)
        self.assertIn("### `a file.rs`", body)
        self.assertIn("**Bug**", body)
        self.assertIn("```suggestion\nreturn Err(\"bad input\");\n```", body)
        self.assertIn("a%20file.rs#L2", body)
        self.assertIn("2 file(s) omitted", body)
        self.assertIn("/pull/42/files", body)
        self.assertNotIn("@maintainer", body)
        self.assertNotIn("<script>", body)

    def test_review_keeps_constructive_categories_and_filters_bad_line_evidence(self):
        anchors = {"src/lib.rs": {"added": {10: "return Ok(value);"}, "removed": {9: "unwrap()"}}}
        suggestion = {"path": "src/lib.rs", "side": "added", "line": 10,
                      "category": "Maintainability", "quote": "Ok(value)",
                      "problem": "Propagate the conversion error.", "fix": "Use a fallible conversion.",
                      "suggestion": "return value.try_into();"}
        invalid = {**suggestion, "line": 11}
        wrong_category = {**suggestion, "category": "Style"}
        kept = list(agent.valid_findings({"findings": [suggestion, invalid, wrong_category]}, anchors))
        self.assertEqual(kept, [suggestion])

    def test_review_schema_requires_overview_and_copyable_suggestions(self):
        self.assertIn("overview", agent.REVIEW_SCHEMA["required"])
        fields = agent.REVIEW_SCHEMA["properties"]["findings"]["items"]["properties"]
        self.assertIn("suggestion", fields)
        self.assertEqual(set(fields["category"]["enum"]), agent.REVIEW_CATEGORIES)


class BridgeTests(unittest.TestCase):
    def test_write_options_and_secret_paths_are_rejected_or_removed(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "lib.rs").write_text("pub fn f() {}", encoding="utf-8")
            args = agent.tool_arguments(root, "read", {"targets": ["lib.rs"], "session": "denied", "limit": 99999})
            self.assertEqual(args, {"targets": ["lib.rs"], "limit": 120})
            with self.assertRaises(agent.AgentError):
                agent.tool_arguments(root, "edit", {})
            for name in ("..", ".git/config", ".ripseek/index.bin", ".env.local"):
                with self.subTest(name=name), self.assertRaises(agent.AgentError):
                    agent.checked_path(root, name)

    def test_parallel_calls_cannot_exceed_budget_and_signatures_survive(self):
        steps = [{"type": "function_call", "id": str(i), "signature": "opaque", "name": "read", "arguments": {}}
                 for i in range(11)]
        model = Mock()
        model.turn.side_effect = [steps, [{"type": "model_output", "content": [{"type": "text", "text": '{"issues":[]}'}]}]]
        mcp = Mock()
        mcp.discover.return_value = {"read": {}}
        mcp.call.return_value = (True, "result")
        self.assertEqual(agent.inspect(model, mcp, "prompt", agent.ISSUE_SCHEMA), {"issues": []})
        self.assertEqual(mcp.call.call_count, 8)
        history = model.turn.call_args.args[0]
        self.assertIs(history[1], steps[0])
        results = [step for step in history if step["type"] == "function_result"]
        self.assertEqual(len(results), 11)
        self.assertIn("budget exhausted", results[-1]["result"][0]["text"])

    def test_no_successful_tool_context_drops_result(self):
        model = Mock()
        model.turn.return_value = []
        with self.assertRaisesRegex(agent.AgentError, "no verified MCP context"):
            agent.inspect(model, Mock(), "prompt", agent.ISSUE_SCHEMA)

    def test_gemini_respects_short_retry_after_and_stateless_final_schema(self):
        result = io.BytesIO(b'{"status":"completed","steps":[]}')
        rate_limit = HTTPError("https://example.invalid", 429, "", {"Retry-After": "20"}, None)
        gemini = agent.Gemini("fixture-key")
        with (patch.object(agent, "urlopen", side_effect=[rate_limit, result]) as send,
              patch.object(agent.time, "sleep") as sleep,
              patch.object(agent.time, "monotonic", return_value=100.0)):
            gemini.turn([], tools={"read": {}}, schema=agent.ISSUE_SCHEMA)
        self.assertEqual(gemini.requests, 2)
        self.assertEqual(sleep.call_args.args[0], 20)
        payload = json.loads(send.call_args.args[0].data)
        self.assertEqual(payload["model"], "gemini-helium")
        self.assertFalse(payload["store"])
        self.assertEqual(payload["generation_config"], {
            "thinking_level": "xhigh", "max_output_tokens": 16_384, "tool_choice": "none",
        })

    def test_daily_quota_stops_without_retrying(self):
        rate_limit = HTTPError("https://example.invalid", 429, "", {}, None)
        with patch.object(agent, "urlopen", side_effect=rate_limit) as send:
            with self.assertRaises(agent.QuotaError):
                agent.Gemini("fixture-key").turn([])
        send.assert_called_once()

    def test_transient_gemini_503_retries_once(self):
        unavailable = HTTPError("https://example.invalid", 503, "Unavailable", {}, None)
        response = io.BytesIO(b'{"status":"completed","steps":[]}')
        gemini = agent.Gemini("fixture-key")
        with (patch.object(agent, "urlopen", side_effect=[unavailable, response]) as send,
              patch.object(agent.time, "sleep") as sleep,
              patch.object(agent.time, "monotonic", return_value=100.0)):
            gemini.turn([])
        self.assertEqual(gemini.requests, 2)
        self.assertEqual(send.call_count, 2)
        self.assertEqual(sleep.call_args.args[0], agent.PACE_SECONDS)

    def test_transient_gemini_timeout_retries_once(self):
        response = io.BytesIO(b'{"status":"completed","steps":[]}')
        gemini = agent.Gemini("fixture-key")
        with (patch.object(agent, "urlopen", side_effect=[TimeoutError("timed out"), response]) as send,
              patch.object(agent.time, "sleep"),
              patch.object(agent.time, "monotonic", return_value=100.0)):
            gemini.turn([])
        self.assertEqual(gemini.requests, 2)
        self.assertEqual(send.call_count, 2)

    def test_review_overview_accepts_strings_and_bounds_items(self):
        self.assertEqual(agent.review_overview("  Single summary  "), ["Single summary"])
        self.assertEqual(agent.review_overview([" a ", "b", "c", "d", "e"]), ["a", "b", "c", "d"])
        self.assertEqual(agent.review_overview([" ", 3, "ok"]), ["ok"])
        with self.assertRaises(agent.AgentError):
            agent.review_overview([])

    @unittest.skipUnless(os.environ.get("RIPSEEK_AGENT_TEST_BINARY"), "optional native ripseek smoke test")
    def test_native_stdio_discovery_and_read(self):
        binary = Path(os.environ["RIPSEEK_AGENT_TEST_BINARY"]).resolve()
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            (root / "lib.rs").write_text("pub fn native_smoke_test() {}\n", encoding="utf-8")
            subprocess.run([str(binary), "index", "."], cwd=root, check=True,
                           capture_output=True, timeout=25)
            with agent.Mcp(binary, root) as mcp:
                self.assertTrue(agent.REQUIRED_TOOLS.issubset(mcp.discover()))
                ok, text = mcp.call("read", {"targets": ["lib.rs"]})
                self.assertTrue(ok, text)
                self.assertIn("native_smoke_test", text)
                for name, args in (("sym", {"name": "native_smoke_test", "path": "lib.rs"}),
                                   ("impact", {"symbol": "native_smoke_test", "file": "lib.rs"})):
                    ok, text = mcp.call(name, args)
                    self.assertTrue(ok, text)
                    self.assertIn("native_smoke_test", text)


if __name__ == "__main__":
    unittest.main()
