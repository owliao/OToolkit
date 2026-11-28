# Static Parsers & Testing Guidelines

> 源文档依据：[android_otoolkit_plan.md](../../../android_otoolkit_plan.md) 第 5.2、5.3、七、八章。

---

## 1. Gradle 静态解析规范（`src/project/gradle.rs`）

1. **预处理注释剥离（`strip_gradle_comments`）**：
   - 扫描 `settings.gradle(.kts)` 与 `build.gradle(.kts)` 前，必须用单遍状态机剥离 `// ...` 与 `/* ... */`。
   - **关键约束**：必须保留单引号/双引号字符串字面量内部的 `//`（如 `https://...`），防止误截断。
2. **模块发现（`settings.gradle(.kts)`）**：
   - 支持单行/多行 Groovy 与 Kotlin DSL `include` 写法（如 `include(":app", ":core:net")`、`include ':app'`）。
   - 解析 `project(":xxx").projectDir = file("custom/path")` 覆盖；未覆盖的 `:a:b` 默认映射为相对路径 `a/b`。
   - 兜底：未解析出模块时，若 `app/build.gradle(.kts)` 存在则默认加入 `:app`。
3. **块级词法扫描（`build.gradle(.kts)`）**：
   - 基于大括号深度扫描，**禁止依赖 `regex` crate**。
   - Application 模块识别：匹配 `com.android.application`、`libs.plugins.android.application`、`id("com.android.application")`、`alias(libs.plugins.androidApplication)`，或同时含 `android {` 与 `applicationId`。
   - 提取 `namespace`、`defaultConfig.applicationId`、`buildTypes`（兼容 Groovy `debug {}` 与 KTS `getByName("debug") {}` / `named(...)` / `create(...)`，缺省按 AGP 补齐 `debug` 与 `release`）、`flavorDimensions` 与 `productFlavors`。
   - 按 `dimension` 顺序做笛卡尔积并与 `buildTypes` 组合生成 `BuildVariant`（驼峰任务名如 `:app:assembleFreeStagingDebug`，包名按 `base + flavorSuffixes + buildTypeSuffix` 叠加）。

---

## 2. `AndroidManifest.xml` 解析规范（`src/project/manifest.rs`）

- 使用 `quick-xml` 流式状态机单遍提取：
  1. `<manifest package="...">`（作为旧版 AGP `namespace` 兜底）
  2. `<uses-permission android:name="..."/>`（去重收集）
  3. `<activity>` 与 `<activity-alias>`：跳过含 `tools:node="remove"` 或 `android:enabled="false"` 的节点；当内部 `<intent-filter>` 同时包含 `android.intent.action.MAIN` 与 `android.intent.category.LAUNCHER` 时记录 `android:name`（`<activity-alias>` 可直接用于 `am start`）。
- **类名规范化 `normalize_activity_name(raw, namespace)`**：
  - `raw.starts_with('.')` → `format!("{namespace}{raw}")`
  - `!raw.contains('.')` → `format!("{namespace}.{raw}")`
  - 其他 → `raw.to_string()`

---

## 3. APK 定位顺序（`src/runner/gradle_run.rs`）

严格按以下优先级定位编译产物：
1. `target_override.custom_apk_path` 存在且文件可读 → 直接使用。
2. 读取标准 AGP `<module_dir>/build/outputs/apk/<flavors_joined_camel>/<build_type>/output-metadata.json` 的 `elements[0].outputFile`。
3. 遍历 `<module_dir>/build/outputs/apk/` 下所有 `.apk`，过滤掉 `androidTest` 与 `-unsigned.apk`，按路径匹配 `variant` 名称排序取最佳项。
4. 发现多个候选无法唯一确定时弹 `host::pick` 让用户选择；仍找不到返回 `OToolkitError::ApkNotFound`。

---

## 4. Fixtures 单测与验证门禁

所有解析器与安全校验改动必须同步补充或更新静态 Fixtures 与单元测试：

- `tests/adb_parse_tests.rs`：USB 真机、Wi-Fi `ip:port`、`emulator-5554`、`unauthorized`、`offline`、`no permissions`、Windows CRLF、`* daemon started successfully *` 噪声行、`ip route` 多网卡输出。
- `tests/project_parse_tests.rs`：单模块 Groovy、多模块 Kotlin DSL、`//` 与 `/* */` 注释与 `https://` 字面量干扰、多维度 `flavorDimensions` + `applicationIdSuffix`、`<activity-alias>` Launcher、相对类名 `.ui.MainActivity`、`output-metadata.json`。
- `tests/validation_tests.rs`：`-s` 伪造 serial、非法包名、恶意 Deep Link（`myapp://x;rm -rf /`、单引号/反引号/`$()`/换行符）的拦截与 `shell_escape_posix` 断言。

**必跑验证命令**：
```bash
cargo test
cargo clippy --all-targets -- -D warnings
openidea-plugin build
openidea-plugin check
```
（注：`openidea-plugin build` 默认构建 `wasm32-wasip2` Release 产物，不接受 `--release` 参数。）
