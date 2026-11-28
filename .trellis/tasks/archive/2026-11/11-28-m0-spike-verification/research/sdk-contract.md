# OpenIDEA Rust SDK & Manifest Contract (Verified against `l0ng-ai/openidea` API 1.18)

> Inspected directly from `l0ng-ai/openidea` (`wit/*.wit`, `sdk/rust/openidea-plugin/src/*.rs`, `plugins/README.md`, `plugins/official/*`).

## 1. Crate & Target

- **Target**: `wasm32-wasip2`, `[lib] crate-type = ["cdylib", "rlib"]`, Rust `edition = "2024"`.
- **SDK Crate**: `openidea-plugin` (from `https://github.com/l0ng-ai/openidea` tag/git).
- **Build & Validate**:
  - `openidea-plugin build` → compiles `cargo build --release --target wasm32-wasip2`, copies artifact to `dist/plugin.wasm`, and runs `openidea-plugin check`.
  - `openidea-plugin link` → registers the plugin folder in `~/Library/Application Support/ai.l0ng.openidea/plugins/links.json`.

## 2. Manifest (`plugin.toml`) Corrections vs. Earlier EDD

| Area | Earlier EDD Draft | Verified OpenIDEA 1.18 Contract |
| :--- | :--- | :--- |
| **APK Right-Click Install** | `FileActions` trait | `[[contributes.menus]]` with `menu = "projectView.context"` + `ctx.selected_paths()`. (`FileActions` is for code-action quick fixes.) |
| **Run Configurations** | Implicit `RunConfigurations` | Requires `[[contributes.runConfigurations]]` with `files = ["settings.gradle", "settings.gradle.kts", "build.gradle", "build.gradle.kts"]` AND `register_plugin!(..., run_configurations)`. |
| **Run `program` Policy** | Assumed `./gradlew` might bypass capability | **`PluginRunConfiguration.program` MUST be a declared and granted `process:<program>` capability**; entries without an approved program are not offered. (`open_terminal_session` also requires a granted `process:<program>`.) |
| **`run-exited` Events** | Subscribed via `events` | Owned `run-exited` / `terminal-exited` completions are delivered to `Plugin::handle_events(&mut self, events: &[Event], ctx: &Invocation)` **even without `events` capability and across idle reclaim**; decode via `event.run_exited()`. |
| **Settings** | Inline keys | `[contributes.settings]` with `schema = "settings.schema.json"` (or `[[contributes.settings.pages]]`), read via `host::setting*`. |
| **Long Task Budget** | `tasks::begin` | `host::begin_task(title, cancellable) -> Task` (60s budget; `task.report(...)` / `task.is_cancelled()` renews budget; drop ends task). |
| **Private Temp/Cache Dir** | Temp dir unclear | `host::fs::plugin_dir()` returns a private `0700` dir requiring **no `fs.*` or `project.write` capability**, and `host::open_location` can open files inside it directly! |
| **WebView PTY Backpressure** | `pty-spawn` only | WebView (`[[contributes.views]]` with `web = "web/..."`) uses `openidea.postMessage(JSON.stringify({ op: "pty-spawn", sessionId, program, args }))` and **MUST reply `pty-ack { sessionId, sequence }`** after consuming each `pty-data` chunk (only 1 unacked chunk allowed; 256 Ki UTF-16 cap). Closing tab/panel/window automatically kills PTYs. |
| **OpenIDEA Theme CSS Tokens** | Generic token assumptions | Exact CSS vars on `:root` (`data-theme="light\|dark"`): `--openidea-bg`, `--openidea-bg-elevated`, `--openidea-bg-hover`, `--openidea-bg-selected`, `--openidea-bg-input`, `--openidea-fg`, `--openidea-fg-strong`, `--openidea-fg-muted`, `--openidea-border`, `--openidea-focus-ring`, `--openidea-link`, `--openidea-accent`, `--openidea-fg-on-accent`, `--openidea-danger`, `--openidea-warning`, `--openidea-success`, `--openidea-info`, `--openidea-font-ui`, `--openidea-font-mono`, `--openidea-font-size`. |

## 3. Verified Rust SDK Signatures

- `Plugin` trait:
  - `fn activate(&mut self, ctx: &Context) -> Result<(), Error>`
  - `fn deactivate(&mut self)`
  - `fn run_command(&mut self, id: &str, ctx: &Invocation, arg: Option<&str>) -> Result<Option<String>, Error>`
  - `fn handle_events(&mut self, events: &[Event], ctx: &Invocation)`
- `Views` trait:
  - `fn render(&mut self, view: &str, viewport: Option<Viewport>, ctx: &Invocation) -> Result<View, Error>`
  - `fn handle(&mut self, view: &str, event: ViewEvent, ctx: &Invocation) -> Result<(), Error>`
- `RunConfigurations` trait:
  - `fn configurations(&mut self, project_root: &str) -> Vec<PluginRunConfiguration>`
- Key `host::*` functions:
  - `host::run_process(program, args, stdin)` / `host::run_command(&Command, Option<&Project>, stdin)`
  - `host::begin_task(title, cancellable) -> Task`
  - `host::open_log_tab(key, title, &ProcessLog)` (`ProcessLog::new(program, args).toggle(id, label, args)`)
  - `host::open_terminal(title, program, args)` / `host::open_terminal_session(key, title, &Command)`
  - `host::start_run(config, args, debug) -> Result<String, Error>`
  - `host::refresh_view(view)` / `host::reveal_view(view)` / `host::post_view_message(view, msg)`
  - `host::open_location(path, line, column)` (0-based line & UTF-16 column)
  - `host::notify(level, title, body)` / `host::pick(title, items)` / `host::input(prompt, value)` / `host::confirm(title, body)`
  - `host::storage::{get, set, delete, keys}` / `host::fs::plugin_dir()`
- Registration macro:
  - `register_plugin!(AndroidOToolkit, views, run_configurations);`
