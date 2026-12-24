# AI Scout and PR Review

Both workflows build the repository's ripseek binary and use its native `serve --mcp --root .` subprocess. Gemini Helium uses `xhigh` thinking and discovers ripseek's tools over stdio. The bridge exposes only `search`, `read`, `map`, `sym`, and `impact`, with limits on tool calls, file ranges, and returned text. GitHub and Gemini credentials stay outside the MCP subprocess.

## Configure and try it

1. Add `GEMINI_API_KEY` under **Settings → Secrets and variables → Actions**. Use a Google AI Studio project on the [Gemini Developer API free tier](https://aistudio.google.com/docs/pricing#gemini-helium). These workflows run only on public repositories and send selected public source context and patches to Google. Review the [Gemini API terms](https://ai.google.dev/gemini-api/terms) for data handling.
2. For issue publishing, configure the existing triage app's `APP_ID` and `APP_PRIVATE_KEY` secrets and install the app on the repository with Issues write permission. The scout requests an issue-only token at publication time so issue creation triggers the existing triage workflow.
3. Once the workflow is on the default branch, open **Actions → Weekly AI Scout → Run workflow** with `publish` off. The run summary shows the grounded proposals, including an empty result when appropriate. A manual run with `publish` on uses the same publication checks as a scheduled run.
4. To smoke-test PR review, open a non-draft same-repository PR targeting a branch that already contains the workflow and bridge. The reviewer posts a single comment and updates it after a new review for the same PR.

## Runtime behavior

The scout runs Mondays at 04:23 UTC and rotates its audit lens by ISO week. It uses open and recently updated issue titles for duplicate checks and verifies source evidence. Per run, it can propose and publish zero to four issues regardless of the number already open. Publication rechecks for duplicates in open issues. Manual dry runs never mint a publishing token.

PR review runs on open, update, reopen, or when a draft becomes ready. Fork, Dependabot, and draft PRs are skipped. The reviewer builds and runs only the base commit and obtains the proposed diff from GitHub as text. It checks findings against added or removed diff lines and checks that the head and base still match before publishing. A review explicitly reports omissions when patches are binary, incomplete, or too large. Reviews are advisory comments.

The agent allows eight MCP tool calls and at most ten Gemini requests per run, including retries. Requests are spaced at least 13 seconds apart within a run. Other runs and API clients can share the same project quota. When Gemini returns a rate limit, the agent retries once if it receives a short `Retry-After` value and otherwise skips publication. A missing Gemini key skips processing before the Rust build.

## Local checks

```sh
python3 -m unittest discover -s scripts/tests -p 'test_ripseek_agent.py' -v
```

Set `RIPSEEK_AGENT_TEST_BINARY` to a local ripseek executable to include the native MCP smoke test. The other tests mock GitHub and Gemini and need no API keys.
