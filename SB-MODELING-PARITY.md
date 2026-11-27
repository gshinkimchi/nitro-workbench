# SB-modeling-agent parity

Reference checkout `6e5dd78ca688786dda4dc1b8bf1a89a6087b20fd`. The audit covers its desktop-visible web UI, local workspace format, analysis code, and assistant backends. This document tracks the full migration goal across releases.

| Reference workflow | Nitro evidence | Remaining verification or implementation |
| --- | --- | --- |
| Start, import, search, reopen, and rename projects | Native project library and model folder import. SB-modeling-agent directories import their source, time range, artifacts, and conversations. Duplicate origins are recognized. | Project deletion and multi-select project management. Check a larger real-world workspace archive. |
| Model source and simulation | Antimony and SBML editor, load/apply, original source restore, time course, symbol overrides, output selection, chart zoom, data table, and linked network. | Live re-evaluation while editing, model defaults/reset workflow, chart-only expanded mode, and making supported value edits round-trip into source. |
| Steady-state time course | Nitro fixed-point solve, trajectory tolerance, eigenvalue check, widening horizon, settling marker, and bounded partial recovery. | Compare more reference models and numeric tolerances. |
| Numerical analysis | Steady state, dynamics, structural matrices, separate MCA tables, and log-spaced parameter scans with partial results and CSV. | Combined MCA notebook, summation checks, flux narrative, diagnostic panels, and parity benchmarks. |
| Project files and search | Add files, list, preview, open in the OS, use as model or script, and search source, Python, conversation text, and file contents. | File actions, editable supported documents, and filtering/sorting parity. |
| Chat and conversation history | OpenAI-compatible HTTP/SSE, discover model IDs, multiple persisted conversations, legacy transcript import, Markdown export, and a reviewable model proposal. Fake local endpoint covers streaming and proposal extraction. | Claude CLI, Ollama and LM Studio setup beyond compatible endpoints, local GGUF inference, project tool execution, attachments, web/literature, full agent history and outline, skill routing, conversation deletion and PDF, and real provider verification. |
| Export | Time-course CSV, plot SVG and 2× PNG, Antimony, SBML, state file, a Markdown run report, individual analysis CSV, and Markdown conversation. | Combined coefficient CSV and matching print/PDF workflows. |
| Appearance, settings, shortcuts | Light macOS workbench, explicit navigation, keyboard-native file dialogs, Cmd/Ctrl+O/S/F/Enter, status and accessible controls. Impeccable Doctor has a clean report. | Dark appearance, shortcut reference, project preference history, and complete accessibility pass. |

Verification for the native release requires using the packaged application for project import, editing, simulation, exports, search and chat. Compare numerical work against analytical fixtures and compare both assistant provider families against their real runtimes. Keep the goal open while any reference workflow is only partially covered.
