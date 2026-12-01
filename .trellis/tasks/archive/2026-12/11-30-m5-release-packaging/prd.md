# Step 6.4: `v0.5.0` Release Packaging & Marketplace Prep

## Goal

Finalize Phase 6 (M5), bump `owliao.android-otoolkit` to `0.5.0`, refresh all user-facing documentation (`README.md`, `DEVELOPMENT_PLAN.md`, `docs/RELEASE_v0.5.0.md`), run the full verification & security red-line gate, produce a verified signed `.oiplugin` release artifact (`owliao.android-otoolkit-0.5.0.oiplugin`), archive M5 tasks, and push `main` to `origin/main`.

## Requirements

1. **Version & Manifest Finalization (`0.5.0`)**
   - Bump `Cargo.toml` and `plugin.toml` to `version = "0.5.0"`, updating `plugin.toml` `description` to cover M5 features (Android Resource Nav & Colors, Device File Explorer, Binary APK Analyzer).
   - Keep `required` capabilities strictly `["project.read", "storage", "process:adb"]`.
2. **Documentation & Release Notes**
   - Update `README.md` to `v0.5.0`: add M5 feature sections (Android Resource Nav & Gutter Color Picker, Device File Explorer with `run-as` Sandbox, Binary APK Analyzer), update `device.files` command and `openidea-plugin pack` instructions.
   - Update `DEVELOPMENT_PLAN.md` marking Phase 6 (M5) complete (`4 / 4`).
   - Create `docs/RELEASE_v0.5.0.md` containing:
     - GitHub Release changelog highlights (`v0.5.0`)
     - OpenIDEA Marketplace submission checklist & `openidea-plugin index` / PR steps
     - Key-management reminder (never commit `publisher.key` or `*.oiplugin`; both gitignored).
3. **Full Quality Gate & Signed `.oiplugin` Packaging**
   - Static red-line audit: 0 prod `unwrap`/`expect`, 0 raw `innerHTML` in `web/`, 0 `regex`, `publisher.key` and `*.oiplugin` confirmed gitignored (`git check-ignore`).
   - `node --check` on all `web/**/*.js` + `node tests/apk_parser_test.mjs`
   - `cargo test` (110/110) + `cargo clippy --all-targets -- -D warnings` (0 warnings)
   - `openidea-plugin build` → `dist/plugin.wasm`
   - `openidea-plugin keygen publisher.key` (local secret key, gitignored!)
   - `openidea-plugin pack . --key publisher.key --publisher owliao` → `owliao.android-otoolkit-0.5.0.oiplugin`
   - `openidea-plugin check owliao.android-otoolkit-0.5.0.oiplugin` → `ok` (validates the exact installable signed archive!)
4. **Git Hygiene, Archiving & Push**
   - Verify `git status` does NOT stage `publisher.key` or `*.oiplugin` or `m0-android-sample/`.
   - Commit release changes, archive `11-30-m5-release-packaging` and parent `11-30-m5-android-power-tools`, record Session 12, and push `main` to `origin/main` (optionally tag `v0.5.0` if user wants).

## Acceptance Criteria

- [ ] `Cargo.toml` and `plugin.toml` are at `0.5.0` and `README.md` / `DEVELOPMENT_PLAN.md` / `docs/RELEASE_v0.5.0.md` are fully synced.
- [ ] Static audit, Node APK parser tests, 110/110 Rust tests, Clippy, `openidea-plugin build`, and `openidea-plugin check owliao.android-otoolkit-0.5.0.oiplugin` all pass with zero warnings.
- [ ] Signed `owliao.android-otoolkit-0.5.0.oiplugin` exists locally and passes `openidea-plugin check`, while `publisher.key` and `*.oiplugin` remain strictly untracked/ignored by Git.
- [ ] M5 tasks are archived, Session 12 is journaled, and `main` is pushed cleanly to `origin/main`.
