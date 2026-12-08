# CodeBuddy in Flowline

How Flowline uses Tencent's CodeBuddy CLI (also published as "WorkBuddy Code CLI"), and what we measured.

## What it does

The **Ask HY4** button on the Live page (sparkle icon next to *Send*) asks Tencent HY4 to recommend one
response to the current queue. The Rust server runs the CodeBuddy CLI headless; no API key is needed,
because the CLI uses the account it is logged into.

```
node <npm>/@tencent-ai/codebuddy-code/bin/codebuddy \
  -p "Recommend one move using the Flowline data on stdin." \
  --output-format json --model hy4-flash \
  --tools= --max-turns 1 --no-session-persistence \
  --strict-mcp-config --setting-sources= --effort low \
  --system-prompt-file <temp>/flowline-codebuddy/system-prompt.txt   < context.json
```

- **Input:** numbers only (`crates/cloud/src/ai.rs` `build_context`): alert, forecast, walkway and entrance
  density, queue, and the simulator's what-if results for each response. No people positions, no images.
- **Output:** JSON `{move, title, reason, evidence[], confidence, caveats[]}`, parsed by `parse_recommendation`.
- **HY4 recommends, the supervisor decides:** the card shows the pick with a *Send this* button; nothing is
  sent to staff until someone presses it.
- **Fallback:** if the CLI is missing, fails, or takes over 60 s, the card shows the simulator's own pick,
  labelled *Built-in advice*, with the reason and a *Try again* link.
- **Engine choice:** Settings → AI engine (CodeBuddy CLI / API key / off). With no saved settings and no
  `TOKENHUB_API_KEY`, the server defaults to the CodeBuddy CLI.

## Why these flags

| Flag | Reason |
|---|---|
| `--tools=`, `--max-turns 1` | One answer, no file or shell access. All data is in the prompt. |
| `--setting-sources=`, `--strict-mcp-config`, run in a temp dir | Don't load project instructions, memory or MCP servers. |
| `--system-prompt-file` | Our advisor prompt replaces the coding-agent prompt. |
| `--no-session-persistence` | Nothing saved on disk. |
| stdin/stdout as **files**, not pipes | The CLI starts a background daemon that can hold a pipe open, so reading a pipe to EOF hung until the timeout. |
| `node <script>` instead of `codebuddy.cmd` | On Windows, killing the `.cmd` shim on timeout left the real `node` process running. |

## Measured (8 Dec 2026, this laptop, live simulator context ≈2.6 KB)

| Model | Time | Output tokens | Notes |
|---|---|---|---|
| `hy4` | 98–150 s (one run over 150 s) | 9–11k, mostly reasoning | Too slow for a live card, even with `--effort low` |
| `hy4-flash` | 16–30 s (5 server calls) | ~3k | Same pick as `hy4`; used by default |

The CLI itself takes about 6 s to start. While HY4 thinks, the card shows a counter ("usually 15–30 s").
Because the floor keeps moving, the main Recommended card can change before HY4 answers; HY4's card is
for the moment the button was pressed.

`total_cost_usd` reported by the CLI was 0 for every call.

## Limits

- Runs only where the Rust server runs (localhost or a session you host with `scripts\start-demo.bat`).
  The public solo site (tuandev.app/flowline) runs in the browser and always uses the built-in advice.
- One CLI call at a time per request; `/api/recommend` is rate-limited to 5 a minute per session.
- Not yet used: the read-only MCP tools planned in `PLAN.md` Phase 2 (the data goes in the prompt instead).

## Use during development

CodeBuddy was **not** used to write Flowline's code. Code was written with Claude; CodeBuddy is used at
runtime as described above.
