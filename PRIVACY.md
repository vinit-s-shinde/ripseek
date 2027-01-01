# ripseek Privacy Policy

This policy describes how the ripseek command-line tool and its optional Model Context Protocol (MCP) server handle data. Vinit Shinde maintains ripseek.

## Workspace access and processing

ripseek reads files and directories in the scope you select. Search, mapping, symbol lookup, indexing, and context packing process workspace data on your machine. Git-related commands can read local repository history and diffs, which may contain author names and email addresses. Source, configuration, comments, and filenames may contain personal or confidential information. Depending on the command, ripseek may display that information in terminal output or return it to the MCP client. Edit and undo commands also write to selected workspace files.

Commands such as `err` and `test` can run other programs and capture their output. Edits can run commands configured in `.ripseek/hooks.json` unless hooks are disabled. The programs and hooks you choose may access data or use the network according to their own behavior. Review repository hooks before enabling edits in an untrusted workspace.

## Local storage and retention

| Data | Location and purpose |
| --- | --- |
| Index and metadata | `.ripseek/index.bin`, `.ripseek/index.stamp`, and `.ripseek/index.meta` support graph analysis and reuse. An index can contain paths, file hashes and metadata, declarations, signatures, imports, reference text and locations, and graph relationships derived from workspace files. |
| Read sessions | Named sessions and CLI `read --delta` store file keys, content hashes, and read coverage in `.ripseek/sessions/`. These session records track which lines have been read. An MCP delta session without an explicit session ID lives in memory for that server connection. |
| Repository facts | `.ripseek/facts.json` stores text and path patterns supplied by you or your team. Matching facts can appear in read and edit output. If you commit this file, it can be shared through your repository. |
| Edit checkpoints | `.ripseek/undo/<batch-id>/` can hold full copies of files before and after edits, along with paths, hashes and recovery metadata. These copies may retain content that was removed from the working file. Successful undo can remove the checkpoint it uses. |
| Other local state | Cached line-count reports use `.ripseek/loc-v1.json`. Optional grammar packs and their metadata live in a per-user cache, such as `%LOCALAPPDATA%\ripseek\grammars` on Windows, or in the directory configured by `RIPSEEK_GRAMMAR_DIR`. Running `setup --mcp` can write the server launch command and workspace path to a supported host's configuration. |

Workspace state generally remains on disk until you delete it or a later operation replaces or removes it. ripseek does not apply a general automatic expiration period to this state. To clear it, stop running ripseek processes for the workspace and remove the relevant files or directories. You can regenerate the index with `ripseek index`. Delete checkpoints only when you no longer need their recovery data. Edit or remove `facts.json` to remove saved facts, and use `ripseek lang remove <language>` to remove an optional grammar pack. Remove a configured MCP server entry through your host or its configuration file. Deleting local files does not remove copies from Git history, backups, shared storage, or host logs.

ripseek does not encrypt its workspace state. Protect access to your workspace and keep private indexes, sessions, and checkpoints out of version control and other shared storage.

## Telemetry and network requests

The ripseek executable does not collect or send telemetry, usage analytics, or automatic crash reports. It does not run background update checks. Its built-in network requests are tied to commands you run:

- `ripseek update` and `ripseek update --check` read release metadata from GitHub over HTTPS. A self-update may download the archive for your platform from GitHub Releases.
- `ripseek lang install` and `ripseek lang update` fetch the official grammar catalog and the requested platform-specific assets from GitHub Releases over HTTPS. `ripseek lang add` can use a local pack and catalog.

These downloads do not upload workspace files, queries, indexes, sessions, facts, or checkpoints. GitHub and its delivery infrastructure can receive ordinary request information such as your IP address, the requested resource, and ripseek's version in the HTTP user agent. GitHub handles that information under its own privacy practices. [GitHub General Privacy Statement](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement)

## Bug reports

`ripseek report` creates a draft locally from the command, error, notes, and optional diagnostic information you supply, along with the ripseek version, operating system, and architecture. It attempts to redact common secrets and paths. Review the draft for sensitive information before sharing it. The command neither opens the generated issue URL nor submits the report. Opening the prefilled URL sends the encoded draft to GitHub, and submitting it to the public issue tracker makes it public.

## MCP and third-party hosts

`ripseek serve --mcp` uses the process's standard input and output to exchange requests and results with the connected host. The server resolves tool path arguments within the configured workspace root. Results can include source excerpts, filenames, repository facts, Git information, diagnostics, diffs, and reusable edit plan tokens. A host can also request tools that modify files or write local state.

ripseek does not call an AI model service on your behalf. The host can retain tool results, add them to a conversation, or send them to its model provider. Review the host's privacy settings, retention policies, and workspace permissions before connecting a sensitive repository. Limit access to the workspace you intend to share.

## Privacy contact

For privacy questions or requests about this policy, contact the maintainer through [ripseek's GitHub issue tracker](https://github.com/vinit-s-shinde/ripseek/issues). Issues are public. Omit confidential code, logs, credentials, and personal information.
